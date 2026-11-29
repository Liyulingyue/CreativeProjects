"""编辑器后端：纯标准库的本地 HTTP 服务（不引新依赖）。

提供 JSON API + 静态资源托管：
- 任务读写与校验（复用 validate.py）
- 截图/素材列表、静态图片服务
- 框选裁模板、模板匹配预览
- 启动任务并轮询运行日志

只监听 127.0.0.1。所有路径都限制在项目根目录内。
"""
from __future__ import annotations

import json
import mimetypes
import os
import subprocess
import sys
import threading
import time
import webbrowser
from collections import deque
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlparse

import cv2
import numpy as np

from .validate import describe_task, validate_task
from .unify import UNIFIED_KIND, is_unified, to_nodes
from .imgio import imread_u, imwrite_u

ROOT = Path(__file__).resolve().parent.parent
TASKS_DIR = ROOT / "tasks"
ASSETS_DIR = ROOT / "assets"
SHOTS_DIR = ROOT / "shots"
EDITOR_DIST = ROOT / "editor" / "dist"

MIME = {".png": "image/png", ".jpg": "image/jpeg", ".jpeg": "image/jpeg",
        ".webp": "image/webp", ".gif": "image/gif", ".svg": "image/svg+xml",
        ".js": "text/javascript", ".css": "text/css", ".html": "text/html",
        ".json": "application/json"}


# ---------------------------------------------------------------- 运行管理

class RunManager:
    """起一个子进程跑任务，把输出行攒起来供前端轮询。"""

    def __init__(self):
        self._lock = threading.Lock()
        self._runs: dict[str, dict] = {}

    def start(self, task_rel: str) -> str:
        run_id = f"r{int(time.time() * 1000) % 10_000_000}"
        proc = subprocess.Popen(
            [sys.executable, "-m", "macrofairy", "run", task_rel],
            cwd=str(ROOT), stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            text=True, encoding="utf-8", errors="replace", bufsize=1,
        )
        state = {"id": run_id, "proc": proc, "lines": deque(maxlen=2000),
                 "state": "running", "task": task_rel}
        with self._lock:
            self._runs[run_id] = state

        def pump():
            for line in proc.stdout:
                with self._lock:
                    state["lines"].append(line.rstrip("\n"))
            proc.wait()
            with self._lock:
                state["state"] = "finished" if proc.returncode == 0 else "failed"

        threading.Thread(target=pump, daemon=True).start()
        return run_id

    def status(self, run_id: str, since: int = 0) -> dict:
        with self._lock:
            state = self._runs.get(run_id)
            if not state:
                return {"state": "unknown"}
            lines = list(state["lines"])
        return {
            "state": state["state"],
            "task": state["task"],
            "total": len(lines),
            "lines": lines[since:],
            "returncode": state["proc"].returncode,
        }

    def stop(self, run_id: str) -> bool:
        with self._lock:
            state = self._runs.get(run_id)
            if not state:
                return False
            proc = state["proc"]
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                proc.kill()
        return True

    def running(self) -> bool:
        with self._lock:
            return any(s["proc"].poll() is None for s in self._runs.values())


RUNS = RunManager()


# ---------------------------------------------------------------- 录制管理

class RecordManager:
    """把 Recorder 跑在服务进程的线程里，让「录制」变成编辑器里的一个按钮。

    结束录制走 Recorder 的正常出口（与按 F10 等价），事件 JSON 与点击截屏
    都会正常落盘。stop 后把 replay 产物转换成 flow（事件流）——flow 是
    主任务模型；append_to 指定目标 flow 时把步骤追加进去（录制 = 往事件流
    里填料）。
    """

    def __init__(self):
        self._lock = threading.Lock()
        self._rec = None
        self._thread = None
        self._path: Path | None = None
        self._append_to: str | None = None
        self._keep_replay = False
        self._done = threading.Event()

    def start(self, out_rel: str, append_to: str | None = None,
              keep_replay: bool = False):
        with self._lock:
            if self._thread is not None and self._thread.is_alive():
                raise RuntimeError("已有录制在进行，先结束当前录制")
            path = _safe_path(out_rel)
            if append_to:
                append_path = _safe_path(append_to)
                if not append_path.exists():
                    raise RuntimeError(f"要追加的任务不存在: {append_to}")
            elif path.exists():
                raise RuntimeError(f"任务已存在: {out_rel}")
            path.parent.mkdir(parents=True, exist_ok=True)
            from .recorder import Recorder
            self._done.clear()
            self._path = path
            self._append_to = append_to
            self._keep_replay = keep_replay
            self._rec = Recorder(out_path=path, save_shots=True,
                                 shot_dir=SHOTS_DIR / path.stem)

        def _run():
            self._rec.start()      # 阻塞到 F10 或 stop()
            self._done.set()

        self._thread = threading.Thread(target=_run, daemon=True)
        self._thread.start()

    def stop(self) -> str | None:
        with self._lock:
            rec, path, append_to = self._rec, self._path, self._append_to
            keep_replay = self._keep_replay
            self._rec = None
            self._keep_replay = False
        if rec is None or path is None:
            return None
        rec._stop = True           # Recorder 的正常退出开关
        self._done.wait(timeout=15)
        rel = path.relative_to(ROOT).as_posix()
        if append_to:
            rel = self._append_into(append_to, path)
            path.unlink(missing_ok=True)   # 中间 replay 产物不再保留
        elif keep_replay:
            # 保持录制产物形态：给「用录制配节点」用
            pass
        else:
            # 录制产物直接转成统一节点模型（一条链）
            from .unify import to_nodes
            doc = json.loads(path.read_text(encoding="utf-8"))
            path.write_text(json.dumps(to_nodes(doc), ensure_ascii=False, indent=2),
                            encoding="utf-8")
        return rel

    @staticmethod
    def _append_into(target_rel: str, replay_path: Path) -> str:
        """把录制内容追加进目标任务末尾（录到的每个动作变成一个节点）。"""
        from .merge import append_nodes
        target = _safe_path(target_rel)
        doc = json.loads(target.read_text(encoding="utf-8"))
        replay = json.loads(replay_path.read_text(encoding="utf-8"))
        append_nodes(doc, replay)
        target.write_text(json.dumps(doc, ensure_ascii=False, indent=2),
                          encoding="utf-8")
        return target.relative_to(ROOT).as_posix()

    def status(self) -> dict:
        with self._lock:
            rec, path, append_to = self._rec, self._path, self._append_to
            alive = self._thread is not None and self._thread.is_alive()
        if rec is None or not alive:
            return {"recording": False}
        return {
            "recording": True,
            "elapsed": round(time.perf_counter() - rec.t0, 1),
            "events": len(rec.events),
            "clicks": sum(1 for e in rec.events if e.get("type") == "click"),
            "task": path.relative_to(ROOT).as_posix() if path else None,
            "append_to": append_to,
        }


RECORDS = RecordManager()


def _sanitize_name(name: str) -> str:
    """任务名只留 中文/字母/数字/下划线/连字符，其余替换成 _。"""
    import re
    name = (name or "").strip()
    cleaned = re.sub(r"[^\w\u4e00-\u9fff-]+", "_", name)
    cleaned = cleaned.strip("_") or "task"
    return cleaned[:60]


# ---------------------------------------------------------------- 工具

def _safe_path(rel: str) -> Path:
    """把相对路径解析成项目内的绝对路径；越界直接拒绝。"""
    p = (ROOT / rel).resolve()
    if not str(p).startswith(str(ROOT.resolve())):
        raise ValueError(f"路径越界: {rel}")
    return p


def _list_images(folder: Path, recursive: bool = True) -> list[dict]:
    out: list[dict] = []
    if not folder.exists():
        return out
    it = folder.rglob("*") if recursive else folder.glob("*")
    for f in sorted(it):
        if f.suffix.lower() in (".png", ".jpg", ".jpeg", ".webp", ".gif") and f.is_file():
            img = imread_u(str(f))
            h, w = (img.shape[:2] if img is not None else (0, 0))
            out.append({
                "path": f.relative_to(ROOT).as_posix(),
                "name": f.name,
                "width": w, "height": h,
                "size": f.stat().st_size,
            })
    return out


def _match_template(image: np.ndarray, template: np.ndarray,
                    threshold: float = 0.8, mask: np.ndarray | None = None,
                    top: int = 5) -> list[dict]:
    """模板匹配预览：返回按置信度排序的命中框。"""
    if image is None or template is None:
        return []
    ih, iw = image.shape[:2]
    th, tw = template.shape[:2]
    if th > ih or tw > iw:
        return []
    method = cv2.TM_CCORR_NORMED if mask is not None else cv2.TM_CCOEFF_NORMED
    res = cv2.matchTemplate(image, template, method, mask=mask)
    flat = res.flatten()
    hits: list[dict] = []
    work = res.copy()
    for _ in range(top):
        _, max_val, _, max_loc = cv2.minMaxLoc(work)
        if not np.isfinite(max_val) or max_val < threshold:
            break
        l, t = max_loc
        hits.append({
            "rect": [int(l), int(t), int(l + tw), int(t + th)],
            "confidence": round(float(max_val), 4),
        })
        # 抑制邻域，避免同一个目标被重复报出
        x0 = max(0, l - tw // 2)
        y0 = max(0, t - th // 2)
        x1 = min(work.shape[1], l + tw // 2 + 1)
        y1 = min(work.shape[0], t + th // 2 + 1)
        work[y0:y1, x0:x1] = -1
    return hits


# ---------------------------------------------------------------- HTTP

class Handler(BaseHTTPRequestHandler):
    server_version = "macrofairy-editor"

    def log_message(self, fmt, *args):  # 静音默认日志
        pass

    # ---- 基础响应 ----

    def _send(self, code: int, body: bytes, ctype: str = "application/json"):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def _json(self, obj, code: int = 200):
        self._send(code, json.dumps(obj, ensure_ascii=False).encode("utf-8"))

    def _body(self) -> dict:
        length = int(self.headers.get("Content-Length") or 0)
        if not length:
            return {}
        raw = self.rfile.read(length)
        try:
            return json.loads(raw.decode("utf-8"))
        except json.JSONDecodeError:
            return {}

    # ---- 路由 ----

    def do_GET(self):
        parsed = urlparse(self.path)
        route = parsed.path
        query = parse_qs(parsed.query)
        try:
            if route.startswith("/api/"):
                return self._api_get(route, query)
            return self._static(route)
        except Exception as exc:  # 出错也返回 JSON，前端好显示
            self._json({"error": str(exc)}, 500)

    def do_PUT(self):
        parsed = urlparse(self.path)
        query = parse_qs(parsed.query)
        try:
            if parsed.path == "/api/task":
                return self._api_put_task(query)
        except Exception as exc:
            self._json({"error": str(exc)}, 500)

    def do_POST(self):
        parsed = urlparse(self.path)
        try:
            body = self._body()
            if parsed.path == "/api/crop":
                return self._api_crop(body)
            if parsed.path == "/api/match":
                return self._api_match(body)
            if parsed.path == "/api/validate":
                return self._api_validate(body)
            if parsed.path == "/api/run":
                return self._api_run(body)
            if parsed.path == "/api/run/stop":
                return self._json({"ok": RUNS.stop(body.get("id", ""))})
            if parsed.path == "/api/screen":
                return self._api_screen(body)
            if parsed.path == "/api/record/start":
                return self._api_record_start(body)
            if parsed.path == "/api/record/stop":
                return self._api_record_stop(body)
            if parsed.path == "/api/draft":
                return self._api_draft(body)
            if parsed.path == "/api/task/new":
                return self._api_task_new(body)
            if parsed.path == "/api/task/delete":
                return self._api_task_delete(body)
            if parsed.path == "/api/append":
                return self._api_append(body)
            if parsed.path == "/api/asset":
                return self._api_asset(body)
            if parsed.path == "/api/apply-recording":
                return self._api_apply_recording(body)
        except Exception as exc:
            self._json({"error": str(exc)}, 500)

    # ---- API 实现 ----

    def _api_get(self, route: str, query: dict):
        if route == "/api/health":
            return self._json({
                "ok": True, "root": ROOT.as_posix(),
                "tasks": TASKS_DIR.exists(), "dist": EDITOR_DIST.exists(),
            })
        if route == "/api/tree":
            tasks = []
            if TASKS_DIR.exists():
                for p in sorted(TASKS_DIR.glob("*.json")):
                    info = {"path": p.relative_to(ROOT).as_posix(),
                            "name": p.name,
                            "size": p.stat().st_size,
                            "mtime": p.stat().st_mtime}
                    # 顺带读出任务摘要，总览页不用再逐个加载
                    try:
                        doc = json.loads(p.read_text(encoding="utf-8"))
                        if not is_unified(doc):
                            doc = to_nodes(doc)      # 旧格式按迁移后的样子报
                        nodes = doc.get("nodes") or {}
                        info["kind"] = UNIFIED_KIND
                        info["count"] = len(nodes)
                        info["gates"] = sum(
                            1 for n in nodes.values()
                            if (n.get("condition") or {}).get("items"))
                    except Exception:
                        info.setdefault("kind", "unknown")
                    tasks.append(info)
            return self._json({
                "tasks": tasks,
                "assets": _list_images(ASSETS_DIR),
                "shots": _list_images(SHOTS_DIR),
            })
        if route == "/api/task":
            name = (query.get("name") or [""])[0]
            if not name:
                return self._json({"error": "缺少 name"}, 400)
            path = _safe_path(name)
            task = json.loads(path.read_text(encoding="utf-8"))
            migrated = False
            if not is_unified(task):
                task = to_nodes(task)      # 旧格式（flow/pipeline/replay）→ 统一模型
                migrated = True
            return self._json({
                "task": task,
                "problems": [], "warnings": [],
                "migrated": migrated,
                "summary": describe_task(task, path.parent),
            })
        if route == "/api/image":
            rel = (query.get("path") or [""])[0]
            path = _safe_path(rel)
            if not path.is_file():
                return self._json({"error": "图片不存在"}, 404)
            ctype = MIME.get(path.suffix.lower(), "application/octet-stream")
            return self._send(200, path.read_bytes(), ctype)
        if route == "/api/run/status":
            run_id = (query.get("id") or [""])[0]
            since = int((query.get("since") or ["0"])[0])
            return self._json(RUNS.status(run_id, since))
        if route == "/api/record/status":
            return self._json(RECORDS.status())
        return self._json({"error": "未知接口"}, 404)

    def _api_put_task(self, query: dict):
        name = (query.get("name") or [""])[0]
        if not name:
            return self._json({"error": "缺少 name"}, 400)
        path = _safe_path(name)
        task = self._body()
        problems, warnings = validate_task(task, path.parent)
        if problems:
            return self._json({"ok": False, "problems": problems,
                               "warnings": warnings}, 400)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(task, ensure_ascii=False, indent=2),
                        encoding="utf-8")
        return self._json({"ok": True, "problems": [], "warnings": warnings,
                           "path": path.relative_to(ROOT).as_posix()})

    def _api_validate(self, body: dict):
        task = body.get("task") or {}
        name = body.get("name") or "tasks/task.json"
        path = _safe_path(name)
        problems, warnings = validate_task(task, path.parent)
        return self._json({"problems": problems, "warnings": warnings,
                           "summary": describe_task(task, path.parent)})

    def _api_crop(self, body: dict):
        """从截图框选区域裁成模板（可同时生成圆形掩码）。"""
        src = _safe_path(body["image"])
        rect = [int(v) for v in body["rect"]]
        img = imread_u(str(src))
        if img is None:
            return self._json({"error": f"图片不可读: {src}"}, 400)
        h, w = img.shape[:2]
        l, t = max(0, rect[0]), max(0, rect[1])
        r, b = min(w, rect[2]), min(h, rect[3])
        if r <= l or b <= t:
            return self._json({"error": "框选区域无效"}, 400)
        patch = img[t:b, l:r]
        out_rel = body.get("out") or "assets/_crop.png"
        out = _safe_path(out_rel)
        out.parent.mkdir(parents=True, exist_ok=True)
        imwrite_u(out, patch)

        mask_rel = None
        if body.get("mask"):
            mask_rel = body["mask"]
            mask_path = _safe_path(mask_rel)
            mask = np.zeros((b - t, r - l), dtype=np.uint8)
            ccx, ccy = (r - l) / 2.0, (b - t) / 2.0
            yy, xx = np.mgrid[0:(b - t), 0:(r - l)]
            mask[((xx + 0.5 - ccx) ** 2 + (yy + 0.5 - ccy) ** 2
                   <= min(ccx, ccy) ** 2)] = 255
            mask_path.parent.mkdir(parents=True, exist_ok=True)
            imwrite_u(mask_path, mask)
        return self._json({
            "ok": True, "path": out.relative_to(ROOT).as_posix(),
            "mask": mask_rel, "width": r - l, "height": b - t,
            "rect": [l, t, r, b],
        })

    def _api_match(self, body: dict):
        """模板匹配预览：在给定图片里找模板。"""
        image = imread_u(str(_safe_path(body["image"])))
        template = imread_u(str(_safe_path(body["template"])))
        if image is None or template is None:
            return self._json({"error": "图片或模板不可读"}, 400)
        mask = None
        if body.get("mask"):
            m = imread_u(str(_safe_path(body["mask"])), cv2.IMREAD_GRAYSCALE)
            if m is not None and m.shape[:2] == template.shape[:2]:
                mask = m
        hits = _match_template(image, template,
                               float(body.get("threshold", 0.8)), mask,
                               int(body.get("top", 5)))
        return self._json({"ok": True, "hits": hits})

    def _api_run(self, body: dict):
        task = body.get("task") or ""
        path = _safe_path(task)
        rel = path.relative_to(ROOT).as_posix()
        if RUNS.running():
            return self._json({"error": "已有任务在运行"}, 409)
        run_id = RUNS.start(rel)
        return self._json({"ok": True, "id": run_id, "task": rel})

    def _api_screen(self, body: dict):
        """从当前屏幕抓一张存到 shots/（编辑器里现场取材用）。"""
        from .capture import Screen
        screen = Screen(output_idx=body.get("output_idx"))
        frame = screen.grab()
        out = SHOTS_DIR / f"live_{int(time.time())}.png"
        out.parent.mkdir(parents=True, exist_ok=True)
        imwrite_u(out, frame)
        return self._json({"ok": True,
                           "path": out.relative_to(ROOT).as_posix(),
                           "origin": list(screen.origin)})

    # ---- 录制 / 草稿 / 任务管理 ----

    def _api_record_start(self, body: dict):
        name = _sanitize_name(body.get("name") or "")
        append_to = body.get("append_to")  # 指定目标任务 = 录完追加进它
        keep_replay = bool(body.get("keep_replay"))  # 录完保持录制产物形态（配节点用）
        RECORDS.start(f"tasks/{name}.json", append_to=append_to,
                      keep_replay=keep_replay)
        return self._json({"ok": True, "task": f"tasks/{name}.json"})

    def _api_record_stop(self, body: dict):
        path = RECORDS.stop()
        if path is None:
            return self._json({"error": "当前没有录制"}, 400)
        return self._json({"ok": True, "task": path})

    def _api_draft(self, body: dict):
        """replay 任务 → pipeline 草稿。

        绝不覆盖已存在的任务文件——草稿是一次性产物，覆盖掉的是你辛苦
        手改过的流程。要往已有任务里加内容，用 /api/append。
        """
        from .draft import build_draft
        src = _safe_path(body.get("task") or "")
        if not src.exists():
            return self._json({"error": f"任务不存在: {src}"}, 404)
        out = _safe_path(body["output"]) if body.get("output") else \
            src.with_name(src.stem + ".pipeline.json")
        if out.exists() and not body.get("overwrite"):
            return self._json({
                "error": f"已存在同名任务 {out.name}，不覆盖。"
                          f"想往已有任务里追加请用「从录制追加」。",
            }, 409)
        draft = build_draft(src, out)
        return self._json({
            "ok": True,
            "path": out.relative_to(ROOT).as_posix(),
            "nodes": len(draft.get("nodes") or {}),
            "notes": draft.get("notes", ""),
        })

    def _api_task_new(self, body: dict):
        name = _sanitize_name(body.get("name") or "")
        path = TASKS_DIR / f"{name}.json"
        if path.exists():
            return self._json({"error": f"任务已存在: {path.name}"}, 409)
        skeleton = {
            "name": name, "kind": UNIFIED_KIND,
            "settings": {"poll_interval_ms": 250, "timeout_ms": 10000,
                         "fallback_key": "esc", "jitter_px": 3},
            "entry": [], "nodes": {},
        }
        TASKS_DIR.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(skeleton, ensure_ascii=False, indent=2),
                        encoding="utf-8")
        return self._json({"ok": True, "path": f"tasks/{path.name}"})

    def _api_task_delete(self, body: dict):
        name = body.get("name") or ""
        path = _safe_path(name)
        if path.resolve().parent != TASKS_DIR.resolve():
            return self._json({"error": "只能删除 tasks/ 下的任务"}, 403)
        if not path.exists():
            return self._json({"error": "任务不存在"}, 404)
        path.unlink()
        return self._json({"ok": True})

    # ---- 追加 / 转换：录制只是取材方式，可以反复来 ----

    def _api_append(self, body: dict):
        """把另一个任务的节点追加进目标任务末尾。"""
        from .merge import append_nodes
        target = _safe_path(body.get("task") or "")
        source = _safe_path(body.get("source") or "")
        if not target.is_file():
            return self._json({"error": f"目标任务不存在: {body.get('task')}"}, 404)
        if not source.is_file():
            return self._json({"error": f"源任务不存在: {body.get('source')}"}, 404)
        doc = json.loads(target.read_text(encoding="utf-8"))
        src = json.loads(source.read_text(encoding="utf-8"))
        info = append_nodes(doc, src)
        problems, warnings = validate_task(doc, target.parent)
        if problems:
            return self._json({"ok": False, "problems": problems,
                               "warnings": warnings}, 400)
        target.write_text(json.dumps(doc, ensure_ascii=False, indent=2),
                          encoding="utf-8")
        return self._json({"ok": True, **info, "warnings": warnings})

    # ---- 取材：导入图片 / 用录制重新配置某个节点 ----

    def _api_asset(self, body: dict):
        """导入一张图片当模板素材（base64）。"""
        import base64
        name = os.path.basename(body.get("name") or "import.png")
        if not name.lower().endswith((".png", ".jpg", ".jpeg", ".webp")):
            return self._json({"error": "只支持 png / jpg / webp"}, 400)
        try:
            raw = base64.b64decode(body.get("data") or "")
        except Exception:
            return self._json({"error": "图片数据不是合法 base64"}, 400)
        if not raw:
            return self._json({"error": "图片数据为空"}, 400)
        stem = os.path.basename(body.get("task") or "shared").replace(".json", "")
        out = ASSETS_DIR / "templates" / stem / name
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_bytes(raw)
        img = imread_u(str(out))
        if img is None:
            out.unlink(missing_ok=True)
            return self._json({"error": "这张图读不出来（可能不是图片）"}, 400)
        return self._json({
            "ok": True,
            "path": out.relative_to(ROOT).as_posix(),
            "width": int(img.shape[1]), "height": int(img.shape[0]),
        })

    def _api_apply_recording(self, body: dict):
        """用一段录制重新配置某个节点。

        - 动作 = 录到的**完整一段**（按键/点击/等待/滚动的序列）
        - 条件 = 第一次点击处的模板（可关掉：set_condition=false）
        """
        from .merge import recording_to_action
        target_rel = body.get("task") or ""
        source_rel = body.get("source") or ""
        target_path = _safe_path(target_rel)
        source_path = _safe_path(source_rel)
        if not target_path.is_file():
            return self._json({"error": f"任务不存在: {target_rel}"}, 404)
        if not source_path.is_file():
            return self._json({"error": f"录制产物不存在: {source_rel}"}, 404)

        doc = json.loads(target_path.read_text(encoding="utf-8"))
        if not is_unified(doc):
            doc = to_nodes(doc)
        nodes = doc.get("nodes") or {}
        nid = body.get("node")
        if nid not in nodes:
            return self._json({"error": f"节点不存在: {nid}"}, 404)
        node = nodes[nid]

        action = recording_to_action(source_path)
        node["action"] = action

        if body.get("set_condition", True):
            from .draft import build_draft
            draft = build_draft(source_path, None)
            if draft.get("nodes"):
                rec = next(iter(draft["nodes"].values())).get("recognition") or {}
                if rec.get("template"):
                    item = {"type": "template", "template": rec["template"],
                            "threshold": float(rec.get("threshold", 0.9))}
                    if rec.get("mask"):
                        item["mask"] = rec["mask"]
                    cond = node.get("condition") or {
                        "mode": "all", "timeout_ms": 8000, "on_timeout": "next",
                        "items": [],
                    }
                    cond["items"] = [i for i in (cond.get("items") or [])
                                     if i.get("type") not in ("template", "always")] + [item]
                    node["condition"] = cond

        problems, warnings = validate_task(doc, target_path.parent)
        if problems:
            return self._json({"ok": False, "problems": problems,
                               "warnings": warnings}, 400)
        target_path.write_text(json.dumps(doc, ensure_ascii=False, indent=2),
                               encoding="utf-8")
        return self._json({
            "ok": True,
            "action": action,
            "steps": len(action.get("steps") or []),
            "warnings": warnings,
        })

    # ---- 静态资源 ----

    def _static(self, route: str):
        if route in ("/", ""):
            route = "/index.html"
        if not EDITOR_DIST.exists():
            html = (
                "<html><head><meta charset='utf-8'><title>macro-fairy 编辑器</title>"
                "<style>body{font-family:system-ui;background:#14161a;color:#d8dee9;"
                "padding:40px;line-height:1.7}code{background:#23272e;padding:2px 6px;"
                "border-radius:4px}</style></head><body>"
                "<h1>macro-fairy 编辑器</h1>"
                "<p>前端还没构建。两种方式：</p>"
                "<p><b>开发</b>（热更新）：<br><code>cd editor &amp;&amp; npm install "
                "&amp;&amp; npm run dev</code> → 打开 "
                "<a href='http://127.0.0.1:5173'>http://127.0.0.1:5173</a></p>"
                "<p><b>构建</b>（单进程）：<br><code>cd editor &amp;&amp; npm install "
                "&amp;&amp; npm run build</code> → 回到本页面</p>"
                "<p>后端 API 已在 <code>/api/*</code> 上可用。</p></body></html>"
            ).encode("utf-8")
            return self._send(200, html, "text/html; charset=utf-8")
        path = (EDITOR_DIST / route.lstrip("/")).resolve()
        if not str(path).startswith(str(EDITOR_DIST.resolve())):
            return self._json({"error": "路径越界"}, 403)
        if path.is_dir():
            path = path / "index.html"
        if not path.is_file():
            return self._json({"error": "not found"}, 404)
        ctype = MIME.get(path.suffix.lower(), "application/octet-stream")
        if path.suffix == ".html":
            ctype = "text/html; charset=utf-8"
        if path.suffix == ".js":
            ctype = "text/javascript; charset=utf-8"
        if path.suffix == ".css":
            ctype = "text/css; charset=utf-8"
        return self._send(200, path.read_bytes(), ctype)


def serve(host: str = "127.0.0.1", port: int = 8777,
          open_browser: bool = False, block: bool = True) -> str:
    """启动编辑器服务；返回访问地址。block=True 时阻塞到 Ctrl+C。"""
    httpd = ThreadingHTTPServer((host, port), Handler)
    url = f"http://{host}:{port}"
    print(f"macro-fairy 编辑器 → {url}   （项目根 {ROOT}）")
    if not EDITOR_DIST.exists():
        print("提示：前端未构建。开发用 cd editor && npm run dev，"
              "或 npm run build 后刷新本页面。")
    if open_browser:
        threading.Timer(0.5, lambda: webbrowser.open(url)).start()
    thread = threading.Thread(target=httpd.serve_forever, daemon=True)
    thread.start()
    if block:
        try:
            while True:
                time.sleep(0.5)
        except KeyboardInterrupt:
            print("\n编辑器已退出")
            httpd.shutdown()
    return url
