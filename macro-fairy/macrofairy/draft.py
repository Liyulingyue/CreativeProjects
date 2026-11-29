"""录制产物 → pipeline 任务草稿。

录完一段操作后，最烦的是「手写节点 JSON」。这里直接把 replay 任务变成
可运行的 pipeline 骨架：

- 每个点击 → 以点击点为中心裁一块模板，配**同心圆掩码**（只保留点击点
  周围的圆盘）→ 匹配命中框中心就是点击点，天生抗背景干扰
- 近似重复的点击（模板高度相似）→ 复用同一张模板，不重复建文件
- 点击前的按键 → 收进该节点的 pre_actions
- 节点串成链，entry = 第一个节点

产出的草稿**能跑，但需要人工加固**：锚点太小的元素建议在编辑器里手动裁
一张更稳的模板；页面切换请把 entry 改成候选列表。
"""
from __future__ import annotations

import json
import logging
from pathlib import Path

import cv2
import numpy as np

from .assets import asset_relpath
from .imgio import imread_u, imwrite_u

log = logging.getLogger(__name__)

DEFAULT_RADIUS = 24          # 模板半边长（像素）
DEFAULT_THRESHOLD = 0.90
DUP_THRESHOLD = 0.92         # 两个模板相似度超过它就认为是同一个元素


def _disc_mask(size: int) -> np.ndarray:
    """同心圆掩码：只有圆盘内参与匹配（OpenCV 里 255=全权重，0=不参与）。"""
    m = np.zeros((size, size), dtype=np.uint8)
    c = (size - 1) / 2.0
    yy, xx = np.mgrid[0:size, 0:size]
    m[(xx - c) ** 2 + (yy - c) ** 2 <= c ** 2] = 255
    return m


def _similar(a: np.ndarray, b: np.ndarray) -> float:
    """两张同尺寸模板的相似度（归一化相关系数）。"""
    if a.shape != b.shape:
        return 0.0
    res = cv2.matchTemplate(a, b, cv2.TM_CCOEFF_NORMED)
    val = float(cv2.minMaxLoc(res)[1])
    return val if np.isfinite(val) else 0.0   # 纯色模板相关系数是 NaN


def _crop_patch(img: np.ndarray, cx: int, cy: int, radius: int):
    """以 (cx, cy) 为中心裁 (2r+1)² 的方块；越界则返回 None。"""
    h, w = img.shape[:2]
    l, t = cx - radius, cy - radius
    r, b = l + 2 * radius + 1, t + 2 * radius + 1
    if l < 0 or t < 0 or r > w or b > h:
        return None
    return img[t:b, l:r]


def build_draft(task_path: str | Path, out_path: str | Path | None = None,
                radius: int = DEFAULT_RADIUS,
                threshold: float = DEFAULT_THRESHOLD,
                shots_dir: str | Path | None = None,
                assets_dir: str | Path | None = None,
                timeout_ms: int = 5000) -> dict:
    """从 replay 任务生成 pipeline 草稿，返回生成的任务 dict。"""
    task_path = Path(task_path)
    task = json.loads(task_path.read_text(encoding="utf-8"))
    if task.get("kind") != "replay":
        raise ValueError(f"{task_path} 不是 replay 任务，无法生成草稿")

    # 项目根：任务放在 tasks/ 下时，根是它的上一级
    root = task_path.parent.parent if task_path.parent.name == "tasks" \
        else task_path.parent
    shots_root = Path(shots_dir) if shots_dir else root / "shots" / task_path.stem
    assets_root = Path(assets_dir) if assets_dir else root / "assets" / "templates" / task_path.stem
    assets_root.mkdir(parents=True, exist_ok=True)
    size = 2 * radius + 1
    mask = _disc_mask(size)

    events = task.get("events", [])
    clicks = [e for e in events if e.get("type") == "click"]
    shot_of = {id(e): (i, f"click_{i:03d}.png")
               for i, e in enumerate(clicks, start=1)}

    nodes: dict[str, dict] = {}
    order: list[str] = []
    templates: list[tuple[np.ndarray, str]] = []  # (模板像素, 相对路径)
    pending_keys: list[str] = []
    skipped: list[str] = []

    for ev in events:
        etype = ev.get("type")
        if etype == "key_down":
            pending_keys.append(ev["key"])
            continue
        if etype != "click":
            continue

        i, fname = shot_of[id(ev)]
        shot_file = shots_root / fname
        if not shot_file.exists():
            skipped.append(f"第 {i} 次点击：找不到截图 {shot_file}")
            continue
        img = imread_u(shot_file, cv2.IMREAD_COLOR)
        if img is None:
            skipped.append(f"第 {i} 次点击：截图不可读 {shot_file}")
            continue
        ox, oy = (ev.get("origin") or [0, 0])[:2]
        cx, cy = int(ev["x"]) - int(ox), int(ev["y"]) - int(oy)
        patch = _crop_patch(img, cx, cy, radius)
        if patch is None:
            skipped.append(f"第 {i} 次点击：({ev['x']},{ev['y']}) 超出截图范围")
            continue

        # 复用近似模板
        rel_tpl = rel_mask = None
        for prev_px, prev_rel in templates:
            if _similar(prev_px, patch) >= DUP_THRESHOLD:
                rel_tpl = prev_rel
                rel_mask = prev_rel.replace(".png", ".mask.png")
                break
        if rel_tpl is None:
            tpl_path = assets_root / f"click_{i:03d}.png"
            mask_path = assets_root / f"click_{i:03d}.mask.png"
            imwrite_u(tpl_path, patch)
            imwrite_u(mask_path, mask)
            rel_tpl = asset_relpath(tpl_path, root)
            rel_mask = asset_relpath(mask_path, root)
            templates.append((patch, rel_tpl))

        name = f"点击{i}"
        node = {
            "recognition": {
                "type": "template",
                "template": rel_tpl,
                "mask": rel_mask,
                "threshold": threshold,
            },
            "action": {"type": "click"},
            "next": [],
            "timeout_ms": timeout_ms,
            "source": asset_relpath(shot_file, root),
        }
        if pending_keys:
            node["pre_actions"] = [{"type": "key", "key": k} for k in pending_keys]
            pending_keys = []
        nodes[name] = node
        order.append(name)

    # 串链
    for i, name in enumerate(order):
        nodes[name]["next"] = [order[i + 1]] if i + 1 < len(order) else []

    draft = {
        "name": f"{task_path.stem}-draft",
        "kind": "pipeline",
        "settings": {
            "poll_interval_ms": 250,
            "timeout_ms": max(timeout_ms, 10000),
            "fallback_key": "esc",
        },
        "entry": order[:1],
        "nodes": nodes,
        "notes": (
            "自动生成的草稿：模板取自录制时的点击点（同心圆掩码）。"
            "建议人工加固：① 把锚点换成更稳定的静态元素；"
            "② 页面切换处把 next 改成候选列表（A 消失 + B 出现）；"
            "③ 每个等待节点配 timeout_ms。"
            + (f" 跳过：{'; '.join(skipped)}" if skipped else "")
        ),
    }

    if out_path:
        out_path = Path(out_path)
        out_path.parent.mkdir(parents=True, exist_ok=True)
        out_path.write_text(json.dumps(draft, ensure_ascii=False, indent=2),
                            encoding="utf-8")
    return draft
