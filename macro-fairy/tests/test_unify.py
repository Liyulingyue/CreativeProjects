"""统一模型测试：任务 = 节点图；旧格式迁移；复合动作；「点→等消失」配对。"""
import json
import tempfile
import unittest
from pathlib import Path

import numpy as np

from macrofairy.runner import Runner
from macrofairy.unify import UNIFIED_KIND, to_nodes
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


class Recording:
    """记录 actions.click / actions.key，替代真实注入。"""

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


def texture(w, h):
    rng = np.random.default_rng(11)
    return rng.integers(0, 255, (h, w, 3), dtype=np.uint8)


def with_texture(img, l, t, w, h):
    img = img.copy()
    img[t:t + h, l:l + w] = texture(w, h)
    return img


class TestMigration(unittest.TestCase):
    def test_flow_becomes_chain(self):
        task = {"name": "f", "kind": "flow",
                "steps": [
                    {"type": "click", "x": 10, "y": 20},
                    {"type": "wait", "ms": 500},
                    {"type": "key", "key": "esc"},
                ]}
        new = to_nodes(task)
        self.assertEqual(new["kind"], UNIFIED_KIND)
        self.assertEqual(new["entry"], ["n1"])
        self.assertEqual(new["nodes"]["n1"]["next"], ["n2"])
        self.assertEqual(new["nodes"]["n2"]["next"], ["n3"])
        self.assertEqual(new["nodes"]["n3"]["next"], [])
        self.assertEqual(new["nodes"]["n1"]["action"], {"type": "click", "x": 10, "y": 20})
        self.assertEqual(new["nodes"]["n3"]["action"], {"type": "key", "key": "esc"})

    def test_flow_gate_becomes_condition(self):
        task = {"name": "f", "kind": "flow",
                "steps": [{"type": "click", "x": 1, "y": 2,
                           "gate": {"type": "template", "template": "a.png",
                                    "threshold": 0.9, "timeout_ms": 3000,
                                    "on_timeout": "skip"}}]}
        new = to_nodes(task)
        cond = new["nodes"]["n1"]["condition"]
        self.assertEqual(cond["items"][0]["type"], "template")
        self.assertEqual(cond["timeout_ms"], 3000)
        self.assertEqual(new["nodes"]["n1"]["on_timeout"], "next")

    def test_pipeline_becomes_graph(self):
        task = {"name": "p", "kind": "pipeline", "entry": ["a"],
                "nodes": {
                    "a": {"recognition": {"type": "template", "template": "a.png"},
                          "action": {"type": "click"}, "next": ["b"],
                          "timeout_ms": 2000},
                    "b": {"recognition": {"type": "always"},
                          "action": {"type": "stop"}, "next": []},
                }}
        new = to_nodes(task)
        self.assertEqual(new["entry"], ["n_a"])
        self.assertEqual(new["nodes"]["n_a"]["next"], ["n_b"])
        self.assertEqual(new["nodes"]["n_a"]["condition"]["items"][0]["type"], "template")
        # 入口节点超时 → 回入口重同步（旧的 pipeline 语义）
        self.assertEqual(new["nodes"]["n_a"]["on_timeout"], "fallback")
        self.assertEqual(new["nodes"]["n_b"]["on_timeout"], "next")

    def test_replay_becomes_nodes(self):
        task = {"name": "r", "kind": "replay",
                "events": [{"t": 0.0, "type": "click", "x": 5, "y": 6}]}
        new = to_nodes(task)
        self.assertEqual(new["kind"], UNIFIED_KIND)
        self.assertEqual(len(new["nodes"]), 1)
        self.assertEqual(new["nodes"]["n1"]["action"]["x"], 5)


class TestUnifiedRunner(unittest.TestCase):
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

    def test_chain_runs_in_order(self):
        task = {"name": "t", "kind": UNIFIED_KIND, "entry": ["n1"],
                "nodes": {
                    "n1": {"name": "a", "action": {"type": "click", "x": 1, "y": 2}, "next": ["n2"]},
                    "n2": {"name": "b", "action": {"type": "key", "key": "esc"}, "next": []},
                }}
        with Recording() as rec:
            self._run(task, [BLANK])
        self.assertEqual(rec.clicks, [(1, 2)])
        self.assertEqual(rec.keys, ["esc"])

    def test_sequence_action_runs_sub_actions_in_order(self):
        task = {"name": "t", "kind": UNIFIED_KIND, "entry": ["n1"],
                "nodes": {
                    "n1": {"name": "a", "action": {"type": "sequence", "steps": [
                        {"type": "key", "key": "tab"},
                        {"type": "click", "x": 7, "y": 8},
                    ]}, "next": []},
                }}
        with Recording() as rec:
            self._run(task, [BLANK])
        self.assertEqual(rec.keys, ["tab"])
        self.assertEqual(rec.clicks, [(7, 8)])

    def test_node_condition_blocks_until_satisfied(self):
        import cv2
        tpl = self.dir / "btn.png"
        cv2.imwrite(str(tpl), texture(40, 20))
        target = with_texture(BLANK, 20, 30, 40, 20)
        task = {"name": "t", "kind": UNIFIED_KIND, "entry": ["n1"],
                "settings": {"poll_interval_ms": 10, "timeout_ms": 1000},
                "nodes": {
                    "n1": {"name": "a", "action": {"type": "click"},
                           "condition": {"mode": "all", "timeout_ms": 1000,
                                         "on_timeout": "next",
                                         "items": [{"type": "template",
                                                    "template": str(tpl),
                                                    "threshold": 0.9}]},
                           "next": []},
                }}
        with Recording() as rec:
            self._run(task, [BLANK, BLANK, target])
        # 点的是条件命中的框中心 (40, 40)
        self.assertEqual(rec.clicks, [(40, 40)])

    def test_condition_timeout_next_skips_node(self):
        import cv2
        tpl = self.dir / "never.png"
        cv2.imwrite(str(tpl), texture(20, 20))
        task = {"name": "t", "kind": UNIFIED_KIND, "entry": ["n1"],
                "settings": {"poll_interval_ms": 10, "timeout_ms": 100},
                "nodes": {
                    "n1": {"name": "a", "action": {"type": "click", "x": 1, "y": 1},
                           "condition": {"mode": "all", "timeout_ms": 60,
                                         "on_timeout": "next",
                                         "items": [{"type": "template",
                                                    "template": str(tpl),
                                                    "threshold": 0.99}]},
                           "next": []},
                }}
        with Recording() as rec:
            self._run(task, [BLANK, BLANK])
        self.assertEqual(rec.clicks, [])

    def test_click_gone_pair_clicks_then_waits_for_gone(self):
        """配对项：先点一下，等它消失。"""
        import cv2
        tpl = self.dir / "popup.png"
        cv2.imwrite(str(tpl), texture(30, 30))
        popup = with_texture(BLANK, 50, 50, 30, 30)
        task = {"name": "t", "kind": UNIFIED_KIND, "entry": ["n1"],
                "settings": {"poll_interval_ms": 10, "timeout_ms": 1000},
                "nodes": {
                    "n1": {"name": "a", "action": {"type": "wait", "ms": 1},
                           "condition": {"mode": "all", "timeout_ms": 800,
                                         "on_timeout": "next",
                                         "items": [{"type": "click_gone",
                                                    "point": [123, 456],
                                                    "template": str(tpl),
                                                    "threshold": 0.9}]},
                           "next": []},
                }}
        with Recording() as rec:
            self._run(task, [popup, popup, BLANK])
        self.assertEqual(rec.clicks, [(123, 456)])


class TestUnifiedValidation(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_empty_task_is_only_a_warning(self):
        problems, warnings = validate_task(
            {"name": "t", "kind": UNIFIED_KIND, "entry": [], "nodes": {}}, self.dir)
        self.assertEqual(problems, [])
        self.assertTrue(any("还没有节点" in w for w in warnings))

    def test_missing_entry_problem(self):
        problems, _ = validate_task({
            "name": "t", "kind": UNIFIED_KIND, "entry": [],
            "nodes": {"n1": {"name": "a", "action": {"type": "wait", "ms": 1},
                              "next": []}}}, self.dir)
        self.assertTrue(any("入口节点" in p for p in problems))

    def test_next_target_must_exist(self):
        problems, _ = validate_task({
            "name": "t", "kind": UNIFIED_KIND, "entry": ["n1"],
            "nodes": {"n1": {"name": "a", "action": {"type": "wait", "ms": 1},
                              "next": ["nX"]}}}, self.dir)
        self.assertTrue(any("不存在的节点" in p for p in problems))

    def test_on_timeout_policy_checked(self):
        problems, _ = validate_task({
            "name": "t", "kind": UNIFIED_KIND, "entry": ["n1"],
            "nodes": {"n1": {"name": "a", "action": {"type": "wait", "ms": 1},
                              "on_timeout": "whatever", "next": []}}}, self.dir)
        self.assertTrue(any("on_timeout" in p for p in problems))


if __name__ == "__main__":
    unittest.main()
