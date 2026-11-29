"""事件流（flow）任务的工具函数。

flow 是本项目的主任务模型：任务 = 一串步骤，按顺序执行，任何步骤可以挂
感知门（gate：先等条件命中再执行）。录制不是起点——它只是往 steps 里
填料的一种方式（这里负责把录制产物转换成步骤）。
"""
from __future__ import annotations

import json
from pathlib import Path

# 事件间隔超过这个值就插入一条显式等待步骤（保留操作节奏）
GAP_STEP_MS = 500
GAP_MAX_MS = 15000

VALID_STEP_TYPES = ("click", "key", "wait", "scroll", "swipe",
                    "screenshot", "stop")


def replay_to_flow(task: dict, name: str | None = None) -> dict:
    """把 replay（录制产物）转换成 flow 任务。返回新任务 dict（不落盘）。

    - click → click 步骤；key_down → key 步骤（key_up 丢弃，视为单击）
    - scroll → scroll 步骤
    - 相邻事件间隔 ≥0.5s → 插入 wait 步骤（封顶 15s），保留操作节奏
    """
    if task.get("kind") != "replay":
        raise ValueError("只能把 replay 任务转换成 flow")
    steps: list[dict] = []
    last_t = 0.0
    for ev in task.get("events", []):
        t = float(ev.get("t", 0.0))
        gap_ms = int((t - last_t) * 1000)
        if steps and gap_ms >= GAP_STEP_MS:
            steps.append({"type": "wait", "ms": min(gap_ms, GAP_MAX_MS)})
        last_t = t
        etype = ev.get("type")
        if etype == "click":
            steps.append({"type": "click", "x": int(ev["x"]), "y": int(ev["y"]),
                          "button": ev.get("button", "left")})
        elif etype == "key_down":
            steps.append({"type": "key", "key": ev["key"]})
        elif etype == "scroll":
            steps.append({"type": "scroll", "dy": int(ev.get("dy", 0))})
    return {
        "name": name or f"{task.get('name', 'task')}-flow",
        "kind": "flow",
        "settings": {"poll_interval_ms": 250, "timeout_ms": 10000},
        "notes": "由录制转换而来。可在编辑器里给关键步骤加感知门（拖框裁条件）。",
        "steps": steps,
    }
