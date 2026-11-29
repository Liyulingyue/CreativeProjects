"""草稿生成测试：录制产物 → pipeline 草稿 → 模板能在原图上命中。"""
import json
import tempfile
import unittest
from pathlib import Path

import cv2
import numpy as np

from macrofairy.draft import build_draft
from macrofairy.condition import Condition


def make_shot(w=800, h=600, seed=11):
    """带纹理的测试画面：左侧红按钮、右侧绿按钮（纯色块会让模板匹配退化）。"""
    rng = np.random.default_rng(seed)
    img = rng.integers(20, 60, size=(h, w, 3), dtype=np.uint8)
    for (l, t, r, b), color in (((100, 100, 200, 160), (0, 0, 220)),
                                ((500, 300, 620, 380), (0, 200, 0))):
        patch = img[t:b, l:r].astype(np.int16)
        noise = rng.integers(0, 30, size=(b - t, r - l, 1))
        img[t:b, l:r] = np.clip(patch + color + noise, 0, 255).astype(np.uint8)
    return img


class TestDraft(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        (self.root / "tasks").mkdir()
        (self.root / "shots" / "demo").mkdir(parents=True)
        shot = make_shot()
        cv2.imwrite(str(self.root / "shots" / "demo" / "click_001.png"), shot)
        cv2.imwrite(str(self.root / "shots" / "demo" / "click_002.png"), shot)
        task = {
            "name": "demo", "kind": "replay",
            "events": [
                {"t": 0.0, "type": "key_down", "key": "tab"},
                {"t": 0.1, "type": "key_up", "key": "tab"},
                {"t": 0.5, "type": "click", "x": 150, "y": 130, "button": "left"},
                {"t": 1.5, "type": "click", "x": 560, "y": 340, "button": "left"},
            ],
        }
        (self.root / "tasks" / "demo.json").write_text(
            json.dumps(task, ensure_ascii=False), encoding="utf-8")

    def tearDown(self):
        self.tmp.cleanup()

    def test_draft_structure(self):
        out = self.root / "tasks" / "demo.pipeline.json"
        draft = build_draft(self.root / "tasks" / "demo.json", out)
        self.assertTrue(out.exists())
        self.assertEqual(draft["kind"], "pipeline")
        self.assertEqual(draft["entry"], ["点击1"])
        self.assertEqual(len(draft["nodes"]), 2)
        # 节点串成链
        self.assertEqual(draft["nodes"]["点击1"]["next"], ["点击2"])
        self.assertEqual(draft["nodes"]["点击2"]["next"], [])
        # 模板与掩码落盘
        tpl = draft["nodes"]["点击1"]["recognition"]["template"]
        self.assertTrue((self.root / tpl).exists(), tpl)
        mask = draft["nodes"]["点击1"]["recognition"]["mask"]
        self.assertTrue((self.root / mask).exists(), mask)

    def test_pre_actions_capture_keys(self):
        draft = build_draft(self.root / "tasks" / "demo.json")
        pre = draft["nodes"]["点击1"].get("pre_actions")
        self.assertIsNotNone(pre)
        self.assertEqual(pre[0]["key"], "tab")

    def test_generated_template_hits_original_shot(self):
        """生成的模板要能在原始截图上命中，且命中框中心就是原点击点。"""
        draft = build_draft(self.root / "tasks" / "demo.json")
        cond = Condition({"mode": "all",
                          "items": [draft["nodes"]["点击1"]["recognition"]]},
                         self.root / "tasks")
        shot = cv2.imread(str(self.root / "shots" / "demo" / "click_001.png"))
        self.assertTrue(cond.check(shot), "模板没命中")
        self.assertEqual(cond.last_match.center, (150, 130))

    def test_duplicate_click_reuses_template(self):
        """点同一个按钮两次 → 复用同一张模板。"""
        task = {
            "name": "demo", "kind": "replay",
            "events": [
                {"t": 0.0, "type": "click", "x": 150, "y": 130},
                {"t": 1.0, "type": "click", "x": 150, "y": 130},
            ],
        }
        (self.root / "tasks" / "dup.json").write_text(
            json.dumps(task, ensure_ascii=False), encoding="utf-8")
        # dup 的截图目录
        (self.root / "shots" / "dup").mkdir(parents=True, exist_ok=True)
        shot = make_shot()
        cv2.imwrite(str(self.root / "shots" / "dup" / "click_001.png"), shot)
        cv2.imwrite(str(self.root / "shots" / "dup" / "click_002.png"), shot)
        draft = build_draft(self.root / "tasks" / "dup.json")
        t1 = draft["nodes"]["点击1"]["recognition"]["template"]
        t2 = draft["nodes"]["点击2"]["recognition"]["template"]
        self.assertEqual(t1, t2)

    def test_missing_shot_is_reported(self):
        task = {"name": "demo", "kind": "replay",
                "events": [{"t": 0.0, "type": "click", "x": 10, "y": 10}]}
        (self.root / "tasks" / "noshot.json").write_text(
            json.dumps(task, ensure_ascii=False), encoding="utf-8")
        draft = build_draft(self.root / "tasks" / "noshot.json")
        self.assertEqual(draft["nodes"], {})
        self.assertIn("找不到截图", draft["notes"])

    def test_rejects_non_replay(self):
        (self.root / "tasks" / "pipe.json").write_text(
            json.dumps({"kind": "pipeline", "entry": ["a"], "nodes": {}}),
            encoding="utf-8")
        with self.assertRaises(ValueError):
            build_draft(self.root / "tasks" / "pipe.json")


if __name__ == "__main__":
    unittest.main()
