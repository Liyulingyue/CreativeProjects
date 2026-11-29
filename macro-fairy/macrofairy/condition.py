"""条件（condition）：**点击 + 识别 + 感知** 的组合。

每个步骤都可以挂一个条件——执行动作之前先等条件成立。条件是一组「条件项」，
分两种角色：

- **触发**（click）：进入等待前执行一次（先点一下），例如「点掉弹窗，然后等它消失」
- **判定**（其余）：每轮拿当前帧判断，多项之间用 all / any 组合

    "condition": {
      "mode": "all",                  # all = 全部成立；any = 任一成立
      "timeout_ms": 8000,
      "on_timeout": "skip",           # skip | abort
      "items": [
        {"type": "click",    "point": [800, 600]},
        {"type": "template", "template": "a.png", "threshold": 0.9},
        {"type": "gone",     "template": "b.png"},
        {"type": "ocr",      "expected": "确定", "region": [0, 0, 800, 200]},
        {"type": "color",    "region": [...], "hsv_low": [...], "hsv_high": [...]},
        {"type": "stable",   "region": [...], "frames": 3},
        {"type": "changed",  "region": [...], "tol": 12}
      ]
    }

判定项的类型：
- template / color / ocr：**识别**（元素出现 / 文字出现 / 色块出现）
- gone：**感知**（元素消失——页面切换的另一半）
- stable：**感知**（区域画面连续 N 帧不变——加载完了）
- changed：**感知**（区域画面发生了变化——有更新了）

旧的 `gate` 字段仍然可用：它等价于「只有一个判定项的条件」。
"""
from __future__ import annotations

from pathlib import Path

import cv2
import numpy as np

from . import actions
from .assets import resolve_asset
from .vision import (AnyRecognizer, ColorRecognizer, Match, OcrRecognizer,
                     TemplateRecognizer, crop)

# 条件项类型
PREDICATE_TYPES = ("template", "color", "ocr", "gone", "stable", "changed",
                   "always")
TRIGGER_TYPES = ("click",)
# 配对项：点一下，然后等它消失（页面切换最常用的一对）
PAIR_TYPES = ("click_gone",)
ALL_TYPES = PREDICATE_TYPES + TRIGGER_TYPES + PAIR_TYPES


def _norm_region(region, region_map):
    if not region:
        return None
    region = tuple(int(v) for v in region)
    if region_map is not None:
        return region_map(region)
    return region


# ---------------------------------------------------------------- 判定项

class _Predicate:
    """判定项基类：check(frame) -> bool。"""

    kind = "predicate"

    def __init__(self, spec: dict):
        self.spec = spec
        self.type = spec.get("type", "always")
        self.last_match: Match | None = None

    def check(self, frame) -> bool:      # pragma: no cover - 子类实现
        raise NotImplementedError

    def describe(self) -> str:          # pragma: no cover - 子类实现
        return self.type


class AlwaysItem(_Predicate):
    """无条件成立（纯动作步骤的门）。命中框 = 整帧。"""

    def check(self, frame) -> bool:
        h, w = frame.shape[:2]
        self.last_match = Match(rect=(0, 0, w, h), confidence=1.0)
        return True

    def describe(self) -> str:
        return "无条件"


class TemplateItem(_Predicate):
    """识别：模板出现。"""

    def __init__(self, spec, task_dir: Path, region_map):
        super().__init__(spec)
        self.rec = _build_template_recognizer(spec, task_dir, region_map)

    def check(self, frame) -> bool:
        self.last_match = self.rec.find(frame)
        return self.last_match is not None

    def describe(self) -> str:
        return f"模板 {self.spec.get('template')}"


class GoneItem(_Predicate):
    """感知：模板消失（页面切换的另一半：旧锚点没了）。"""

    def __init__(self, spec, task_dir: Path, region_map):
        super().__init__(spec)
        self.rec = _build_template_recognizer(spec, task_dir, region_map)
        self.threshold = float(spec.get("threshold", 0.80))

    def check(self, frame) -> bool:
        return self.rec.find(frame) is None

    def describe(self) -> str:
        return f"消失 {self.spec.get('template')}"


class ColorItem(_Predicate):
    """识别：色块出现。"""

    def __init__(self, spec, task_dir: Path, region_map):
        super().__init__(spec)
        self.rec = ColorRecognizer(
            region=_norm_region(spec.get("region"), region_map),
            hsv_low=spec["hsv_low"],
            hsv_high=spec["hsv_high"],
            min_ratio=float(spec.get("min_ratio", 0.5)),
        )

    def check(self, frame) -> bool:
        self.last_match = self.rec.find(frame)
        return self.last_match is not None

    def describe(self) -> str:
        return "色块"


class OcrItem(_Predicate):
    """识别：文字出现。"""

    def __init__(self, spec, task_dir: Path, region_map):
        super().__init__(spec)
        self.rec = OcrRecognizer(
            expected=spec["expected"],
            region=_norm_region(spec.get("region"), region_map),
            threshold=float(spec.get("threshold", 0.8)),
        )

    def check(self, frame) -> bool:
        self.last_match = self.rec.find(frame)
        return self.last_match is not None

    def describe(self) -> str:
        return f"文字「{self.spec.get('expected')}」"


class _DiffItem(_Predicate):
    """感知的帧间比较基类：把区域和上一帧比。"""

    def __init__(self, spec, task_dir: Path, region_map):
        super().__init__(spec)
        self.region = _norm_region(spec.get("region"), region_map)
        self.tol = float(spec.get("tol", 12))
        self._prev = None

    def _patch(self, frame):
        try:
            roi = crop(frame, self.region)
        except ValueError:
            roi = frame
        if roi.size == 0:
            return None
        return cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY)

    @staticmethod
    def _diff(a, b) -> float:
        if a is None or b is None or a.shape != b.shape:
            return 0.0
        return float(np.mean(cv2.absdiff(a, b)))

    def check(self, frame) -> bool:      # pragma: no cover - 子类实现
        raise NotImplementedError


class StableItem(_DiffItem):
    """感知：区域画面连续 N 帧基本不变（加载完了 / 动画停了）。"""

    def __init__(self, spec, task_dir: Path, region_map):
        super().__init__(spec, task_dir, region_map)
        self.frames = max(2, int(spec.get("frames", 3)))
        self._same = 0

    def check(self, frame) -> bool:
        cur = self._patch(frame)
        if cur is None:
            return False
        if self._prev is not None and self._diff(cur, self._prev) <= self.tol:
            self._same += 1
        else:
            self._same = 0
        self._prev = cur
        return self._same >= self.frames - 1

    def describe(self) -> str:
        return f"画面稳定 {self.frames} 帧"


class ChangedItem(_DiffItem):
    """感知：区域画面发生了变化（列表刷新了 / 血条动了）。"""

    def __init__(self, spec, task_dir: Path, region_map):
        super().__init__(spec, task_dir, region_map)
        self._base = None

    def check(self, frame) -> bool:
        cur = self._patch(frame)
        if cur is None:
            return False
        if self._base is None:
            self._base = cur
            return False
        return self._diff(cur, self._base) > self.tol

    def describe(self) -> str:
        return "画面有变化"


# ---------------------------------------------------------------- 触发项

class ClickItem:
    """触发：进入等待前先点一下（全局坐标）。"""

    kind = "trigger"

    def __init__(self, spec: dict):
        self.spec = spec
        self.type = "click"
        self.point = spec.get("point")
        self.button = spec.get("button", "left")
        self.times = max(1, int(spec.get("times", 1)))

    def fire(self) -> None:
        if not self.point:
            return
        x, y = int(self.point[0]), int(self.point[1])
        for _ in range(self.times):
            actions.click(x, y, button=self.button)

    def describe(self) -> str:
        p = self.point or ["?", "?"]
        return f"点击 {p[0]},{p[1]}"


class ClickGoneItem:
    """配对项：**点一下，然后等它消失**。

    判定过程：第一次被问到 → 点一下（记下已点）→ 还不成立；
    之后每轮看模板还在不在 → 不在了才算成立。
    页面切换「点掉弹窗 → 等它没了」就是它。
    """

    kind = "predicate"

    def __init__(self, spec: dict, task_dir: Path, region_map):
        self.spec = spec
        self.type = "click_gone"
        self.point = spec.get("point")
        self.button = spec.get("button", "left")
        self.clicked = False
        self.rec = _build_template_recognizer(spec, task_dir, region_map)
        self.last_match = None

    def check(self, frame) -> bool:
        if not self.clicked:
            self.clicked = True
            if self.point:
                actions.click(int(self.point[0]), int(self.point[1]),
                              button=self.button)
            return False
        self.last_match = self.rec.find(frame)
        return self.last_match is None      # 消失了才算成立

    def describe(self) -> str:
        p = self.point or ["?", "?"]
        return f"点{p[0]},{p[1]}后等它消失"


# ---------------------------------------------------------------- 条件

def _build_template_recognizer(spec: dict, task_dir: Path, region_map):
    if spec.get("templates"):
        mode = str(spec.get("mode", "or")).lower()
        recs = []
        for item in spec["templates"]:
            item_spec = {"template": item} if isinstance(item, str) else dict(item)
            recs.append(_build_template_recognizer(item_spec, task_dir, region_map))
        return AnyRecognizer(recs, mode=mode)
    path = resolve_asset(spec["template"], task_dir)
    mask = spec.get("mask")
    return TemplateRecognizer(
        template=str(path),
        threshold=float(spec.get("threshold", 0.80)),
        region=_norm_region(spec.get("region"), region_map),
        mask=str(resolve_asset(mask, task_dir)) if mask else None,
    )


class Condition:
    """一组条件项 + 组合方式 + 超时策略。"""

    def __init__(self, spec: dict | None, task_dir: Path, region_map=None):
        spec = spec or {}
        self.mode = str(spec.get("mode", "all")).lower()
        if self.mode not in ("all", "any"):
            raise ValueError(f"未知的条件组合方式: {self.mode}（all / any）")
        self.timeout_ms = int(spec.get("timeout_ms", 10000))
        self.on_timeout = str(spec.get("on_timeout", "skip"))
        self.triggers: list[ClickItem] = []
        self.predicates: list[_Predicate] = []
        self.last_match: Match | None = None
        for item in spec.get("items") or []:
            self.add_item(item, task_dir, region_map)

    def add_item(self, spec: dict, task_dir: Path, region_map=None) -> None:
        t = spec.get("type", "always")
        if t == "click":
            self.triggers.append(ClickItem(spec))
        elif t == "click_gone":
            self.predicates.append(ClickGoneItem(spec, task_dir, region_map))
        elif t == "template":
            self.predicates.append(TemplateItem(spec, task_dir, region_map))
        elif t == "gone":
            self.predicates.append(GoneItem(spec, task_dir, region_map))
        elif t == "color":
            self.predicates.append(ColorItem(spec, task_dir, region_map))
        elif t == "ocr":
            self.predicates.append(OcrItem(spec, task_dir, region_map))
        elif t == "stable":
            self.predicates.append(StableItem(spec, task_dir, region_map))
        elif t == "changed":
            self.predicates.append(ChangedItem(spec, task_dir, region_map))
        elif t == "always":
            self.predicates.append(AlwaysItem(spec))
        else:
            raise ValueError(f"未知条件项类型: {t}")

    def fire_triggers(self) -> list[str]:
        """执行触发项（点击），返回描述。"""
        done = []
        for trig in self.triggers:
            trig.fire()
            done.append(trig.describe())
        return done

    def check(self, frame) -> bool:
        """判定项是否满足。命中框记在 last_match（给「点命中框中心」用）。"""
        if not self.predicates:
            return True
        results = []
        for p in self.predicates:
            ok = p.check(frame)
            results.append(ok)
            if ok and p.last_match is not None and self.last_match is None:
                self.last_match = p.last_match
        return all(results) if self.mode == "all" else any(results)

    def describe(self) -> str:
        parts = [p.describe() for p in self.predicates]
        if not parts:
            return "无条件"
        joiner = " 且 " if self.mode == "all" else " 或 "
        return joiner.join(parts)


def item_assets(item: dict | None) -> list[str]:
    """条件项里引用到的图片路径（校验存在性用）。"""
    if not item:
        return []
    out: list[str] = []
    t = item.get("type")
    if t in ("template", "gone", "click_gone") or item.get("template"):
        for sub in item.get("templates") or []:
            out.extend(item_assets(sub) if isinstance(sub, dict) else [sub])
        if item.get("template"):
            out.append(item["template"])
        if item.get("mask"):
            out.append(item["mask"])
    return out


def condition_assets(cond: dict | None) -> list[str]:
    """整个条件里引用到的图片路径。"""
    if not cond:
        return []
    out: list[str] = []
    for item in cond.get("items") or []:
        out.extend(item_assets(item))
    return out
