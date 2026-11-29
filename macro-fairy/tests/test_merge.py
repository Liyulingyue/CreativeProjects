"""追加 / 录制转动作的测试（统一模型：任务 = 节点图）。"""
import json
import tempfile
import unittest
from pathlib import Path

from macrofairy.merge import append_nodes, chain_order, recording_to_action, unique_name
from macrofairy.unify import UNIFIED_KIND, to_nodes


def make_task(stem="t", names=("a", "b"), kind=UNIFIED_KIND):
    """一个带若干节点的任务（旧格式的话稍后会被迁移）。"""
    if kind == UNIFIED_KIND:
        nodes = {}
        for i, n in enumerate(names):
            nodes[f"n{i+1}"] = {
                "name": n,
                "action": {"type": "wait", "ms": 10 * (i + 1)},
                "next": [f"n{i+2}"] if i + 1 < len(names) else [],
            }
        return {"name": stem, "kind": UNIFIED_KIND, "entry": ["n1"], "nodes": nodes}
    return {"name": stem, "kind": "flow",
            "steps": [{"type": "wait", "ms": 10 * (i + 1)} for i in range(len(names))]}


class TestAppendNodes(unittest.TestCase):
    def test_appends_source_nodes_and_links_to_tail(self):
        target = make_task("t", ("x",))
        source = make_task("s", ("p", "q"))
        info = append_nodes(target, source)
        self.assertEqual(info["kind"], UNIFIED_KIND)
        self.assertEqual(info["added"], 2)
        # 原节点接到新链上
        self.assertEqual(target["nodes"]["n1"]["next"], [info["names"][0]])
        # 新节点自己串成链
        self.assertEqual(target["nodes"][info["names"][0]]["next"], [info["names"][1]])
        self.assertEqual(target["nodes"][info["names"][1]]["next"], [])
        # 名字与动作都搬过来了
        self.assertEqual(target["nodes"][info["names"][1]]["name"], "q")
        self.assertEqual(target["nodes"][info["names"][1]]["action"]["ms"], 20)

    def test_name_collision_gets_suffix(self):
        target = make_task("t", ("p",))
        source = make_task("s", ("p",))
        info = append_nodes(target, source)
        self.assertNotIn("p", info["names"])
        # 显示名也要唯一（id 不会撞，因为 id 是 n_<名字>）
        new_node = target["nodes"][info["names"][0]]
        self.assertEqual(new_node["name"], "p_2")

    def test_empty_target_becomes_entry(self):
        target = {"name": "t", "kind": UNIFIED_KIND, "entry": [], "nodes": {}}
        info = append_nodes(target, make_task("s", ("p",)))
        self.assertEqual(target["entry"], [info["names"][0]])

    def test_append_twice_accumulates(self):
        target = {"name": "t", "kind": UNIFIED_KIND, "entry": [], "nodes": {}}
        append_nodes(target, make_task("s", ("p",)))
        append_nodes(target, make_task("s2", ("q",)))
        self.assertEqual(len(target["nodes"]), 2)

    def test_legacy_target_migrates_in_place(self):
        target = make_task("t", ("x",), kind="flow")
        append_nodes(target, make_task("s", ("p",)))
        # 目标原地变成统一模型
        self.assertEqual(target["kind"], UNIFIED_KIND)
        self.assertEqual(len(target["nodes"]), 2)

    def test_legacy_source_is_migrated(self):
        target = make_task("t", ("x",))
        source = make_task("s", ("p", "q"), kind="flow")
        info = append_nodes(target, source)
        self.assertEqual(info["added"], 2)

    def test_conditions_are_copied(self):
        target = make_task("t", ("x",))
        source = make_task("s", ("p",))
        source["nodes"]["n1"]["condition"] = {
            "mode": "all", "timeout_ms": 3000,
            "items": [{"type": "always"}]}
        info = append_nodes(target, source)
        cond = target["nodes"][info["names"][0]]["condition"]
        self.assertEqual(cond["items"][0]["type"], "always")


class TestRecordingToAction(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_whole_recording_becomes_sequence(self):
        doc = {
            "name": "r", "kind": "replay",
            "events": [
                {"t": 0.0, "type": "key_down", "key": "tab"},
                {"t": 0.2, "type": "key_up", "key": "tab"},     # 丢弃
                {"t": 0.5, "type": "click", "x": 10, "y": 20},
                {"t": 1.4, "type": "scroll", "dy": -3},
            ],
        }
        path = self.dir / "r.json"
        path.write_text(json.dumps(doc), encoding="utf-8")
        action = recording_to_action(path)
        self.assertEqual(action["type"], "sequence")
        types = [s["type"] for s in action["steps"]]
        # key_up 不算动作；≥300ms 的间隔保留成等待
        self.assertEqual(types, ["key", "wait", "click", "wait", "scroll"])
        self.assertEqual(action["steps"][0]["key"], "tab")
        self.assertEqual(action["steps"][2]["x"], 10)
        self.assertEqual(action["steps"][1]["ms"], 500)   # key→click 的间隔
        self.assertAlmostEqual(action["steps"][3]["ms"], 900, delta=1)  # click→scroll


class TestHelpers(unittest.TestCase):
    def test_unique_name(self):
        nodes = {"a": {}, "a_2": {}}
        self.assertEqual(unique_name(nodes, "a"), "a_3")
        self.assertEqual(unique_name(nodes, "b"), "b")

    def test_chain_order_walks_from_entry(self):
        nodes = {"a": {"next": ["b"]}, "b": {"next": []}, "c": {"next": []}}
        self.assertEqual(chain_order(nodes, ["a"]), ["a", "b"])

    def test_to_nodes_is_idempotent(self):
        doc = make_task("t", ("a",))
        once = to_nodes(doc)
        self.assertEqual(once["kind"], UNIFIED_KIND)
        self.assertIs(to_nodes(once), once)


if __name__ == "__main__":
    unittest.main()
