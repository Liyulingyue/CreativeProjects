"""把录制产物追加进已有任务。

录制不是终点，只是一种「取材」方式：录完一段可以**追加**到当前任务里，
之后还能反复录、反复追加、反复手改。同理，replay 任务可以**就地转换**
成 flow / pipeline，而不是每次都生成一个新的一次性任务文件。

- flow 目标：录制事件 → 步骤（replay_to_flow）
- pipeline 目标：录制事件 → 节点（build_draft 生成模板 + 节点链），接在原链尾
"""
from __future__ import annotations

import json
from pathlib import Path

from .flow import replay_to_flow
from .unify import UNIFIED_KIND, to_nodes


def load_task(path: str | Path) -> dict:
    return json.loads(Path(path).read_text(encoding="utf-8"))


def chain_order(nodes: dict, entry) -> list[str]:
    """从 entry 顺着 next 走出的节点顺序。"""
    order: list[str] = []
    seen: set[str] = set()

    def walk(name):
        if not name or name in seen or name not in nodes:
            return
        seen.add(name)
        order.append(name)
        for n in nodes[name].get("next") or []:
            walk(n)

    for e in entry or []:
        walk(e)
    return order


def unique_name(existing: dict, base: str) -> str:
    """节点重名时加后缀，避免覆盖已有节点。"""
    if base not in existing:
        return base
    i = 2
    while f"{base}_{i}" in existing:
        i += 1
    return f"{base}_{i}"


def append_nodes(target: dict, source: dict) -> dict:
    """把另一个任务的节点追加到目标任务末尾（原地修改 target）。

    统一模型下没有"录制产物"这种特殊身份了：任何任务都能当素材。
    """
    if target.get("kind") != UNIFIED_KIND:
        migrated = to_nodes(target)
        target.clear()
        target.update(migrated)
    src = to_nodes(source)          # 源任务也先统一
    nodes = target.setdefault("nodes", {})

    taken_names = {(n.get("name") or "") for n in nodes.values()}
    added: list[str] = []
    for nid, node in (src.get("nodes") or {}).items():
        new_id = _unique_id(nodes, node.get("name") or nid)
        base_name = node.get("name") or nid
        name = base_name
        i = 2
        while name in taken_names:
            name = f"{base_name}_{i}"
            i += 1
        taken_names.add(name)
        nodes[new_id] = {
            "name": name,
            "action": dict(node.get("action") or {"type": "wait", "ms": 0}),
            "next": [],
        }
        if node.get("condition"):
            nodes[new_id]["condition"] = json.loads(json.dumps(node["condition"]))
        if node.get("pre_actions"):
            nodes[new_id]["pre_actions"] = node["pre_actions"]
        if node.get("post_action_ms") is not None:
            nodes[new_id]["post_action_ms"] = node["post_action_ms"]
        added.append(new_id)

    if added:
        # 接在链尾：找到最后一个没有 next 的节点
        tail = None
        for nid in chain_order(nodes, target.get("entry")):
            if not nodes[nid].get("next"):
                tail = nid
        for i, nid in enumerate(added):
            nodes[nid]["next"] = [added[i + 1]] if i + 1 < len(added) else []
        if tail:
            nodes[tail]["next"] = [added[0]]
        elif not target.get("entry"):
            target["entry"] = [added[0]]
    return {"kind": UNIFIED_KIND, "added": len(added), "names": added}


def _unique_id(nodes: dict, base: str) -> str:
    """节点 id 不冲突（按名字生成 n_<name>，冲突加后缀）。"""
    nid = f"n_{base}"
    if nid not in nodes:
        return nid
    i = 2
    while f"{nid}_{i}" in nodes:
        i += 1
    return f"{nid}_{i}"


def recording_to_action(replay_path: str | Path, name: str | None = None) -> dict:
    """把一段录制整体变成一个**复合动作**（sequence）。

    「录一段配节点」= 节点的动作就是录到的这一整段：
    按键、点击、等待、滚动，按原顺序执行。
    """
    replay_path = Path(replay_path)
    replay = json.loads(replay_path.read_text(encoding="utf-8"))
    events = replay.get("events") or []
    steps: list[dict] = []
    last_t = 0.0
    for ev in events:
        et = ev.get("type")
        if et == "key_up":
            continue                       # key_up 不算动作，也不推进时间轴
        t = float(ev.get("t", 0.0))
        gap = int((t - last_t) * 1000)
        if steps and gap >= 300:
            steps.append({"type": "wait", "ms": min(gap, 15000)})  # 保留节奏
        last_t = t
        if et == "click":
            steps.append({"type": "click", "x": int(ev["x"]), "y": int(ev["y"]),
                          "button": ev.get("button", "left")})
        elif et == "key_down":
            steps.append({"type": "key", "key": ev["key"]})
        elif et == "scroll":
            steps.append({"type": "scroll", "dy": int(ev.get("dy", 0))})
    return {"type": "sequence", "steps": steps}
