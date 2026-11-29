"""任务 JSON 校验（CLI check 与编辑器共用一份逻辑）。

检查项：
- 节点结构：entry / next 引用的节点是否存在
- 识别：类型是否认识；模板/掩码文件是否在
- 动作：类型是否认识；参数是否齐
- region：是否越出屏幕（只提示，不算错误——多屏/DPI 下很难在这里判准）
"""
from __future__ import annotations

from pathlib import Path

from .assets import resolve_asset
from .condition import ALL_TYPES, item_assets
from .unify import UNIFIED_KIND

VALID_RECOGNITION = ("always", "template", "color", "ocr", "any")
VALID_ACTIONS = ("click", "key", "wait", "swipe", "screenshot", "stop")
VALID_STEP_TYPES = ("click", "key", "wait", "scroll", "swipe",
                    "screenshot", "stop")


def _validate_nodes(task: dict, nodes: dict, task_dir: Path) -> tuple[list[str], list[str]]:
    """统一模型（任务 = 节点图）的校验。"""
    problems: list[str] = []
    warnings: list[str] = []
    entry = task.get("entry") or []
    if not nodes:
        # 空任务不算坏，只是还没填
        warnings.append("任务还没有节点")
    if not entry and nodes:
        problems.append("任务缺少入口节点")
    elif not entry:
        warnings.append("任务还没有入口节点")
    for nid in entry:
        if nid not in nodes:
            problems.append(f"entry 引用了不存在的节点: {nid}")

    for nid, node in nodes.items():
        label = node.get("name") or nid
        act = node.get("action") or {}
        atype = act.get("type")
        if atype not in VALID_ACTIONS and atype != "sequence":
            problems.append(f"节点 {label}: 未知动作类型 {atype}")
        if atype == "sequence":
            subs = act.get("steps") or []
            if not subs:
                problems.append(f"节点 {label}: 复合动作里没有任何子动作")
            for i, sub in enumerate(subs, start=1):
                if sub.get("type") not in VALID_ACTIONS:
                    problems.append(f"节点 {label}: 子动作{i} 类型未知 {sub.get('type')}")
        if atype == "click" and not act.get("point") and act.get("x") is None                 and not node.get("condition"):
            problems.append(f"节点 {label}: click 缺少坐标（或加条件以点命中框）")
        if atype == "key" and not act.get("key"):
            problems.append(f"节点 {label}: key 缺少 key")
        if atype == "swipe" and not act.get("points"):
            problems.append(f"节点 {label}: swipe 缺少 points")

        cond = node.get("condition")
        if cond:
            problems.extend(_validate_condition(cond, task_dir, label))
        if node.get("on_timeout") not in (None, "next", "fallback", "abort"):
            problems.append(f"节点 {label}: on_timeout 只能是 next / fallback / abort")
        for nxt in node.get("next") or []:
            if nxt not in nodes:
                problems.append(f"节点 {label}: next 指向不存在的节点 {nxt}")
    return problems, warnings


def _validate_condition(cond: dict, task_dir: Path, step_no) -> list[str]:
    """校验一个条件（点击 / 识别 / 感知的组合）。"""
    problems: list[str] = []
    mode = str(cond.get("mode", "all")).lower()
    if mode not in ("all", "any"):
        problems.append(f"步骤{step_no}: 条件组合方式只能是 all / any")
    if cond.get("on_timeout") not in (None, "skip", "abort", "next", "fallback"):
        problems.append(f"步骤{step_no}: on_timeout 只能是 next / fallback / abort")
    items = cond.get("items") or []
    if not items:
        problems.append(f"步骤{step_no}: 条件没有任何条件项")
    for k, item in enumerate(items, start=1):
        t = item.get("type")
        if t not in ALL_TYPES:
            problems.append(f"步骤{step_no}: 条件项{k} 类型未知 {t}")
            continue
        if t in ("template", "gone") and not item.get("template") \
                and not item.get("templates"):
            problems.append(f"步骤{step_no}: 条件项{k}（{t}）缺少模板路径")
        if t == "ocr" and not item.get("expected"):
            problems.append(f"步骤{step_no}: 条件项{k}（ocr）缺少期望文字")
        if t == "color" and not (item.get("hsv_low") and item.get("hsv_high")):
            problems.append(f"步骤{step_no}: 条件项{k}（color）缺少 HSV 区间")
        if t == "click" and not item.get("point"):
            problems.append(f"步骤{step_no}: 条件项{k}（click）缺少坐标")
        for asset in item_assets(item):
            try:
                resolve_asset(asset, task_dir)
            except FileNotFoundError:
                problems.append(f"步骤{step_no}: 找不到资源 {asset}")
    return problems


def validate_task(task: dict, task_dir: Path) -> tuple[list[str], list[str]]:
    """返回 (错误, 警告)。错误列表非空 = 校验不通过。

    只校验统一模型；旧格式请先迁移（编辑器载入时会自动迁移）。
    """
    kind = task.get("kind", UNIFIED_KIND)
    if kind != UNIFIED_KIND:
        return ([f"任务还是旧格式（{kind}），先迁移成统一节点模型"], [])
    return _validate_nodes(task, task.get("nodes", {}) or {}, task_dir)

def describe_task(task: dict, task_dir: Path) -> list[str]:
    """给 check 命令用的一行行摘要。"""
    nodes = task.get("nodes", {}) or {}
    entry = task.get("entry", [])
    lines = [f"kind=nodes  节点数={len(nodes)}  entry={entry}"]
    for nid, node in nodes.items():
        label = node.get("name") or nid
        cond = node.get("condition") or {}
        items = cond.get("items") or []
        cond_desc = ("  ⛨[" + " 且 ".join(
            (i.get("type", "?") for i in items)) + "]" if items else "")
        nxt = ", ".join(node.get("next") or []) or "(结束)"
        act = node.get("action") or {}
        detail = (act.get("key") or act.get("point")
                  or (f"({act.get('x')},{act.get('y')})" if "x" in act else "")
                  or act.get("points") or act.get("ms") or act.get("dy") or "")
        lines.append(f"  · {label}: {act.get('type', '?')} {detail}"
                     f"{cond_desc} → next=[{nxt}]")
    return lines
