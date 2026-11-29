"""统一任务模型：**任务 = 一串节点**。

节点 = 动作 + 条件 + 转移。以前的三种模型都是它的特例：

- flow（事件流）  → 一条链，每步可选条件；迁移后是一条 next 串起来的链
- pipeline（感知流程）→ 入口候选 + 节点图；迁移后是同样的图，只是入口有多个候选
- replay（录制产物）→ 盲事件流；迁移成一串无条件节点

统一之后，「步骤」和「节点」不再两种东西：**每个节点都能挂条件**，
**每个节点的动作可以是复合动作**（一串子动作）。

    {
      "name": "daily", "kind": "nodes",
      "settings": { "poll_interval_ms": 250, "timeout_ms": 10000,
                    "fallback_key": "esc", "jitter_px": 3 },
      "entry": ["n1"],
      "nodes": {
        "n1": {
          "name": "打开签到",
          "action": { "type": "click", "x": 100, "y": 200 },
          "condition": { "mode": "all", "timeout_ms": 8000,
                         "on_timeout": "next",
                         "items": [ { "type": "template",
                                      "template": "a.png", "threshold": 0.9 } ] },
          "next": ["n2"],
          "post_action_ms": 300
        }
      }
    }

执行语义（runner）：

- 从 entry 里的候选节点开始，**等其中某一个「就绪」**（有条件 → 条件成立；
  没条件 → 立刻就绪）
- 就绪后执行它的动作，然后转到它的 next
- 条件超时按 on_timeout 处理：next（跳到下一个，旧的 flow 语义）/
  fallback（按兜底键回 entry，旧的 pipeline 语义）/ abort（中止）
- 没有 next = 任务结束
"""
from __future__ import annotations

import json
from pathlib import Path

UNIFIED_KIND = "nodes"

# 条件超时的三种去向
TIMEOUT_NEXT = "next"       # 跳过本节点，去 next
TIMEOUT_FALLBACK = "fallback"  # 按兜底键回入口
TIMEOUT_ABORT = "abort"     # 中止任务


# ---------------------------------------------------------------- 动作

STEP_ACTION_FIELDS = {
    "click": ("x", "y", "point", "button", "jitter_px"),
    "key": ("key", "presses"),
    "wait": ("ms",),
    "scroll": ("dy",),
    "swipe": ("points", "duration_ms"),
    "screenshot": (),
    "stop": (),
}


def action_of_step(st: dict) -> dict:
    """flow 的一步 → 动作。"""
    t = st.get("type", "wait")
    act: dict = {"type": t}
    for f in STEP_ACTION_FIELDS.get(t, ()):
        if f in st and st[f] is not None:
            act[f] = st[f]
    return act


# ---------------------------------------------------------------- 条件

def condition_of_gate(gate: dict) -> dict:
    """旧的感知门 → 条件。"""
    return {
        "mode": "all",
        "timeout_ms": gate.get("timeout_ms", 8000),
        "on_timeout": gate.get("on_timeout", "skip"),
        "items": [{k: v for k, v in gate.items()
                   if k not in ("timeout_ms", "on_timeout")}],
    }


def condition_of_recognition(rec: dict, timeout_ms: int) -> dict:
    """旧的 recognition → 条件。any 组合会被摊平成多个条件项。"""
    items: list[dict] = []
    if not rec:
        items = [{"type": "always"}]
    elif rec.get("type") == "any":
        items = list(rec.get("items") or []) or [{"type": "always"}]
    else:
        items = [dict(rec)]
    return {
        "mode": "all",
        "timeout_ms": timeout_ms,
        "on_timeout": "skip",
        "items": items,
    }


# ---------------------------------------------------------------- 迁移

def _from_flow(task: dict) -> dict:
    steps = task.get("steps") or []
    nodes: dict = {}
    order: list[str] = []
    for i, st in enumerate(steps):
        nid = f"n{i + 1}"
        node: dict = {
            "name": st.get("name") or f"步骤{i + 1}",
            "action": action_of_step(st),
            "next": [],
        }
        cond = st.get("condition")
        if not cond and st.get("gate"):
            cond = condition_of_gate(st["gate"])
        if cond:
            policy = (TIMEOUT_ABORT if cond.get("on_timeout") == "abort"
                      else TIMEOUT_NEXT)
            node["condition"] = {**cond, "on_timeout": policy}
            node["on_timeout"] = policy
            node["timeout_ms"] = int(cond.get("timeout_ms", 8000))
        nodes[nid] = node
        order.append(nid)
    for i, nid in enumerate(order):
        nodes[nid]["next"] = [order[i + 1]] if i + 1 < len(order) else []
    settings = dict(task.get("settings") or {})
    return {
        "name": task.get("name") or "task",
        "kind": UNIFIED_KIND,
        "settings": settings,
        "entry": order[:1],
        "nodes": nodes,
    }


def _from_pipeline(task: dict) -> dict:
    old_nodes = task.get("nodes") or {}
    settings = dict(task.get("settings") or {})
    default_timeout = int(settings.get("timeout_ms", 10000))
    entry = list(task.get("entry") or [])
    nodes: dict = {}
    for name, nd in old_nodes.items():
        nid = f"n_{name}"
        rec = nd.get("recognition") or {}
        node: dict = {
            "name": name,
            "action": dict(nd.get("action") or {"type": "wait", "ms": 1000}),
            "next": [f"n_{x}" for x in (nd.get("next") or []) if x in old_nodes],
        }
        if rec:
            # 恒真识别也留成条件：它给「点命中框中心」提供目标
            policy = TIMEOUT_FALLBACK if name in entry else TIMEOUT_NEXT
            # 旧 pipeline 的入口超时是「回入口重同步」
            node["condition"] = {
                **condition_of_recognition(rec, int(nd.get("timeout_ms", default_timeout))),
                "on_timeout": policy,
            }
            node["on_timeout"] = policy
            node["timeout_ms"] = int(nd.get("timeout_ms", default_timeout))
        if nd.get("pre_actions"):
            node["pre_actions"] = nd["pre_actions"]
        if nd.get("post_action_ms") is not None:
            node["post_action_ms"] = nd["post_action_ms"]
        nodes[nid] = node
    return {
        "name": task.get("name") or "task",
        "kind": UNIFIED_KIND,
        "settings": settings,
        "entry": [f"n_{x}" for x in entry if x in old_nodes],
        "nodes": nodes,
    }


def to_nodes(task: dict) -> dict:
    """任意旧格式 → 统一格式（已是统一格式就原样返回）。"""
    kind = task.get("kind")
    if kind == UNIFIED_KIND:
        return task
    if kind == "flow":
        return _from_flow(task)
    if kind == "pipeline":
        return _from_pipeline(task)
    if kind == "replay":
        from .flow import replay_to_flow
        return _from_flow(replay_to_flow(task))
    raise ValueError(f"未知任务模型：{kind}")


def is_unified(task: dict) -> bool:
    return task.get("kind") == UNIFIED_KIND


def migrate_file(path: str | Path) -> tuple[dict, bool]:
    """把任务文件迁移成统一格式。原文件留一份 .bak。返回 (新任务, 是否改动)。"""
    p = Path(path)
    doc = json.loads(p.read_text(encoding="utf-8"))
    if is_unified(doc):
        return doc, False
    new = to_nodes(doc)
    bak = p.with_suffix(p.suffix + ".bak")
    bak.write_text(p.read_text(encoding="utf-8"), encoding="utf-8")
    p.write_text(json.dumps(new, ensure_ascii=False, indent=2), encoding="utf-8")
    return new, True
