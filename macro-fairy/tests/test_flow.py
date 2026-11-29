"""flow（事件流）执行器与 replay→flow 转换测试。"""
import json
import tempfile
import unittest
from pathlib import Path

import numpy as np

from macrofairy.flow import replay_to_flow
from macrofairy.runner import Runner


class FakeScreen:
    """假抓屏：返回固定帧，坐标换算按主屏 (0,0)。"""

    def __init__(self, frame):
        self._frame = frame

    def grab(self, fresh_wait_ms=0):
        return self._frame

    def local_region(self, region):
        return region

    def to_global(self, x, y):
        return (x, y)

    def release(self):
        pass


FRAME = np.full((300, 400, 3), (50, 50, 50), dtype=np.uint8)


class RecordingClicks:
    """记录 actions.click 的调用，替代真实注入。"""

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


def run_flow(steps, tmp: Path, runner=None, poll=10):
    task = {
        "name": "t", "kind": "flow",
        "settings": {"poll_interval_ms": poll, "timeout_ms": 300},
        "steps": steps,
    }
    (tmp / "t.json").write_text(json.dumps(task, ensure_ascii=False), encoding="utf-8")
    r = runner or Runner(screen=FakeScreen(FRAME))
    r.run_file(tmp / "t.json")
    return r


class TestFlowRunner(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_linear_steps_execute_in_order(self):
        with RecordingClicks() as rec:
            run_flow([
                {"type": "click", "x": 100, "y": 200},
                {"type": "key", "key": "esc"},
                {"type": "wait", "ms": 10},
                {"type": "scroll", "dy": -3},
            ], self.dir)
        self.assertEqual(rec.clicks, [(100, 200)])
        self.assertEqual(rec.keys, ["esc"])

    def test_stop_step_ends_flow(self):
        with RecordingClicks() as rec:
            run_flow([
                {"type": "click", "x": 1, "y": 2},
                {"type": "stop"},
                {"type": "click", "x": 3, "y": 4},   # 不应执行
            ], self.dir)
        self.assertEqual(rec.clicks, [(1, 2)])

    def test_gate_pass_runs_step(self):
        with RecordingClicks() as rec:
            # always 门：立即命中
            run_flow([{"type": "click", "gate": {"type": "always", "timeout_ms": 500}}],
                     self.dir)
        self.assertEqual(len(rec.clicks), 1)

    def test_gate_timeout_skip(self):
        """模板门永不命中 + on_timeout=skip → 步骤被跳过，不点击。"""
        with tempfile.TemporaryDirectory() as t2:
            tpl = Path(t2) / "never.png"
            import cv2
            cv2.imwrite(str(tpl), np.zeros((20, 20, 3), dtype=np.uint8))
            with RecordingClicks() as rec:
                run_flow([
                    {"type": "click",
                     "gate": {"type": "template", "template": str(tpl),
                              "threshold": 0.99, "timeout_ms": 200,
                              "on_timeout": "skip"}},
                ], self.dir, poll=20)
        self.assertEqual(rec.clicks, [])

    def test_gate_timeout_abort(self):
        with tempfile.TemporaryDirectory() as t2:
            tpl = Path(t2) / "never.png"
            import cv2
            cv2.imwrite(str(tpl), np.zeros((20, 20, 3), dtype=np.uint8))
            with RecordingClicks() as rec:
                run_flow([
                    {"type": "click", "x": 1, "y": 1},
                    {"type": "click", "x": 2, "y": 2,
                     "gate": {"type": "template", "template": str(tpl),
                              "threshold": 0.99, "timeout_ms": 200,
                              "on_timeout": "abort"}},
                    {"type": "click", "x": 3, "y": 3},
                ], self.dir, poll=20)
        # abort 后后面的步骤不执行
        self.assertEqual(rec.clicks, [(1, 1)])

    def test_gate_click_hits_match_center(self):
        """门命中的 always 返回全屏框 → click 点中心 (200,150)。"""
        with RecordingClicks() as rec:
            run_flow([{"type": "click", "gate": {"type": "always", "timeout_ms": 500}}],
                     self.dir)
        self.assertEqual(rec.clicks[0], (200, 150))

    def test_invalid_step_type_raises(self):
        with self.assertRaises(ValueError):
            run_flow([{"type": "dance"}], self.dir)


class TestReplayToFlow(unittest.TestCase):
    def test_conversion(self):
        replay = {
            "name": "r", "kind": "replay",
            "events": [
                {"t": 0.0, "type": "key_down", "key": "tab"},
                {"t": 0.05, "type": "key_up", "key": "tab"},      # 丢弃
                {"t": 0.2, "type": "click", "x": 10, "y": 20},
                {"t": 1.5, "type": "click", "x": 30, "y": 40},    # 前面隔 1.3s → wait
                {"t": 1.6, "type": "scroll", "dy": -3},
            ],
        }
        flow = replay_to_flow(replay)
        self.assertEqual(flow["kind"], "flow")
        types = [s["type"] for s in flow["steps"]]
        # key_down → key；key_up 丢弃；间隔 ≥0.5s 插 wait
        self.assertEqual(types, ["key", "click", "wait", "click", "scroll"])
        self.assertEqual(flow["steps"][0]["key"], "tab")
        self.assertEqual(flow["steps"][1]["x"], 10)
        wait = flow["steps"][2]
        self.assertEqual(wait["ms"], 1300)

    def test_rejects_non_replay(self):
        with self.assertRaises(ValueError):
            replay_to_flow({"kind": "pipeline"})


if __name__ == "__main__":
    unittest.main()
