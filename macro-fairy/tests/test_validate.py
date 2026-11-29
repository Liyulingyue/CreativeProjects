"""任务校验测试（统一模型：任务 = 节点图）。"""
import json
import tempfile
import unittest
from pathlib import Path

from macrofairy.validate import describe_task, validate_task


BASE_TASK = {
    "name": "t", "kind": "nodes",
    "settings": {"timeout_ms": 5000},
    "entry": ["n1"],
    "nodes": {
        "n1": {"name": "a", "action": {"type": "click", "x": 10, "y": 20},
               "next": ["n2"]},
        "n2": {"name": "b", "action": {"type": "screenshot"},
               "next": []},
    },
}


class TestValidate(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_ok_task(self):
        problems, warnings = validate_task(BASE_TASK, self.dir)
        self.assertEqual(problems, [])
        self.assertEqual(warnings, [])

    def test_legacy_kind_is_reported(self):
        problems, _ = validate_task({"kind": "pipeline", "nodes": {}}, self.dir)
        self.assertTrue(any("旧格式" in p for p in problems))

    def test_missing_next_target(self):
        task = json.loads(json.dumps(BASE_TASK))
        task["nodes"]["n1"]["next"] = ["nope"]
        problems, _ = validate_task(task, self.dir)
        self.assertTrue(any("next" in p for p in problems))

    def test_missing_entry_node(self):
        task = json.loads(json.dumps(BASE_TASK))
        task["entry"] = ["ghost"]
        problems, _ = validate_task(task, self.dir)
        self.assertTrue(any("entry" in p for p in problems))

    def test_missing_template_file(self):
        task = json.loads(json.dumps(BASE_TASK))
        task["nodes"]["n1"]["condition"] = {
            "mode": "all", "items": [{"type": "template", "template": "nope.png"}]}
        problems, _ = validate_task(task, self.dir)
        self.assertTrue(any("nope.png" in p for p in problems))

    def test_template_file_exists(self):
        (self.dir / "ok.png").write_bytes(b"x")
        task = json.loads(json.dumps(BASE_TASK))
        task["nodes"]["n1"]["condition"] = {
            "mode": "all", "items": [{"type": "template", "template": "ok.png"}]}
        problems, _ = validate_task(task, self.dir)
        self.assertEqual(problems, [])

    def test_unknown_action_type(self):
        task = json.loads(json.dumps(BASE_TASK))
        task["nodes"]["n1"]["action"] = {"type": "dance"}
        problems, _ = validate_task(task, self.dir)
        self.assertTrue(any("dance" in p for p in problems))

    def test_multi_template_spec_assets(self):
        (self.dir / "a.png").write_bytes(b"x")
        task = json.loads(json.dumps(BASE_TASK))
        task["nodes"]["n1"]["condition"] = {
            "mode": "all",
            "items": [{"type": "template", "mode": "or",
                       "templates": ["a.png", {"template": "missing.png"}]}]}
        problems, _ = validate_task(task, self.dir)
        self.assertTrue(any("missing.png" in p for p in problems))

    def test_click_without_coords_needs_condition(self):
        task = json.loads(json.dumps(BASE_TASK))
        task["nodes"]["n1"]["action"] = {"type": "click"}
        problems, _ = validate_task(task, self.dir)
        self.assertTrue(any("缺少坐标" in p for p in problems))
        # 有了条件（点命中框中心）就合法
        task["nodes"]["n1"]["condition"] = {
            "mode": "all", "items": [{"type": "always"}]}
        problems, _ = validate_task(task, self.dir)
        self.assertEqual(problems, [])

    def test_sequence_action(self):
        task = json.loads(json.dumps(BASE_TASK))
        task["nodes"]["n1"]["action"] = {"type": "sequence", "steps": [
            {"type": "key", "key": "tab"},
            {"type": "click", "x": 1, "y": 2},
        ]}
        problems, _ = validate_task(task, self.dir)
        self.assertEqual(problems, [])

    def test_empty_sequence_action(self):
        task = json.loads(json.dumps(BASE_TASK))
        task["nodes"]["n1"]["action"] = {"type": "sequence", "steps": []}
        problems, _ = validate_task(task, self.dir)
        self.assertTrue(any("子动作" in p for p in problems))

    def test_on_timeout_policy(self):
        task = json.loads(json.dumps(BASE_TASK))
        task["nodes"]["n1"]["on_timeout"] = "whatever"
        problems, _ = validate_task(task, self.dir)
        self.assertTrue(any("on_timeout" in p for p in problems))

    def test_describe_task(self):
        lines = describe_task(BASE_TASK, self.dir)
        self.assertTrue(any("nodes" in l for l in lines))
        self.assertTrue(any("a" in l for l in lines))


if __name__ == "__main__":
    unittest.main()
