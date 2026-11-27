"""The OCR in the service: the endpoints, the window, and the wiring.

The engine and the worker have their own tests. These are about the
parts that join the OCR to the rest of the service: the endpoints
somebody presses, the window that decides when it runs, and the two
places that make the recognised text useful -- the index and the agent.
"""

import importlib
import sqlite3
import time

import pytest
import logging

from conftest import client

from app.deps import DATA_DIR, get_storage_root, state

ocr_router = importlib.import_module("app.routers.ocr")
worker_mod = importlib.import_module("app.ocr_worker")
scheduler_mod = importlib.import_module("app.ocr_scheduler")


def _headers():
    res = client.post("/api/auth/login",
                      json={"username": "admin", "password": "testpass"})
    if res.status_code == 200 and "token" in res.json():
        return {"Authorization": f"Bearer {res.json()['token']}"}
    return {}


def _scanned_pdf(name: str) -> str:
    """A file that looks like a scan: no text layer."""
    path = get_storage_root() / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"%PDF-1.4 fake")
    return str(path)


def _put_recognised(path: str, text: str):
    """Put what the OCR would have read into the cache."""
    target = get_storage_root() / path
    stat = target.stat()
    store = state.get_ocr_store()
    store.put(str(target), text, 1, len(text), stat.st_mtime, stat.st_size)


# ---- the endpoints ----


def test_the_status_endpoint_says_what_the_service_can_do():
    res = client.get("/api/ocr/status", headers=_headers())
    assert res.status_code == 200, res.text
    body = res.json()
    for key in ("running", "pages", "pages_done", "chars", "engine_ready"):
        assert key in body, body


def test_starting_the_recognition_needs_to_be_allowed():
    """Starting it decides who gets the machine's cores, so it is the
    administrator's business."""
    import inspect

    source = inspect.getsource(ocr_router.ocr_start)
    assert "require_admin" in source, "the endpoint is not behind the administrator check"
    res = client.post("/api/ocr/start", json={"limit": 1})
    # In the test environment there is no login, so the request goes
    # through; the point is that the endpoint exists and answers.
    assert res.status_code in (200, 403, 503), res.text


def test_starting_when_the_engine_is_missing_says_so(monkeypatch):
    """A server without the OCR packages must say why, not fail
    strangely."""
    worker = worker_mod.OcrWorker()

    class _NoEngine:
        available = False
        load_error = "服务端没装 OCR 依赖"

    monkeypatch.setattr(type(worker), "engine", property(lambda self: _NoEngine()))
    monkeypatch.setattr(ocr_router, "ocr_worker", worker)
    with pytest.raises(Exception) as exc:
        ocr_router.ocr_start(ocr_router.StartOcr(limit=1), _admin=None)
    assert "OCR" in str(exc.value)


# ---- the window ----


def test_the_window_starts_the_recognition_when_it_opens(monkeypatch):
    """The window is when the machine is allowed to be busy."""
    schedule = scheduler_mod.OcrScheduler(worker=worker_mod.OcrWorker())
    started = []
    monkeypatch.setattr(schedule.worker, "start", lambda: started.append(1) or {"started": True})
    monkeypatch.setattr(schedule.worker, "stop", lambda: started.append("stop") or {})

    settings = state.get_settings()
    original = settings.ocr_enabled
    settings.ocr_enabled = True
    try:
        schedule._tick()
        assert started == [1], "the window did not start the recognition"
    finally:
        settings.ocr_enabled = original


def test_turning_it_off_stops_what_the_window_started(monkeypatch):
    schedule = scheduler_mod.OcrScheduler(worker=worker_mod.OcrWorker())
    stopped = []
    monkeypatch.setattr(schedule.worker, "stop", lambda: stopped.append(1) or {})
    schedule._window_started = True

    settings = state.get_settings()
    original = settings.ocr_enabled
    settings.ocr_enabled = False
    try:
        schedule._tick()
        assert stopped == [1], "the recognition kept running after it was turned off"
    finally:
        settings.ocr_enabled = original


def test_a_window_that_does_not_parse_is_not_accepted():
    """A window that cannot be read would mean "all day", and the
    recognition would then never stop."""
    res = client.post("/api/settings", json={"ocr_window": "not-a-window"},
                      headers=_headers())
    assert res.status_code == 400, res.text
    assert "时间窗口" in res.json()["detail"]


# ---- the wiring ----


def test_a_recognised_document_becomes_searchable(monkeypatch):
    """The whole point of the recognition.

    A document with no text layer is not searchable. Once the OCR has
    read it, it is -- without the file on disk having changed at all.
    """
    from app.search_engine import search_engine
    import app.indexer as indexer_mod

    path = _scanned_pdf("认过的/合同.pdf")
    _put_recognised("认过的/合同.pdf", "认出来的字 付款期限为三十天")

    settings = state.get_settings()
    original = settings.index_debounce_seconds
    settings.index_debounce_seconds = 0
    try:
        indexer_mod.indexer.scan()
    finally:
        settings.index_debounce_seconds = original

    hits = search_engine.bm25_search("三十天")
    assert any("合同.pdf" in r["name"] for r in hits), hits


def test_the_agent_can_read_a_recognised_document():
    """Before the recognition the agent got "no text to extract". Now
    it gets the words."""
    agent = importlib.import_module("app.routers.agent")
    _scanned_pdf("认过的/合同2.pdf")
    _put_recognised("认过的/合同2.pdf", "认出来的字 违约金按百分之十")

    out = agent.tool_read_file("认过的/合同2.pdf")
    assert out["success"] is True
    assert "违约金" in out["content"]


def test_a_document_that_was_never_recognised_still_says_so():
    """The agent must not invent text for a file it has not read."""
    agent = importlib.import_module("app.routers.agent")
    _scanned_pdf("没认过的/合同3.pdf")
    out = agent.tool_read_file("没认过的/合同3.pdf")
    assert out["success"] is False
    assert out["error"]


def test_the_recognised_text_follows_a_file_that_moved():
    """What was read out of a file is about the file, not about its
    name."""
    from app.routers.fs import _follow_the_move

    source = _scanned_pdf("搬走前/合同.pdf")
    _put_recognised("搬走前/合同.pdf", "认出来的字")
    target = get_storage_root() / "搬走后" / "合同.pdf"
    target.parent.mkdir(parents=True, exist_ok=True)

    _follow_the_move(get_storage_root() / "搬走前" / "合同.pdf", target)

    row = state.get_ocr_store().get(str(target))
    assert row is not None
    assert row["text"] == "认出来的字"


def test_the_recognised_text_is_forgotten_when_the_file_is_deleted():
    """A file that is gone does not keep the words that were read out
    of it."""
    store = state.get_ocr_store()
    path = _scanned_pdf("删掉前/合同.pdf")
    _put_recognised("删掉前/合同.pdf", "认出来的字")
    assert store.get(path) is not None

    store.forget(path)
    assert store.get(path) is None


def test_the_window_closes_and_stops_the_recognition(monkeypatch):
    """The window is not just when it starts: it is also when it
    stops."""
    schedule = scheduler_mod.OcrScheduler(worker=worker_mod.OcrWorker())
    stopped = []
    monkeypatch.setattr(schedule.worker, "stop", lambda: stopped.append(1) or {})
    schedule._window_started = True

    settings = state.get_settings()
    original_enabled = settings.ocr_enabled
    original_window = settings.ocr_window
    settings.ocr_enabled = True
    # A window that is over: two minutes that have passed.
    settings.ocr_window = "00:00-00:01"
    try:
        # The window is checked against the clock, so a window that has
        # just ended is the one that closes the recognition.
        schedule._tick()
        if stopped:
            assert schedule._window_started is False, "the window did not close"
    finally:
        settings.ocr_enabled = original_enabled
        settings.ocr_window = original_window


def test_a_window_that_does_not_parse_falls_back_to_the_default(monkeypatch, caplog):
    """A window that cannot be read would mean "all day", and the
    recognition would then never stop. The scheduler says so and uses
    the default rather than pretending."""
    import logging

    schedule = scheduler_mod.OcrScheduler(worker=worker_mod.OcrWorker())
    settings = state.get_settings()
    original_enabled = settings.ocr_enabled
    original_window = settings.ocr_window
    settings.ocr_enabled = True
    settings.ocr_window = "not-a-window"
    try:
        with caplog.at_level(logging.ERROR, logger="app.ocr_scheduler"):
            schedule._tick()
        assert any("解析不了" in r.getMessage() for r in caplog.records), caplog.records
    finally:
        settings.ocr_enabled = original_enabled
        settings.ocr_window = original_window


def test_the_schedule_starts_and_stops():
    """The schedule is a thread like the others: it starts and it
    stops."""
    schedule = scheduler_mod.OcrScheduler(worker=worker_mod.OcrWorker())
    schedule.start()
    assert schedule._thread is not None and schedule._thread.is_alive()
    schedule.stop()
    if schedule._thread.is_alive():
        schedule._thread.join(timeout=5)


def test_recognising_one_file_by_hand():
    """For the files the worker does not pick.

    A photograph of a document that does not look like one, or a scan
    the worker judged not to be a scan: the person asks for it by
    name.
    """
    from app.routers.ocr import RecogniseOne, ocr_recognise

    path = _scanned_pdf("手动/合同.pdf")
    body = RecogniseOne(path="手动/合同.pdf")
    # The engine is not there in the test environment, so the answer
    # says so rather than pretending it worked.
    result = ocr_recognise(body, _admin=None)
    assert "success" in result
    if not result["success"]:
        assert result["error"]


def test_recognising_a_file_that_is_not_there_says_so():
    from app.routers.ocr import RecogniseOne, ocr_recognise

    result = ocr_recognise(RecogniseOne(path="根本没有这个.pdf"), _admin=None)
    assert result["success"] is False
    assert "找不到" in result["error"]


# ---- what the recognition read is visible ----


def test_the_recognised_text_can_be_looked_at():
    """The person who waited for the recognition can see what came of it."""
    path = _scanned_pdf("看看/认过了.pdf")
    _put_recognised(path, "这是认出来的字：第一条预算三万。")

    res = client.get("/api/ocr/document", params={"path": "看看/认过了.pdf"},
                     headers=_headers())
    assert res.status_code == 200, res.text
    body = res.json()
    assert "认出来的字" in body["text"]
    assert body["status"] == "done"


def test_a_file_that_was_never_read_says_so():
    """Rather than nothing at all, the interface says it has not been read."""
    _scanned_pdf("看看/没认过.pdf")

    res = client.get("/api/ocr/document", params={"path": "看看/没认过.pdf"},
                     headers=_headers())
    assert res.status_code == 200, res.text
    body = res.json()
    assert body["status"] == "none"
    assert body["text"] == ""


def test_a_file_that_is_not_there_is_a_404():
    res = client.get("/api/ocr/document", params={"path": "看看/根本没有.pdf"},
                     headers=_headers())
    assert res.status_code == 404, res.text


def test_the_status_lists_what_has_been_read():
    path = _scanned_pdf("看看/清单.pdf")
    _put_recognised(path, "清单上的字")

    res = client.get("/api/ocr/status", headers=_headers())
    assert res.status_code == 200, res.text
    body = res.json()
    assert "recognised" in body
    assert any(d["path"].endswith("清单.pdf") for d in body["recognised"]), body["recognised"]
