"""特征识别：模板匹配 / HSV 色块 / OCR / 组合识别。统一协议 find(frame) -> Match | None。

坐标系：帧左上角为原点的 (left, top, right, bottom)——**帧内局部坐标**。
任务 JSON 里写的是全局坐标，runner 构建识别器时会换算（见 runner._build_recognition）。
region 把识别限定在屏幕局部——既提速又抗干扰，尽量都带上。

组合识别（v1.0）：AnyRecognizer 把若干识别器组合起来
- mode="or"：任一命中即可（多套皮肤 / 多状态图标）
- mode="and"：必须全部命中（"按钮出现" + "页面已切换"）
"""
from __future__ import annotations

import logging
from dataclasses import dataclass

import cv2
import numpy as np
from .imgio import imread_u

log = logging.getLogger(__name__)


@dataclass
class Match:
    rect: tuple[int, int, int, int]
    confidence: float
    text: str = ""  # 仅 OCR 用

    @property
    def center(self) -> tuple[int, int]:
        l, t, r, b = self.rect
        return ((l + r) // 2, (t + b) // 2)


def crop(frame: np.ndarray, region) -> np.ndarray:
    """按 (l, t, r, b) 裁剪；region 为 None 时返回原帧。"""
    if not region:
        return frame
    l, t, r, b = region
    h, w = frame.shape[:2]
    if r <= l or b <= t or l < 0 or t < 0 or r > w or b > h:
        raise ValueError(f"region {region} 越界（帧尺寸 {w}x{h}）")
    return frame[t:b, l:r]


def _poly_to_rect(box) -> tuple[int, int, int, int]:
    """把 4 点多边形或 xyxy 矩形统一转成 (l, t, r, b)。"""
    pts = np.asarray(box, dtype=float).reshape(-1, 2)
    (l, t), (r, b) = pts.min(axis=0), pts.max(axis=0)
    return int(l), int(t), int(r), int(b)


class TemplateRecognizer:
    """模板匹配。threshold 默认 0.8；带 mask 时切换到 TM_CCORR_NORMED（阈值语义略有差异）。

    模板要从实际截图裁（macrofairy crop），锚「静态元素」，
    用 mask 遮住模板里的动态背景可以显著抗干扰。
    """

    def __init__(self, template: str, threshold: float = 0.80,
                 region: tuple[int, int, int, int] | None = None,
                 mask: str | None = None, grayscale: bool = True):
        self.template_path = template
        self.threshold = threshold
        self.region = region
        self.grayscale = grayscale
        self._mask_path = mask
        self._mask: np.ndarray | None = None
        self._tpl: np.ndarray | None = None

    def _load(self):
        if self._tpl is None:
            img = imread_u(self.template_path, cv2.IMREAD_COLOR)
            if img is None:
                raise FileNotFoundError(f"模板图不存在或不可读: {self.template_path}")
            self._tpl = cv2.cvtColor(img, cv2.COLOR_BGR2GRAY) if self.grayscale else img
            if self._mask_path:
                m = imread_u(self._mask_path, cv2.IMREAD_GRAYSCALE)
                if m is None:
                    log.warning("掩码图不可读，忽略: %s", self._mask_path)
                elif m.shape[:2] != self._tpl.shape[:2]:
                    log.warning("掩码尺寸与模板不一致，忽略: %s", self._mask_path)
                else:
                    self._mask = m
        return self._tpl

    def find(self, frame: np.ndarray) -> Match | None:
        tpl = self._load()
        roi = crop(frame, self.region)
        if self.grayscale:
            roi = cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY)
        if tpl.shape[0] > roi.shape[0] or tpl.shape[1] > roi.shape[1]:
            log.warning("模板比识别区域大，跳过: %s", self.template_path)
            return None
        if float(tpl.std()) < 1e-6 or float(roi.std()) < 1e-6:
            # 纯色模板/纯色区域没有可匹配的纹理：OpenCV 对零方差输入会给出
            # 1.0 或 NaN 这种无意义结果，一律视为不命中（防加载页误触发）
            return None
        method = cv2.TM_CCORR_NORMED if self._mask is not None else cv2.TM_CCOEFF_NORMED
        res = cv2.matchTemplate(roi, tpl, method, mask=self._mask)
        _, max_val, _, max_loc = cv2.minMaxLoc(res)
        if not np.isfinite(max_val):
            # 纯色区域（加载页/黑屏）方差为 0，相关系数是 NaN——不算命中
            return None
        if max_val < self.threshold:
            return None
        h, w = tpl.shape[:2]
        l, t = max_loc
        off_l, off_t = (self.region[0], self.region[1]) if self.region else (0, 0)
        rect = (off_l + l, off_t + t, off_l + l + w, off_t + t + h)
        return Match(rect=rect, confidence=float(max_val))


class ColorRecognizer:
    """HSV 区间色块占比：适合判定「加载中 / 黑屏 / 结算页」等全屏状态。

    hsv_low/hsv_high 各为 (H, S, V)，H 范围 0-179（OpenCV 约定），S/V 0-255。
    """

    def __init__(self, region: tuple[int, int, int, int] | None,
                 hsv_low, hsv_high, min_ratio: float = 0.5):
        self.region = region
        self.hsv_low = np.array(hsv_low, dtype=np.uint8)
        self.hsv_high = np.array(hsv_high, dtype=np.uint8)
        self.min_ratio = min_ratio

    def find(self, frame: np.ndarray) -> Match | None:
        roi = crop(frame, self.region)
        hsv = cv2.cvtColor(roi, cv2.COLOR_BGR2HSV)
        hit = cv2.inRange(hsv, self.hsv_low, self.hsv_high)
        ratio = float(np.count_nonzero(hit)) / hit.size
        if ratio < self.min_ratio:
            return None
        h, w = frame.shape[:2]
        l, t, r, b = self.region if self.region else (0, 0, w, h)
        return Match(rect=(l, t, r, b), confidence=ratio)


class OcrRecognizer:
    """PaddleOCR 文字识别（懒加载：首次 find() 才初始化并下载模型）。

    需要 `pip install -e ".[ocr]"`。expected 为期望包含的文字；
    region 限定识别范围能快一个数量级，强烈建议带上。
    """

    def __init__(self, expected: str,
                 region: tuple[int, int, int, int] | None = None,
                 threshold: float = 0.8):
        self.expected = expected
        self.region = region
        self.threshold = threshold
        self._engine = None

    def _ensure_engine(self):
        if self._engine is None:
            try:
                from paddleocr import PaddleOCR
            except ImportError as exc:
                raise ImportError(
                    'OCR 需要 paddleocr：pip install -e ".[ocr]"'
                ) from exc
            log.info("初始化 PaddleOCR（首次运行会下载模型，请稍候）……")
            self._engine = PaddleOCR(
                use_doc_orientation_classify=False,
                use_doc_unwarping=False,
                use_textline_orientation=False,
            )
        return self._engine

    @staticmethod
    def _parse(result):
        """兼容 paddleocr 2.x / 3.x 两种返回格式 → [(text, score, box), ...]"""
        items = []
        for page in result or []:
            if isinstance(page, dict):  # 3.x predict()
                texts = page.get("rec_texts") or []
                scores = page.get("rec_scores") or []
                boxes = page.get("rec_polys") or page.get("rec_boxes") or []
                for text, score, box in zip(texts, scores, boxes):
                    items.append((str(text), float(score), box))
            else:  # 2.x ocr(): [[box, (text, score)], ...]
                for line in page or []:
                    try:
                        box, (text, score) = line
                        items.append((str(text), float(score), box))
                    except (ValueError, TypeError):
                        continue
        return items

    def find(self, frame: np.ndarray) -> Match | None:
        engine = self._ensure_engine()
        roi = crop(frame, self.region)
        try:
            if hasattr(engine, "predict"):  # paddleocr >= 3.0
                raw = engine.predict(roi)
            else:  # 2.x
                raw = engine.ocr(roi, cls=True)
        except Exception as exc:  # OCR 挂掉不应拖死整个任务循环
            log.warning("OCR 调用失败: %s", exc)
            return None
        for text, score, box in self._parse(raw):
            if self.expected in text and score >= self.threshold:
                l, t, r, b = _poly_to_rect(box)
                if self.region:
                    rl, rt, _, _ = self.region
                    l, r = l + rl, r + rl
                    t, b = t + rt, b + rt
                return Match(rect=(l, t, r, b), confidence=score, text=text)
        return None


class AnyRecognizer:
    """组合识别：把多个识别器按 or / and 组合。

    - mode="or"：按顺序找，命中第一个就返回（多状态/多皮肤通用）
    - mode="and"：全部命中才算命中；返回第一个命中框，置信度取最低值
      （"这页有按钮" 且 "这页是第二页" —— 两者必须同时成立）
    """

    def __init__(self, recognizers, mode: str = "or"):
        self.recognizers = list(recognizers)
        self.mode = mode.lower()
        if self.mode not in ("or", "and"):
            raise ValueError(f"未知的组合模式: {mode}（or / and）")

    def find(self, frame: np.ndarray) -> Match | None:
        if not self.recognizers:
            return None
        if self.mode == "or":
            for rec in self.recognizers:
                m = rec.find(frame)
                if m is not None:
                    return m
            return None
        matches = []
        for rec in self.recognizers:
            m = rec.find(frame)
            if m is None:
                return None
            matches.append(m)
        first = matches[0]
        return Match(rect=first.rect,
                    confidence=min(m.confidence for m in matches),
                    text=first.text)
