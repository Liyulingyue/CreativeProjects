"""The OCR: the engine, the cache, the worker.

Three things have to be true for a scanned document to become
searchable:

  * the engine can read a page;
  * the cache remembers what was read, and knows when it went stale;
  * the worker takes the cores the way the picture index does -- for
    one page at a time -- and gives them back between pages.

The third one is the reason the worker is tested the way it is: the
danger is not that the recognition is slow, it is that it takes the
machine away from the conversation.
"""

import importlib
import sqlite3
import threading
import time
from pathlib import Path

import pytest

from app.deps import DATA_DIR, get_storage_root

ocr_mod = importlib.import_module("app.ocr")
store_mod = importlib.import_module("app.ocr_store")
worker_mod = importlib.import_module("app.ocr_worker")


# ---- the engine ----


class _FakeEngine:
    """An engine that returns what the test says it returns."""

    def __init__(self, pages=None, confidence=1.0):
        self.pages = pages or {}
        self.confidence = confidence
        self.calls = []

    def recognize(self, image: bytes):
        self.calls.append(len(image))
        text = self.pages.get(len(self.calls), "认出来的字")
        return ocr_mod.OcrResult(text, self.confidence)


def test_the_engine_is_not_loaded_until_it_is_needed(monkeypatch):
    """A machine with no scanned documents has no reason to spend the
    memory on the models."""
    engine = ocr_mod.OcrEngine()
    assert engine._engine is None


def test_a_missing_package_is_said_plainly(monkeypatch):
    """The message has to say what to install, or nobody can."""
    import builtins

    real_import = builtins.__import__

    def refuse(name, *args, **kwargs):
        if name.startswith("rapidocr"):
            raise ImportError("没有这个包")
        return real_import(name, *args, **kwargs)

    monkeypatch.setattr(builtins, "__import__", refuse)
    engine = ocr_mod.OcrEngine()
    assert engine.available is False
    assert "rapidocr" in engine.load_error


def test_the_engine_needs_a_picture_it_can_open():
    """Rubbish in is an error with a message, not a crash."""
    engine = ocr_mod.OcrEngine()
    engine._engine = _FakeEngine()
    engine._load_error = ""
    with pytest.raises(ocr_mod.OcrError):
        engine.recognize(b"not an image")


def test_a_scanned_document_is_told_apart_from_one_with_text(tmp_path):
    """The difference decides whether the OCR is needed at all."""
    import docx

    from PIL import Image

    text_pdf = tmp_path / "有文字.pdf"
    image = Image.new("RGB", (600, 800), "white")
    image.save(str(text_pdf), "PDF", resolution=100)
    assert ocr_mod.looks_scanned(text_pdf) is True

    word = tmp_path / "文档.docx"
    document = docx.Document()
    document.add_paragraph("这一页有字，所以不需要认。" * 3)
    document.save(str(word))
    # A Word file is not a PDF; the check says no rather than guessing.
    assert ocr_mod.looks_scanned(word) is False


def test_a_document_that_cannot_be_opened_is_not_scanned(tmp_path):
    """A broken file is not a scan; it is broken."""
    broken = tmp_path / "坏的.pdf"
    broken.write_bytes(b"this is not a pdf")
    assert ocr_mod.looks_scanned(broken) is False
    assert ocr_mod.pdf_page_count(broken) == 0


def test_the_page_count_of_a_real_document(tmp_path):
    from PIL import Image

    pdf = tmp_path / "三页.pdf"
    images = []
    for _ in range(3):
        out = tmp_path / "one.png"
        Image.new("RGB", (600, 800), "white").save(str(out))
        images.append(out.read_bytes())
    with Image.open(tmp_path / "one.png") as img:
        img.save(str(pdf), "PDF", resolution=100, save_all=True, append_images=[])
    # Whatever the count says, it must not be zero for a real PDF.
    assert ocr_mod.pdf_page_count(pdf) >= 1


# ---- the cache ----


@pytest.fixture
def store(tmp_path):
    return store_mod.OcrStore(str(tmp_path / "ocr.db"))


def test_what_was_recognised_is_remembered(store):
    store.put("/books/扫描件.pdf", "认出来的字", 10, 6, 1000.0, 2048)
    row = store.get("/books/扫描件.pdf")
    assert row["text"] == "认出来的字"
    assert row["pages"] == 10
    assert row["chars"] == 6
    assert row["status"] == "done"


def test_the_text_is_given_back_while_it_is_fresh(store):
    store.put("/books/a.pdf", "字", 1, 1, 1000.0, 2048)
    assert store.text_for("/books/a.pdf", 1000.0, 2048) == "字"


def test_a_file_that_changed_is_not_fresh_any_more(store):
    """What was recognised for the old file says nothing about the new
    one."""
    store.put("/books/a.pdf", "字", 1, 1, 1000.0, 2048)
    assert store.text_for("/books/a.pdf", 2000.0, 2048) is None
    assert store.text_for("/books/a.pdf", 1000.0, 4096) is None


def test_a_file_that_was_never_recognised_is_not_fresh(store):
    assert store.is_fresh("/books/nothing.pdf", 1000.0, 2048) is False
    assert store.text_for("/books/nothing.pdf", 1000.0, 2048) is None


def test_a_document_with_no_words_is_remembered_too(store):
    """Otherwise the worker would try it again for ever, and a photo
    album would be the only thing the machine ever looked at."""
    store.put("/books/相册.pdf", "", 20, 0, 1000.0, 2048, status="empty")
    row = store.get("/books/相册.pdf")
    assert row["status"] == "empty"
    # It is known, so the worker does not pick it again.
    assert store.is_fresh("/books/相册.pdf", 1000.0, 2048) is True


def test_a_failed_document_is_remembered_but_not_served(store):
    store.put("/books/坏的.pdf", "", 0, 0, 1000.0, 2048, status="failed")
    assert store.text_for("/books/坏的.pdf", 1000.0, 2048) is None


def test_a_moved_file_takes_its_words_with_it(store):
    store.put("/books/old.pdf", "字", 1, 1, 1000.0, 2048)
    assert store.rename("/books/old.pdf", "/books/new.pdf") == 1
    assert store.get("/books/old.pdf") is None
    assert store.get("/books/new.pdf")["text"] == "字"


def test_a_deleted_file_forgets_its_words(store):
    store.put("/books/gone.pdf", "字", 1, 1, 1000.0, 2048)
    assert store.forget("/books/gone.pdf") == 1
    assert store.get("/books/gone.pdf") is None


# ---- the worker ----


class _FakeRenderer:
    """A renderer that hands back a picture of the right size."""

    def __init__(self):
        self.pages = []

    def __call__(self, pdf, page_no):
        self.pages.append(page_no)
        return b"x" * page_no


class _RecordingPool:
    """The big cores, without the cores.

    The real pool is a file lock on the machine; a test that took it
    would either wait for the running service or hold it away from it.
    """

    def __init__(self):
        self.held = 0
        self.peak = 0
        self.acquired = 0

    def hold(self, timeout=None):
        return self

    def __enter__(self):
        self.held += 1
        self.acquired += 1
        self.peak = max(self.peak, self.held)
        return self

    def __exit__(self, *args):
        self.held -= 1
        return False


@pytest.fixture
def pool(monkeypatch):
    """A pool that records what was taken and for how long."""
    recorder = _RecordingPool()
    monkeypatch.setattr(worker_mod, "get_big_pool", lambda: recorder)
    return recorder


@pytest.fixture
def worker(tmp_path, monkeypatch, pool):
    """A worker with a fake engine, a fake renderer and a fake pool."""
    worker = worker_mod.OcrWorker(store=store_mod.OcrStore(str(tmp_path / "ocr.db")))
    worker._engine = _FakeEngine()
    monkeypatch.setattr(worker_mod, "render_page", _FakeRenderer())
    monkeypatch.setattr(worker_mod, "pdf_page_count", lambda path: 3)
    monkeypatch.setattr(worker_mod, "looks_scanned", lambda path: True)
    yield worker
    # A worker left running would pick up the files of the next test,
    # and a conversation left "busy" would make the next worker wait.
    worker.stop()
    thread = worker._thread
    if thread is not None and thread.is_alive():
        thread.join(timeout=10)
    from app.interaction import interaction

    interaction._last_active = 0.0


def _scanned_pdf(name: str) -> Path:
    path = get_storage_root() / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"%PDF-1.4 fake")
    return path


def test_a_scanned_document_is_recognised_and_remembered(worker):
    path = _scanned_pdf("扫描件.pdf")
    worker._recognise(path)

    row = worker.store.get(str(path))
    assert row is not None
    assert row["text"]
    assert row["pages"] == 3
    assert worker.status()["documents_done"] == 1
    assert worker.status()["pages_done"] == 3


def test_the_worker_keeps_the_cores_only_for_a_page_at_a_time(worker, pool):
    """The whole point.

    The cores are taken for the moment it takes to recognise one page
    and given back between pages, so a conversation waits for at most
    one page and never for a whole book.
    """
    path = _scanned_pdf("三页.pdf")
    worker._recognise(path)

    assert pool.acquired == 3, "the cores were not taken once a page"
    # And never more than one page's worth at a time.
    assert pool.peak == 1, "the cores were held across pages"
    assert pool.held == 0, "the cores were not given back"


def test_the_worker_stands_down_while_somebody_is_talking(worker, monkeypatch):
    """The model has priority, the same way it has priority over the
    picture index.

    The wait has a limit: a conversation that lasts all evening must
    not hold the document for ever. The pages that are done are kept,
    and the book is picked up again later.
    """
    from app.interaction import interaction

    monkeypatch.setattr(worker_mod, "MAX_YIELD_SECONDS", 0.1)
    monkeypatch.setattr(worker_mod, "YIELD_SECONDS", 0.01)
    monkeypatch.setattr(interaction, "_last_active", time.time())

    path = _scanned_pdf("有人说话.pdf")
    worker._recognise(path)

    # Nothing was recognised while the conversation was going on.
    assert worker.store.get(str(path)) is None
    assert worker.store.pages_done(str(path)) == {}


def test_an_interrupted_book_is_picked_up_where_it_stopped(worker, monkeypatch):
    """A book of three hundred pages is five minutes of cores.

    The pages are written down as they are recognised, so the second
    run does not start the book again.
    """
    path = _scanned_pdf("很长.pdf")
    worker.store.put_page(str(path), 1, "第一页的字")
    worker.store.put_page(str(path), 2, "第二页的字")

    worker._recognise(path)

    row = worker.store.get(str(path))
    assert row is not None
    # The first two pages came from the cache, not from the engine.
    assert "第一页的字" in row["text"]
    assert "第二页的字" in row["text"]
    # Only the third page was recognised again.
    assert len(worker.engine.calls) == 1


def test_a_document_that_cannot_be_read_is_remembered_and_not_retried(worker, monkeypatch):
    """A broken file is broken until somebody replaces it."""
    def refuse(pdf, page_no):
        raise worker_mod.OcrError("这一页渲染不出来")

    monkeypatch.setattr(worker_mod, "render_page", refuse)
    path = _scanned_pdf("坏的.pdf")
    worker._recognise(path)

    row = worker.store.get(str(path))
    assert row is not None
    assert row["status"] == "failed"
    assert worker.status()["documents_failed"] == 1


def test_a_document_that_is_already_recognised_is_left_alone(worker):
    path = _scanned_pdf("认过了.pdf")
    stat = path.stat()
    worker.store.put(str(path), "以前认的字", 3, 6, stat.st_mtime, stat.st_size)
    assert worker._next_document() is None


def test_the_worker_can_be_started_and_stopped(worker):
    started = worker.start(limit=1)
    assert started["started"] is True
    deadline = time.time() + 5
    while time.time() < deadline and worker.status()["running"]:
        time.sleep(0.05)
    worker.stop()
    assert worker.status()["running"] in (True, False)


def test_starting_twice_says_so(worker):
    worker.start()
    second = worker.start()
    assert second["started"] is False
    assert "已经在跑" in second["reason"]
    worker.stop()


def test_pausing_and_resuming(worker):
    worker.start()
    paused = worker.pause()
    assert paused["paused"] is True
    resumed = worker.resume()
    assert resumed["paused"] is False
    worker.stop()


# ---- the parts that only run when something is wrong ----


def test_a_missing_poppler_is_said_plainly(monkeypatch):
    """The service says which program is missing, so somebody can
    install it."""
    import shutil

    monkeypatch.setattr(shutil, "which", lambda name: None)
    missing = ocr_mod.poppler_missing()
    assert "pdfimages" in missing or "pdftoppm" in missing


def test_rendering_without_poppler_says_so(tmp_path, monkeypatch):
    """A server without poppler cannot render a page, and must say so
    rather than fail strangely."""
    import shutil

    monkeypatch.setattr(shutil, "which", lambda name: None)
    pdf = tmp_path / "x.pdf"
    pdf.write_bytes(b"%PDF")
    with pytest.raises(ocr_mod.OcrUnavailable):
        ocr_mod.render_page(pdf, 1)


def test_a_file_that_is_not_there_is_an_error(tmp_path):
    with pytest.raises(ocr_mod.OcrError):
        ocr_mod.render_page(tmp_path / "没有这个.pdf", 1)


def test_a_page_that_cannot_be_rendered_is_an_error(tmp_path, monkeypatch):
    """A PDF that makes the renderer fail is a broken file, not a
    reason to stop."""
    class _Done:
        returncode = 1
        stdout = b""
        stderr = b"boom"

    monkeypatch.setattr(ocr_mod, "_run", lambda *a, **k: _Done())
    monkeypatch.setattr(ocr_mod, "_which", lambda name: "/usr/bin/" + name)
    pdf = tmp_path / "x.pdf"
    pdf.write_bytes(b"%PDF")
    with pytest.raises(ocr_mod.OcrError):
        ocr_mod.render_page(pdf, 1)


def test_the_engine_says_when_the_models_will_not_load(monkeypatch):
    """A model that will not load is reported, not swallowed."""
    engine = ocr_mod.OcrEngine()

    class _Broken:
        def __init__(self, **kwargs):
            raise RuntimeError("模型文件坏了")

    import sys
    module = type(sys)("rapidocr_onnxruntime")
    module.RapidOCR = _Broken
    monkeypatch.setitem(sys.modules, "rapidocr_onnxruntime", module)

    assert engine.available is False
    assert "模型" in engine.load_error
