"""条件模型测试：点击 / 识别 / 感知 的组合。"""
import json
import tempfile
import unittest
from pathlib import Path

import numpy as np

from macrofairy.condition import Condition
from macrofairy.runner import Runner
from macrofairy.validate import validate_task


class FakeScreen:
    """假抓屏：按顺序返回预设帧。"""

    def __init__(self, frames):
        self.frames = list(frames)
        self.i = 0

    def grab(self, fresh_wait_ms=0):
        f = self.frames[min(self.i, len(self.frames) - 1)]
        self.i += 1
        return f

    def local_region(self, region):
        return region

    def to_global(self, x, y):
        return (x, y)

    def release(self):
        pass


class RecordingClicks:
    """记录 actions.click / actions.key 的调用，替代真实注入。"""

    def __init__(self):
        self.clicks = []
        self.keys = []
        self.original = None

    def __enter__(self):
        from macrofairy import actions
        self.original = actions.click, actions.key
        actions.click = lambda x, y, **kw: self.clicks.append((x, y))
        actions.key = lambda k, presses=1, **kw: self.keys.append(k)
        return self

    def __exit__(self, *exc):
        from macrofairy import actions
        actions.click, actions.key = self.original


BLANK = np.zeros((200, 300, 3), dtype=np.uint8)


def with_box(img, l, t, w, h, value=255):
    img = img.copy()
    img[t:t + h, l:l + w] = value
    return img


def texture(w, h):
    """有纹理的图案（纯色模板会被当成无纹理 → 永不命中）。"""
    rng = np.random.default_rng(7)
    return rng.integers(0, 255, (h, w, 3), dtype=np.uint8)


def with_texture(img, l, t, w, h):
    img = img.copy()
    img[t:t + h, l:l + w] = texture(w, h)
    return img


class TestConditionModel(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_all_and_any(self):
        cond = Condition({
            "mode": "all",
            "items": [{"type": "always"}],
        }, self.dir)
        self.assertTrue(cond.check(BLANK))

        # 组合方式非法 → fail-fast
        with self.assertRaises(Exception):
            Condition({"mode": "xor", "items": []}, self.dir)

    def test_unknown_item_type_raises(self):
        with self.assertRaises(ValueError):
            Condition({"mode": "all", "items": [{"type": "telepathy"}]}, self.dir)

    def test_gone_is_inverse_of_template(self):
        import cv2
        tpl = self.dir / "t.png"
        cv2.imwrite(str(tpl), with_box(BLANK, 10, 10, 40, 40))
        cond = Condition({
            "mode": "all",
            "items": [{"type": "gone", "template": str(tpl), "threshold": 0.9}],
        }, self.dir)
        # 画面里没有这个模板 → gone 成立
        self.assertTrue(cond.check(BLANK))
        # 画面里有 → gone 不成立
        self.assertFalse(cond.check(with_box(BLANK, 10, 10, 40, 40)))

    def test_stable_needs_consecutive_frames(self):
        cond = Condition({
            "mode": "all",
            "items": [{"type": "stable", "region": [0, 0, 100, 100], "frames": 3, "tol": 5}],
        }, self.dir)
        a = with_box(BLANK, 5, 5, 30, 30, 200)
        b = with_box(BLANK, 40, 40, 30, 30, 100)
        self.assertFalse(cond.check(a))       # 第 1 帧：没有参照
        self.assertFalse(cond.check(a))       # 第 2 帧：稳定了 1 次
        self.assertTrue(cond.check(a))        # 第 3 帧：稳定了 2 次 → 成立
        cond2 = Condition({
            "mode": "all",
            "items": [{"type": "stable", "region": [0, 0, 100, 100], "frames": 3, "tol": 5}],
        }, self.dir)
        self.assertFalse(cond2.check(a))
        self.assertFalse(cond2.check(b))      # 变了 → 重新计数
        self.assertFalse(cond2.check(a))

    def test_timeout_policy_is_read(self):
        cond = Condition({
            "mode": "all", "timeout_ms": 1234, "on_timeout": "abort",
            "items": [{"type": "always"}],
        }, self.dir)
        self.assertEqual(cond.timeout_ms, 1234)
        self.assertEqual(cond.on_timeout, "abort")
        self.assertEqual(len(cond.predicates), 1)


class TestConditionRunner(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def _run(self, task, frames):
        (self.dir / "t.json").write_text(json.dumps(task, ensure_ascii=False),
                                         encoding="utf-8")
        r = Runner(screen=FakeScreen(frames))
        r.run_file(self.dir / "t.json")
        return r

    def test_condition_waits_then_clicks_match_center(self):
        """条件命中后才执行动作；click 点条件命中的框中心。"""
        import cv2
        tpl = self.dir / "btn.png"
        # 模板 = 元素本身（不是整帧）
        cv2.imwrite(str(tpl), texture(40, 20))
        blank = BLANK.copy()
        target = with_texture(BLANK, 20, 30, 40, 20)
        with RecordingClicks() as rec:
            self._run({
                "name": "t", "kind": "flow",
                "settings": {"poll_interval_ms": 10, "timeout_ms": 1000},
                "steps": [{
                    "type": "click",
                    "condition": {
                        "mode": "all", "timeout_ms": 1000, "on_timeout": "skip",
                        "items": [{"type": "template", "template": str(tpl),
                                   "threshold": 0.9}],
                    },
                }],
            }, [blank, blank, target])
        # 命中框中心 = (40, 40)
        self.assertEqual(rec.clicks, [(40, 40)])

    def test_condition_timeout_skips_step(self):
        import cv2
        tpl = self.dir / "never.png"
        cv2.imwrite(str(tpl), with_box(BLANK, 0, 0, 10, 10))
        with RecordingClicks() as rec:
            self._run({
                "name": "t", "kind": "flow",
                "settings": {"poll_interval_ms": 10, "timeout_ms": 100},
                "steps": [{
                    "type": "click", "x": 1, "y": 2,
                    "condition": {
                        "mode": "all", "timeout_ms": 60, "on_timeout": "skip",
                        "items": [{"type": "template", "template": str(tpl),
                                   "threshold": 0.99}],
                    },
                }],
            }, [BLANK, BLANK])
        self.assertEqual(rec.clicks, [])

    def test_click_trigger_fires_before_waiting(self):
        """条件里的「先点一下」在等待前就执行。"""
        with RecordingClicks() as rec:
            self._run({
                "name": "t", "kind": "flow",
                "settings": {"poll_interval_ms": 10, "timeout_ms": 500},
                "steps": [{
                    "type": "wait", "ms": 10,
                    "condition": {
                        "mode": "all", "timeout_ms": 300, "on_timeout": "skip",
                        "items": [
                            {"type": "click", "point": [777, 888]},
                            {"type": "always"},
                        ],
                    },
                }],
            }, [BLANK])
        self.assertEqual(rec.clicks, [(777, 888)])

    def test_any_mode_passes_on_first_hit(self):
        import cv2
        tpl = self.dir / "x.png"
        cv2.imwrite(str(tpl), with_box(BLANK, 0, 0, 10, 10))
        with RecordingClicks() as rec:
            self._run({
                "name": "t", "kind": "flow",
                "settings": {"poll_interval_ms": 10, "timeout_ms": 500},
                "steps": [{
                    "type": "click", "x": 5, "y": 6,
                    "condition": {
                        "mode": "any", "timeout_ms": 300, "on_timeout": "abort",
                        "items": [
                            {"type": "template", "template": str(tpl), "threshold": 0.99},
                            {"type": "always"},
                        ],
                    },
                }],
            }, [BLANK])
        self.assertEqual(rec.clicks, [(5, 6)])


class TestConditionValidation(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def _task(self, cond):
        return {"name": "t", "kind": "nodes", "entry": ["n1"],
                "nodes": {"n1": {"name": "a", "action": {"type": "click", "x": 1, "y": 2},
                                 "condition": cond, "next": []}}}

    def test_unknown_item_type_problem(self):
        problems, _ = validate_task(
            self._task({"mode": "all", "items": [{"type": "telepathy"}]}), self.dir)
        self.assertTrue(any("类型未知" in p for p in problems))

    def test_missing_template_problem(self):
        problems, _ = validate_task(
            self._task({"mode": "all", "items": [{"type": "template", "template": "no.png"}]}),
            self.dir)
        self.assertTrue(any("找不到资源" in p for p in problems))

    def test_click_without_point_problem(self):
        problems, _ = validate_task(
            self._task({"mode": "all", "items": [{"type": "click"}]}), self.dir)
        self.assertTrue(any("缺少坐标" in p for p in problems))

    def test_empty_items_problem(self):
        problems, _ = validate_task(self._task({"mode": "all", "items": []}), self.dir)
        self.assertTrue(any("没有任何条件项" in p for p in problems))

    def test_valid_condition_passes(self):
        import cv2
        cv2.imwrite(str(self.dir / "ok.png"), BLANK)
        problems, _ = validate_task(
            self._task({"mode": "all", "timeout_ms": 1000,
                        "items": [{"type": "template", "template": "ok.png"}]}), self.dir)
        self.assertEqual(problems, [])


if __name__ == "__main__":
    unittest.main()
