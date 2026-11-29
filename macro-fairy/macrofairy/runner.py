"""任务执行引擎：replay（盲重放）与 pipeline（感知-决策-执行循环）。

pipeline 节点语义（Maa 式简化版）：

  entry: [候选节点...]   当前等待的候选列表，每轮抓屏自上而下找首个识别命中者
  node:
    recognition: template / color / ocr / always / any（缺省 always）
    action:      click / key / wait / swipe / screenshot / stop（可缺省）
    pre_actions: [action...]  命中后、主动作前执行（例如先打字再点确认）
    next:        [候选节点...]  缺省 = 任务完成；可自环实现「循环清弹窗」
    timeout_ms:  等待本轮候选命中的最长时间（缺省用 settings.timeout_ms）
    post_action_ms: 动作后的 settle 等待（缺省用 settings.post_action_ms）

超时兜底：候选列表等待超过本轮 timeout → 任一候选声明 on_timeout 则跳转；
否则按 settings.fallback_key（默认 esc）并回到 entry。连续 5 轮超时强制中止。

坐标：任务 JSON 里一律是**虚拟桌面全局坐标**。识别框是帧内局部坐标，
执行动作前会加上抓屏输出的原点换算成全局坐标（多屏才看得出差别）。
"""
from __future__ import annotations

import json
import threading
import time
from pathlib import Path

import cv2

from . import actions
from .assets import resolve_asset  # 兼容旧引用：from .runner import resolve_asset
from .capture import Screen
from .condition import Condition
from .unify import (TIMEOUT_ABORT, TIMEOUT_FALLBACK, TIMEOUT_NEXT,
                    is_unified)
from .imgio import imwrite_u
from .vision import Match

DEFAULTS = {
    "poll_interval_ms": 250,   # 感知轮询间隔，2~5fps 足够
    "timeout_ms": 30000,       # 每轮等待默认超时
    "post_action_ms": 300,     # 动作后的 settle 等待（动画时间）
    "fallback_key": "esc",
    "jitter_px": 3,
    "output_idx": None,        # 抓哪块屏（None = 主屏）
}
MAX_CONSECUTIVE_TIMEOUTS = 5


class StopSignal(Exception):
    """F12 / Ctrl+C 触发的正常中止。"""


class _FlowStop(Exception):
    """flow 步骤里的 stop：正常结束（不算急停）。"""


class _GateAdapter:
    """把旧版识别器包成条件判定项（给 pipeline 的 recognition 用）。"""

    kind = "predicate"

    def __init__(self, recognizer):
        self.rec = recognizer
        self.type = "always"
        self.last_match = None

    def check(self, frame) -> bool:
        self.last_match = self.rec.find(frame)
        return self.last_match is not None

    def describe(self) -> str:
        return "条件"


class Runner:
    def __init__(self, screen: Screen | None = None):
        self._screen = screen
        self._output_idx = None
        self._last_match = None
        self.stop_event = threading.Event()
        self.pause_event = threading.Event()
        self._shots_dir = Path("shots")
        self._shot_idx = 0

    @property
    def screen(self) -> Screen:
        """抓屏对象。settings.output_idx 决定抓哪块输出（延迟到用时再建）。"""
        if self._screen is None:
            self._screen = Screen(output_idx=self._output_idx)
        return self._screen

    @screen.setter
    def screen(self, value: Screen | None):
        self._screen = value

    # ---- 中断友好的等待 ----

    def _sleep(self, seconds: float) -> bool:
        """可被 F12 急停、F11 暂停的 sleep。返回 False 表示要求停止。"""
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            if self.stop_event.is_set():
                return False
            if self.pause_event.is_set():
                deadline += 0.1  # 暂停时冻结计时
                time.sleep(0.1)
            else:
                time.sleep(min(0.05, max(0.0, deadline - time.monotonic())))
        return not self.stop_event.is_set()

    def _check(self):
        if self.stop_event.is_set():
            raise StopSignal

    # ---- 入口 ----

    def run_file(self, task_path: str | Path, loop: int = 1):
        task_path = Path(task_path)
        task = json.loads(task_path.read_text(encoding="utf-8"))
        kind = task.get("kind", "nodes")
        for i in range(loop):
            if loop > 1:
                print(f"— 第 {i + 1}/{loop} 轮 —")
            try:
                if kind == "replay":
                    self._run_replay(task)          # 盲重放保留精确时序
                else:
                    self._run_nodes(task, task_path.parent)
            except StopSignal:
                print("已急停")
                return
            except _FlowStop:
                print("任务完成 ✔（遇到 stop 动作）")
                return
        print("全部完成 ✔")

    # ---- 统一模型：任务 = 一串节点 ----
    #
    # 从 entry 的候选节点开始，等其中某一个「就绪」（有条件 → 条件成立；
    # 没条件 → 立刻就绪），执行它的动作，再转到它的 next。
    # 条件超时按节点自己的 on_timeout 决定：next（跳下一个）/ fallback
    # （按兜底键回入口）/ abort（中止）。

    def _run_nodes(self, task: dict, task_dir: Path):
        from .unify import to_nodes
        if not is_unified(task):
            task = to_nodes(task)
        s = {**DEFAULTS, **task.get("settings", {})}
        nodes = task.get("nodes") or {}
        entry = [n for n in (task.get("entry") or []) if n in nodes]
        if not entry:
            raise ValueError("任务没有入口节点（entry 为空或指向不存在的节点）")

        # 条件先建好（模板路径 fail-fast）
        conds = {}
        for nid, node in nodes.items():
            if node.get("condition"):
                conds[nid] = Condition(node["condition"], task_dir,
                                       self.screen.local_region)

        cur = list(entry)
        timeouts = 0
        while cur:
            self._check()
            ready = self._wait_ready(cur, conds, nodes, s)
            if ready is None:
                timeouts += 1
                if timeouts > MAX_CONSECUTIVE_TIMEOUTS:
                    print("连续超时过多，强制中止")
                    return
                node = nodes.get(cur[0]) or {}
                policy = node.get("on_timeout", TIMEOUT_FALLBACK)
                if policy == TIMEOUT_ABORT:
                    print("条件超时 → 中止")
                    return
                if policy == TIMEOUT_NEXT:
                    print(f"⏱ 条件超时 → 跳过「{node.get('name', cur[0])}」")
                    cur = list(node.get("next") or [])
                else:
                    key = s.get("fallback_key", "esc")
                    actions.key(key)
                    print(f"⏱ 条件超时 → 按 {key} 回入口重同步")
                    cur = list(entry)
                continue

            timeouts = 0
            node = nodes[ready]
            for pre in node.get("pre_actions") or []:
                self._exec_action(pre, node, s)
            self._exec_action(node.get("action") or {"type": "wait", "ms": 0},
                              node, s)
            pause = node.get("post_action_ms", s.get("post_action_ms", 0))
            if pause:
                self._sleep(int(pause) / 1000)
            cur = list(node.get("next") or [])

    def _wait_ready(self, candidates, conds, nodes, s):
        """等候选里某一个就绪。返回节点 id；整轮超时返回 None。"""
        timeout_ms = int(s.get("timeout_ms", 30000))
        deadline = time.monotonic() + timeout_ms / 1000
        first = True
        while True:
            self._check()
            frame = self.screen.grab()
            for nid in candidates:
                node = nodes.get(nid)
                if node is None:
                    continue
                cond = conds.get(nid)
                if cond is None:
                    self._last_match = None
                    return nid              # 没条件 = 立刻就绪
                if first:
                    fired = cond.fire_triggers()
                    for f in fired:
                        print(f"  · 触发：{f}")
                if cond.check(frame):
                    if getattr(cond, "last_match", None) is not None:
                        self._last_match = cond.last_match
                    return nid
            first = False
            if time.monotonic() >= deadline:
                return None
            self._sleep(int(s["poll_interval_ms"]) / 1000)

    def _global(self, x, y):
        """帧内局部坐标 → 全局坐标（多屏时加上输出原点）。"""
        try:
            ox, oy = self.screen.origin
        except Exception:
            return x, y
        return x + ox, y + oy

    def _save_shot(self, frame):
        """存一张运行中的截图（调试用）。"""
        out = Path("shots") / f"run_{int(time.time())}.png"
        out.parent.mkdir(parents=True, exist_ok=True)
        imwrite_u(str(out), frame)
        print(f"  → 截图：{out}")

    # ---- 动作执行 ----

    def _exec_action(self, act: dict, node: dict, s: dict):
        """执行一个动作。复合动作（sequence）按顺序执行子动作。"""
        t = act.get("type", "wait")
        if t == "sequence":
            for sub in act.get("steps") or []:
                self._exec_action(sub, node, s)
            return
        if t == "click":
            if act.get("point"):
                x, y = act["point"]                       # 全局坐标（显式指定优先）
            elif act.get("x") is not None:
                x, y = int(act["x"]), int(act["y"])      # 全局坐标
            elif self._last_match is not None:
                x, y = self._global(*self._last_match.center)  # 条件命中的框中心
            else:
                raise ValueError("click 需要 point/[x,y] 或条件命中框")
            actions.click(x, y, button=act.get("button", "left"),
                          jitter_px=int(act.get("jitter_px", s["jitter_px"])))
            print(f"  → click ({x},{y})")
        elif t == "key":
            actions.key(act["key"], presses=int(act.get("presses", 1)))
            print(f"  → key {act['key']}")
        elif t == "wait":
            self._sleep(int(act.get("ms", 500)) / 1000)
            print(f"  → wait {act.get('ms', 500)}ms")
        elif t == "scroll":
            actions.scroll(int(act.get("dy", 0)))
            print(f"  → scroll {act.get('dy', 0)}")
        elif t == "swipe":
            x1, y1, x2, y2 = act["points"]
            actions.swipe(x1, y1, x2, y2, duration_ms=int(act.get("duration_ms", 300)))
            print(f"  → swipe ({x1},{y1})→({x2},{y2})")
        elif t == "screenshot":
            self._save_shot(self.screen.grab())
        elif t == "stop":
            print("  → stop")
            raise _FlowStop()
        else:
            raise ValueError(f"未知动作类型: {t}")

    # ---- replay：盲重放 ----

    def _run_replay(self, task: dict):
        speed = float(task.get("settings", {}).get("speed", 1.0))
        events = task.get("events", [])
        print(f"重放 {len(events)} 个事件（speed={speed}）")
        prev_t = 0.0
        for ev in events:
            delay = max(0.0, float(ev.get("t", 0.0)) - prev_t) / speed
            prev_t = float(ev.get("t", 0.0))
            if not self._sleep(delay):
                raise StopSignal
            self._exec_event(ev)
            self._check()

    def _exec_event(self, ev: dict):
        etype = ev.get("type")
        if etype == "click":
            actions.click(ev["x"], ev["y"], button=ev.get("button", "left"))
            print(f"  → click ({ev['x']},{ev['y']}) {ev.get('button', 'left')}")
        elif etype == "scroll":
            actions.scroll(ev.get("dy", 0))
        elif etype == "key_down":
            actions.key_down(ev["key"])
            print(f"  → key_down {ev['key']}")
        elif etype == "key_up":
            actions.key_up(ev["key"])
        else:
            print(f"  [跳过未知事件] {etype}")

