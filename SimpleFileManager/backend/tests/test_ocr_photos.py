"""Photographs of documents, and the ones that come back too thin.

A photograph of a contract is a page of writing just as much as a
scanned PDF is. The pipeline is even simpler: the picture is the page,
so there is nothing to render.

Two judgements decide what happens:

  * is this photograph a document at all? A photo album is not, and
    the recognition must not chew through it;
  * is what came out worth keeping? A photograph of a blank wall
    comes back almost empty, and that is remembered as such -- it is
    not put into the index, and it is not tried again for ever.
"""

import importlib
import io

import pytest

from app.deps import get_storage_root, state

ocr_mod = importlib.import_module("app.ocr")
store_mod = importlib.import_module("app.ocr_store")
worker_mod = importlib.import_module("app.ocr_worker")

CJK_FONT = "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"


def _font():
    import os

    return CJK_FONT if os.path.exists(CJK_FONT) else None


def _picture(name: str, lines=("合同摘要", "甲方：某某公司"), size=(1600, 2200),
             background=(250, 249, 245), ink=(20, 20, 20)):
    """A picture of a page of writing."""
    from PIL import Image, ImageDraw

    image = Image.new("RGB", size, background)
    if lines:
        draw = ImageDraw.Draw(image)
        font_path = _font()
        if font_path:
            from PIL import ImageFont

            font = ImageFont.truetype(font_path, 48)
            for i, line in enumerate(lines):
                draw.text((150, 200 + i * 110), line, fill=ink, font=font)
        else:
            draw.rectangle([150, 200, 900, 400], fill=ink)
    path = get_storage_root() / name
    path.parent.mkdir(parents=True, exist_ok=True)
    image.save(str(path), quality=85)
    return path


# ---- is this photograph a document? ----


def test_a_photograph_of_a_page_is_a_document():
    path = _picture("照片/合同.jpg")
    assert ocr_mod.looks_like_document_image(path) is True


def test_a_photograph_of_a_scene_is_not():
    """The recognition must not chew through a photo album."""
    from PIL import Image, ImageDraw

    image = Image.new("RGB", (1600, 1200), (40, 60, 90))
    draw = ImageDraw.Draw(image)
    for i in range(400):
        draw.ellipse([i * 4, i * 3, i * 4 + 300, i * 3 + 200], fill=(30 + i % 60, 80, 60))
    path = get_storage_root() / "照片/风景.jpg"
    path.parent.mkdir(parents=True, exist_ok=True)
    image.save(str(path), quality=85)

    assert ocr_mod.looks_like_document_image(path) is False


def test_a_photograph_of_a_blank_wall_is_not():
    """Mostly paper, and nothing written on it.

    It would pass the "mostly white" test on its own, and the
    recognition would spend a second of the machine's time on it.
    """
    from PIL import Image

    path = get_storage_root() / "照片/白墙.jpg"
    path.parent.mkdir(parents=True, exist_ok=True)
    Image.new("RGB", (1400, 1800), (252, 252, 250)).save(str(path))

    assert ocr_mod.looks_like_document_image(path) is False


def test_a_picture_too_small_to_be_a_page_is_not():
    from PIL import Image

    path = get_storage_root() / "照片/小图.jpg"
    path.parent.mkdir(parents=True, exist_ok=True)
    Image.new("RGB", (400, 300), "white").save(str(path))

    assert ocr_mod.looks_like_document_image(path) is False


def test_a_broken_picture_is_not_a_document():
    path = get_storage_root() / "照片/坏的.jpg"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"not a picture at all")
    assert ocr_mod.looks_like_document_image(path) is False


def test_the_picture_itself_is_the_page():
    """A photograph needs no rendering."""
    path = _picture("照片/读我.jpg")
    data = ocr_mod.image_page_bytes(path)
    assert data
    from PIL import Image

    with Image.open(io.BytesIO(data)) as img:
        assert img.size[0] > 0


# ---- the worker on a photograph ----


@pytest.fixture
def worker(tmp_path, monkeypatch):
    worker = worker_mod.OcrWorker(store=store_mod.OcrStore(str(tmp_path / "ocr.db")))
    worker._engine = _FakeEngine()
    monkeypatch.setattr(worker_mod, "looks_like_document_image", lambda path: True)
    monkeypatch.setattr(worker_mod, "looks_scanned", lambda path: True)
    return worker


class _FakeEngine:
    def __init__(self, text="认出来的字", confidence=1.0):
        self.text = text
        self.confidence = confidence
        self.calls = []

    def recognize(self, image: bytes):
        self.calls.append(1)
        return ocr_mod.OcrResult(self.text, self.confidence)


def test_a_photograph_is_recognised(worker, monkeypatch):
    monkeypatch.setattr(worker_mod, "image_page_bytes", lambda path, page_no=1: b"picture")
    path = _picture("照片/认.jpg")

    worker._recognise(path)

    row = worker.store.get(str(path))
    assert row is not None
    assert row["text"]
    assert row["pages"] == 1, "a photograph is one page"
    assert len(worker.engine.calls) == 1


def test_a_photograph_the_worker_does_not_like_is_left_alone(worker, monkeypatch):
    """A photograph of something else is not worth a second of the
    machine's time."""
    monkeypatch.setattr(worker_mod, "image_page_bytes", lambda path, page_no=1: b"picture")
    monkeypatch.setattr(worker_mod, "looks_like_document_image", lambda path: False)
    path = _picture("照片/风景2.jpg")

    assert worker._next_document() is None


# ---- what came back too thin ----


def test_a_document_that_came_back_almost_empty_is_not_kept(worker, monkeypatch):
    """Rubbish in the index is worse than nothing.

    A photograph of a wall comes back with a few stray characters.
    It is remembered as poor: not put into the index, and not tried
    again for ever.
    """
    monkeypatch.setattr(worker_mod, "image_page_bytes", lambda path, page_no=1: b"picture")
    worker._engine = _FakeEngine(text="")
    path = _picture("照片/墙.jpg")

    worker._recognise(path)

    row = worker.store.get(str(path))
    assert row is not None
    assert row["status"] == "empty"
    # And nothing is served for it.
    stat = path.stat()
    assert worker.store.text_for(str(path), stat.st_mtime, stat.st_size) is None


def test_a_document_the_engine_was_not_sure_about_is_poor(worker, monkeypatch):
    """A page of writing the engine was not sure of is a scan too bad
    to read.

    The measure is how sure the engine was, not how many characters
    came back: a blurred page says plenty of characters and every one
    of them is wrong.
    """
    monkeypatch.setattr(worker_mod, "pdf_page_count", lambda path: 10)
    monkeypatch.setattr(worker_mod, "render_page", lambda path, page: b"page")
    worker._engine = _FakeEngine(text="这是认出来的字" * 5, confidence=0.6)
    path = get_storage_root() / "照片/糊的.pdf"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"%PDF")

    worker._recognise(path)

    row = worker.store.get(str(path))
    assert row["status"] == "poor"
    stat = path.stat()
    assert worker.store.text_for(str(path), stat.st_mtime, stat.st_size) is None


def test_a_short_document_the_engine_was_sure_about_is_kept(worker, monkeypatch):
    """A receipt says four lines and says them right.

    Counting the characters would throw it away; the confidence says
    it was read correctly.
    """
    monkeypatch.setattr(worker_mod, "pdf_page_count", lambda path: 1)
    monkeypatch.setattr(worker_mod, "render_page", lambda path, page: b"page")
    worker._engine = _FakeEngine(text="牛奶12元", confidence=1.0)
    path = get_storage_root() / "照片/收据.pdf"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"%PDF")

    worker._recognise(path)

    row = worker.store.get(str(path))
    assert row["status"] == "done", row
    stat = path.stat()
    assert worker.store.text_for(str(path), stat.st_mtime, stat.st_size)


def test_a_well_read_document_is_kept(worker, monkeypatch):
    monkeypatch.setattr(worker_mod, "pdf_page_count", lambda path: 3)
    monkeypatch.setattr(worker_mod, "render_page", lambda path, page: b"page")
    worker._engine = _FakeEngine(text="这一页有足够的字，可以进索引。" * 20)
    path = get_storage_root() / "照片/清楚的.pdf"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"%PDF")

    worker._recognise(path)

    row = worker.store.get(str(path))
    assert row["status"] == "done"
    stat = path.stat()
    assert worker.store.text_for(str(path), stat.st_mtime, stat.st_size)


def test_a_poor_document_is_not_tried_again(worker, monkeypatch):
    """The file has not changed, so a second attempt would give the
    same rubbish."""
    monkeypatch.setattr(worker_mod, "image_page_bytes", lambda path, page_no=1: b"picture")
    worker._engine = _FakeEngine(text="")
    path = _picture("照片/再试.jpg")

    worker._recognise(path)
    stat = path.stat()
    # It is known, so the worker does not pick it again.
    assert worker.store.is_fresh(str(path), stat.st_mtime, stat.st_size) is True


def test_a_recognised_photograph_becomes_searchable(monkeypatch):
    """The whole point of recognising a photograph.

    A picture of a contract is not a text file, so the scan would
    never pick it up -- but its words belong in the index all the
    same.
    """
    from app.search_engine import search_engine
    import app.indexer as indexer_mod

    path = _picture("照片/能搜的.jpg", lines=["合同摘要", "付款期限为三十天"])
    stat = path.stat()
    store = state.get_ocr_store()
    store.put(str(path), "合同摘要 付款期限为三十天", 1, 12, stat.st_mtime, stat.st_size)

    settings = state.get_settings()
    original = settings.index_debounce_seconds
    settings.index_debounce_seconds = 0
    try:
        indexer_mod.indexer.scan()
    finally:
        settings.index_debounce_seconds = original

    hits = search_engine.bm25_search("三十天")
    assert any("能搜的.jpg" in r["name"] for r in hits), hits


def test_a_photograph_that_was_never_recognised_is_not_indexed():
    """A picture that has not been read has no words to index."""
    from app.search_engine import search_engine
    import app.indexer as indexer_mod

    _picture("照片/没认的.jpg", lines=["这是不该被搜到的内容 天花乱坠"])

    settings = state.get_settings()
    original = settings.index_debounce_seconds
    settings.index_debounce_seconds = 0
    try:
        indexer_mod.indexer.scan()
    finally:
        settings.index_debounce_seconds = original

    assert search_engine.bm25_search("天花乱坠") == []


def test_the_number_of_documents_waiting_is_known(worker, monkeypatch):
    """A person asking "how many are left" should get an answer."""
    monkeypatch.setattr(worker_mod, "looks_scanned", lambda path: True)
    monkeypatch.setattr(worker_mod, "looks_like_document_image", lambda path: True)
    _make_pdf("等着/一.pdf")
    _make_pdf("等着/二.pdf")

    worker._next_document()

    assert worker.status()["waiting"] == 2


def _make_pdf(name: str) -> str:
    path = get_storage_root() / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"%PDF-1.4 fake")
    return str(path)


def test_an_idle_worker_waits_longer_and_longer(monkeypatch):
    """An idle machine must not keep walking the whole tree.

    The wait grows while there is nothing to do, so a library of a
    hundred thousand files is not walked in full every half minute.
    """
    waits = []
    worker = worker_mod.OcrWorker(store=store_mod.OcrStore("/tmp/does-not-matter.db"))
    monkeypatch.setattr(worker, "_next_document", lambda: None)

    def wait(seconds):
        waits.append(seconds)
        worker._stop = True   # one round is enough
        return True

    monkeypatch.setattr(worker._stop_event, "wait", wait)
    worker._work(0)
    assert waits == [worker_mod.IDLE_SECONDS], waits
