"""识别器测试：模板匹配、OR / AND 组合、区域裁剪。"""
import unittest

import cv2
import numpy as np

from macrofairy.condition import Condition
from macrofairy.vision import AnyRecognizer, ColorRecognizer, TemplateRecognizer


def make_image(w=600, h=400, seed=7) -> np.ndarray:
    """造一张带色块的测试图：左侧红块、右侧绿块。

    背景和色块都带噪声——纯色块的模板匹配会退化（全图相关度都接近 1），
    测试就测不出位置了。
    """
    rng = np.random.default_rng(seed)
    img = rng.integers(20, 60, size=(h, w, 3), dtype=np.uint8)
    for (l, t, r, b), color in (((50, 100, 150, 200), (0, 0, 220)),
                                ((400, 100, 520, 200), (0, 200, 0))):
        patch = img[t:b, l:r].astype(np.int16)
        noise = rng.integers(0, 30, size=(b - t, r - l, 1))
        img[t:b, l:r] = np.clip(patch + color + noise, 0, 255).astype(np.uint8)
    return img


def write_tpl(path, img, rect):
    l, t, r, b = rect
    cv2.imwrite(str(path), img[t:b, l:r])


class TestTemplateRecognizer(unittest.TestCase):
    def test_finds_template(self):
        img = make_image()
        tpl = img[100:200, 50:150].copy()
        # 直接用数组验证匹配行为
        res = cv2.matchTemplate(img, tpl, cv2.TM_CCOEFF_NORMED)
        _, max_val, _, max_loc = cv2.minMaxLoc(res)
        self.assertGreater(max_val, 0.99)
        self.assertEqual(max_loc, (50, 100))

    def test_template_file_hit(self):
        import tempfile
        from pathlib import Path
        img = make_image()
        with tempfile.TemporaryDirectory() as tmp:
            tpl_path = Path(tmp) / "btn.png"
            write_tpl(tpl_path, img, (50, 100, 150, 200))
            rec = TemplateRecognizer(template=str(tpl_path), threshold=0.8)
            m = rec.find(img)
            self.assertIsNotNone(m)
            self.assertEqual(m.rect, (50, 100, 150, 200))
            self.assertEqual(m.center, (100, 150))

    def test_region_limits_search(self):
        import tempfile
        from pathlib import Path
        img = make_image()
        with tempfile.TemporaryDirectory() as tmp:
            tpl_path = Path(tmp) / "btn.png"
            write_tpl(tpl_path, img, (400, 100, 520, 200))
            # 区域只圈住左侧 → 右侧的绿色块不该被找到
            rec = TemplateRecognizer(template=str(tpl_path), threshold=0.8,
                                     region=(0, 0, 300, 400))
            self.assertIsNone(rec.find(img))
            rec2 = TemplateRecognizer(template=str(tpl_path), threshold=0.8,
                                      region=(0, 0, 600, 400))
            self.assertIsNotNone(rec2.find(img))


class TestAnyRecognizer(unittest.TestCase):
    def test_or_first_hit(self):
        class Fake:
            def __init__(self, hit, rect=(0, 0, 10, 10), conf=0.9):
                self.hit, self.rect, self.conf = hit, rect, conf

            def find(self, frame):
                return type("M", (), {"rect": self.rect, "confidence": self.conf,
                                      "text": ""})() if self.hit else None

        rec = AnyRecognizer([Fake(False), Fake(True, rect=(5, 5, 15, 15), conf=0.77)], mode="or")
        m = rec.find(np.zeros((10, 10, 3), np.uint8))
        self.assertIsNotNone(m)
        self.assertEqual(m.rect, (5, 5, 15, 15))
        self.assertAlmostEqual(m.confidence, 0.77)

    def test_and_requires_all(self):
        class Fake:
            def __init__(self, hit, conf=0.9):
                self.hit, self.conf = hit, conf

            def find(self, frame):
                return type("M", (), {"rect": (1, 2, 3, 4), "confidence": self.conf,
                                      "text": ""})() if self.hit else None

        rec = AnyRecognizer([Fake(True, 0.95), Fake(False)], mode="and")
        self.assertIsNone(rec.find(np.zeros((10, 10, 3), np.uint8)))

        rec2 = AnyRecognizer([Fake(True, 0.95), Fake(True, 0.6)], mode="and")
        m = rec2.find(np.zeros((10, 10, 3), np.uint8))
        self.assertIsNotNone(m)
        self.assertAlmostEqual(m.confidence, 0.6)   # 取最低

    def test_unknown_mode(self):
        with self.assertRaises(ValueError):
            AnyRecognizer([], mode="xor")


class TestBuildRecognizer(unittest.TestCase):
    def test_spec_forms(self):
        import tempfile
        from pathlib import Path
        img = make_image()
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            write_tpl(tmp / "a.png", img, (50, 100, 150, 200))
            write_tpl(tmp / "b.png", img, (400, 100, 520, 200))
            task_dir = tmp

            def cond(item):
                return Condition({"mode": "all", "items": [item]}, task_dir)

            # 单模板
            self.assertTrue(cond({"type": "template", "template": "a.png"}).check(img))

            # 多模板 OR
            self.assertTrue(cond({"type": "template", "mode": "or",
                                  "templates": ["a.png", "b.png"]}).check(img))

            # 多模板 AND：两个模板都要成立
            self.assertTrue(cond({"type": "template", "mode": "and",
                                  "templates": ["a.png", "b.png"]}).check(img))

            # 多个条件项（all）
            self.assertTrue(Condition({"mode": "all", "items": [
                {"type": "template", "template": "a.png"},
                {"type": "color", "region": [0, 0, 600, 400],
                 "hsv_low": [0, 0, 0], "hsv_high": [179, 255, 255], "min_ratio": 0.9},
            ]}, task_dir).check(img))

            # 恒真
            self.assertTrue(cond({"type": "always"}).check(img))

    def test_unknown_type(self):
        from pathlib import Path
        with self.assertRaises(ValueError):
            Condition({"mode": "all", "items": [{"type": "magic"}]}, Path("."))

    def test_color_recognizer(self):
        img = make_image()
        # 绿色块（HSV 绿在 60 附近，不像红那样在 0/179 处环绕）
        rec = ColorRecognizer(region=(390, 90, 530, 210), hsv_low=[40, 100, 50],
                              hsv_high=[80, 255, 255], min_ratio=0.5)
        m = rec.find(img)
        self.assertIsNotNone(m)
        self.assertEqual(m.rect, (390, 90, 530, 210))

    def test_color_recognizer_rejects_other_color(self):
        img = make_image()
        rec = ColorRecognizer(region=(390, 90, 530, 210), hsv_low=[170, 100, 50],
                              hsv_high=[179, 255, 255], min_ratio=0.5)
        self.assertIsNone(rec.find(img))


if __name__ == "__main__":
    unittest.main()
