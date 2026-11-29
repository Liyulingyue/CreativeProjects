"""编辑器后端 API 测试。"""
import json
import threading
import unittest
import urllib.request
from http.server import ThreadingHTTPServer

from macrofairy.server import Handler


class TestServer(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.httpd = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        cls.port = cls.httpd.server_address[1]
        cls.thread = threading.Thread(target=cls.httpd.serve_forever, daemon=True)
        cls.thread.start()

    @classmethod
    def tearDownClass(cls):
        cls.httpd.shutdown()

    def url(self, path):
        return f"http://127.0.0.1:{self.port}{path}"

    def get_json(self, path):
        from urllib.parse import quote
        # 把 query 参数值 URL 编码（中文路径等）
        if "?" in path:
            base, qs = path.split("?", 1)
            parts = []
            for kv in qs.split("&"):
                k, _, v = kv.partition("=")
                parts.append(f"{k}={quote(v, safe='')}")
            path = base + "?" + "&".join(parts)
        with urllib.request.urlopen(self.url(path), timeout=10) as resp:
            return json.loads(resp.read().decode("utf-8"))

    def post_json(self, path, payload):
        req = urllib.request.Request(
            self.url(path), method="POST",
            data=json.dumps(payload).encode("utf-8"),
            headers={"Content-Type": "application/json"})
        with urllib.request.urlopen(req, timeout=10) as resp:
            return json.loads(resp.read().decode("utf-8"))

    def post_json_quiet(self, path, payload):
        """失败也当成功（清理残留用）。"""
        try:
            return self.post_json(path, payload)
        except Exception:
            return {}

    def test_health(self):
        data = self.get_json("/api/health")
        self.assertTrue(data["ok"])
        self.assertIn("root", data)

    def test_tree(self):
        data = self.get_json("/api/tree")
        self.assertIn("tasks", data)
        self.assertIn("assets", data)
        self.assertIn("shots", data)

    def test_task_roundtrip_is_readonly(self):
        # 旧格式的任务会先迁移成统一模型（内存里）
        data = self.get_json("/api/task?name=tasks/example.demo.json")
        self.assertEqual(data["task"]["kind"], "nodes")
        self.assertIn("nodes", data["task"])

    def test_path_traversal_blocked(self):
        with self.assertRaises(Exception):
            self.get_json("/api/image?path=../../etc/passwd")

    def test_validate_endpoint(self):
        task = {"name": "t", "kind": "nodes", "entry": ["n1"],
                "nodes": {"n1": {"name": "a", "action": {"type": "stop"}, "next": []}}}
        data = self.post_json("/api/validate", {"name": "tasks/x.json", "task": task})
        self.assertEqual(data["problems"], [])

    def test_task_new_and_delete(self):
        # 幂等：先清掉可能的残留
        self.post_json_quiet("/api/task/delete", {"name": "tasks/uitest_任务_1.json"})
        data = self.post_json("/api/task/new", {"name": "uitest/任务:1"})
        self.assertTrue(data["ok"])
        self.assertEqual(data["path"], "tasks/uitest_任务_1.json")
        path = data["path"]
        task = self.get_json(f"/api/task?name={path}")["task"]
        self.assertEqual(task["kind"], "nodes")   # 统一模型：节点图
        # 重复创建要报错
        with self.assertRaises(Exception):
            self.post_json("/api/task/new", {"name": "uitest/任务:1"})
        self.post_json("/api/task/delete", {"name": path})
        with self.assertRaises(Exception):
            self.get_json(f"/api/task?name={path}")

    def test_task_delete_rejects_outside_tasks(self):
        with self.assertRaises(Exception):
            self.post_json("/api/task/delete", {"name": "README.md"})

    def test_draft_endpoint(self):
        import cv2
        import numpy as np
        from macrofairy.server import ROOT
        # 造一个最小 replay + 截图（shots 目录名 = replay 任务名）
        shots = ROOT / "shots" / "_uitest_replay"
        shots.mkdir(parents=True, exist_ok=True)
        rng = np.random.default_rng(5)
        img = rng.integers(0, 255, size=(200, 300, 3), dtype=np.uint8)
        cv2.imwrite(str(shots / "click_001.png"), img)
        replay = ROOT / "tasks" / "_uitest_replay.json"
        replay.write_text(json.dumps({
            "name": "_uitest_replay", "kind": "replay",
            "events": [{"t": 0, "type": "click", "x": 150, "y": 100}]},
            ensure_ascii=False), encoding="utf-8")
        try:
            data = self.post_json("/api/draft", {"task": "tasks/_uitest_replay.json"})
            self.assertTrue(data["ok"])
            self.assertEqual(data["nodes"], 1)
            self.assertIn("pipeline", data["path"])
            self.post_json("/api/task/delete", {"name": data["path"]})
        finally:
            replay.unlink(missing_ok=True)
            import shutil
            shutil.rmtree(shots, ignore_errors=True)
            shutil.rmtree(ROOT / "assets" / "templates" / "_uitest_replay",
                          ignore_errors=True)

    def test_record_status_idle(self):
        data = self.get_json("/api/record/status")
        self.assertFalse(data["recording"])

    def test_record_start_stop_roundtrip(self):
        """录制开始/停止走 Recorder 正常出口，产物落盘。"""
        name = "uitestrec"
        # 幂等：清残留
        self.post_json_quiet("/api/task/delete", {"name": f"tasks/{name}.json"})
        data = self.post_json("/api/record/start", {"name": name})
        self.assertTrue(data["ok"])
        # 不做任何操作，直接结束
        stop = self.post_json("/api/record/stop", {})
        self.assertTrue(stop["ok"])
        self.assertEqual(stop["task"], f"tasks/{name}.json")
        with urllib.request.urlopen(self.url(f"/api/task?name={stop['task']}")) as resp:
            task = json.loads(resp.read().decode("utf-8"))["task"]
        # 录制产物自动转成统一模型（节点图）
        self.assertEqual(task["kind"], "nodes")
        self.assertIn("nodes", task)
        self.post_json("/api/task/delete", {"name": stop["task"]})

    def test_record_append_into_existing_task(self):
        """录一段 → 追加进已有任务末尾（这条路径曾经因为函数改名而断掉）。"""
        target = "uitestappend"
        self.post_json_quiet("/api/task/delete", {"name": f"tasks/{target}.json"})
        self.post_json("/api/task/new", {"name": target})
        with urllib.request.urlopen(self.url(f"/api/task?name=tasks/{target}.json")) as resp:
            before = json.loads(resp.read().decode("utf-8"))["task"]
        # 录一段（追加模式）
        self.post_json("/api/record/start", {"name": "uitestrec2",
                                             "append_to": f"tasks/{target}.json"})
        stop = self.post_json("/api/record/stop", {})
        self.assertTrue(stop["ok"])
        self.assertEqual(stop["task"], f"tasks/{target}.json")
        with urllib.request.urlopen(self.url(f"/api/task?name=tasks/{target}.json")) as resp:
            after = json.loads(resp.read().decode("utf-8"))["task"]
        self.assertEqual(after["kind"], "nodes")
        # 目标任务还在，原来的节点没丢
        self.assertEqual(len(after["nodes"]) >= len(before["nodes"]), True)
        # 中间产物已被清掉
        with self.assertRaises(Exception):
            self.get_json("/api/task?name=tasks/uitestrec2.json")
        self.post_json_quiet("/api/task/delete", {"name": f"tasks/{target}.json"})

    def test_match_endpoint(self):
        import cv2
        import numpy as np
        from macrofairy.server import ROOT
        rng = np.random.default_rng(3)
        img = rng.integers(0, 255, size=(120, 160, 3), dtype=np.uint8)
        tmp = ROOT / "shots" / "_test_tmp.png"
        tmp.parent.mkdir(parents=True, exist_ok=True)
        cv2.imwrite(str(tmp), img)
        tpl = ROOT / "shots" / "_test_tmp_tpl.png"
        cv2.imwrite(str(tpl), img[20:60, 30:70])
        try:
            data = self.post_json("/api/match", {
                "image": "shots/_test_tmp.png",
                "template": "shots/_test_tmp_tpl.png",
                "threshold": 0.8})
            self.assertTrue(data["ok"])
            self.assertTrue(data["hits"])
            self.assertEqual(data["hits"][0]["rect"], [30, 20, 70, 60])
        finally:
            tmp.unlink(missing_ok=True)
            tpl.unlink(missing_ok=True)


if __name__ == "__main__":
    unittest.main()
