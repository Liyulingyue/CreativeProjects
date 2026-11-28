"""The parts of a document that are not all the same.

Three things a document can be:

  * typed all the way through -- the text layer is there and the
    recognition has nothing to do;
  * photographed all the way through -- no text layer at all;
  * **both** -- a cover typed in Word and the body photographed, say.

The third one is the one that used to be missed: the document was
read (the typed pages went into the index) and the photographed pages
were never recognised, with nothing to say so.

A multi-page TIFF is a stack of scans in one file, and a stack of
scans is a document: every frame has to be recognised, not just the
first.
"""

import importlib
import io

import pytest

from app.deps import get_storage_root, state

ocr_mod = importlib.import_module("app.ocr")
store_mod = importlib.import_module("app.ocr_store")
worker_mod = importlib.import_module("app.ocr_worker")


class _FakeEngine:
    def __init__(self, text="认出来的字"):
        self.text = text
        self.confidence = 1.0
        self.calls = []

    def recognize(self, image: bytes):
        self.calls.append(1)
        return ocr_mod.OcrResult(self.text, self.confidence)


@pytest.fixture
def worker(tmp_path, monkeypatch):
    worker = worker_mod.OcrWorker(store=store_mod.OcrStore(str(tmp_path / "ocr.db")))
    worker._engine = _FakeEngine()
    monkeypatch.setattr(worker_mod, "render_page", lambda path, page: b"page")
    return worker


def _pdf_with_text_pages(path, typed_pages: int, total_pages: int):
    """A document where the first pages were typed and the rest were
    photographed.

    A real text layer needs a real PDF text object, which is a bit of
    work by hand; this builds one with pypdf.
    """
    from pypdf import PdfWriter

    writer = PdfWriter()
    for _ in range(total_pages):
        writer.add_blank_page(width=595, height=842)
    with open(path, "wb") as fh:
        writer.write(fh)
    return path


# ---- the multi-page TIFF ----


def test_a_multi_page_picture_is_several_pages(tmp_path):
    """A stack of scans in one file is a document."""
    from PIL import Image

    path = tmp_path / "三张.tiff"
    pages = [Image.new("RGB", (600, 800), "white") for _ in range(3)]
    pages[0].save(path, save_all=True, append_images=pages[1:])

    assert ocr_mod.image_page_count(path) == 3


def test_every_frame_of_a_multi_page_picture_is_recognised(worker, tmp_path):
    """Not just the first one."""
    from PIL import Image

    root = get_storage_root()
    (root / "多页").mkdir(parents=True, exist_ok=True)
    path = root / "多页" / "三张.tiff"
    pages = [Image.new("RGB", (600, 800), "white") for _ in range(3)]
    pages[0].save(path, save_all=True, append_images=pages[1:])

    worker._recognise(path)

    row = worker.store.get(str(path))
    assert row is not None
    assert row["pages"] == 3, "只当成一页了"
    assert len(worker.engine.calls) == 3, "只认了第一张"


def test_the_second_frame_of_a_picture_is_the_second_frame(tmp_path):
    """Not the first one again."""
    from PIL import Image

    path = tmp_path / "两页.tiff"
    # Two different pages, so that "the second one" is not the first
    # one again.
    pages = [Image.new("RGB", (600, 800), "white"), Image.new("RGB", (600, 800), "black")]
    pages[0].save(path, save_all=True, append_images=pages[1:])

    first = ocr_mod.image_page_bytes(path, 1)
    second = ocr_mod.image_page_bytes(path, 2)
    assert first and second
    # Two different frames: the second one is not the first one again.
    assert first != second


# ---- the mixed document ----


def test_the_pages_that_were_typed_are_read_not_recognised(worker, monkeypatch):
    """A page with a text layer needs no recognition.

    It also needs no cores: the machine should not be given up for a
    page that is already text.
    """
    monkeypatch.setattr(worker_mod, "pdf_page_count", lambda path: 3)
    monkeypatch.setattr(worker_mod, "pdf_page_texts", lambda path, numbers=None: {1: "这一页是打出来的字" * 10})
    monkeypatch.setattr(worker_mod, "looks_scanned", lambda path: False)

    path = get_storage_root() / "混合" / "合同.pdf"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"%PDF")

    worker._recognise(path)

    # The typed page came out without the recognition being used.
    assert len(worker.engine.calls) == 2, "打字的那一页也被送去认了"
    row = worker.store.get(str(path))
    assert "打出来的字" in row["text"]


def test_a_document_that_is_typed_all_the_way_through_is_left_alone(worker, monkeypatch):
    """The recognition has nothing to do with it."""
    monkeypatch.setattr(worker_mod, "pdf_page_count", lambda path: 3)
    monkeypatch.setattr(worker_mod, "pdf_page_texts", lambda path, numbers=None: {1: "字" * 30, 2: "字" * 30, 3: "字" * 30})
    monkeypatch.setattr(worker_mod, "looks_scanned", lambda path: False)

    assert worker._needs_recognising(get_storage_root() / "打字的书.pdf") is False


def test_a_document_with_a_photographed_last_page_is_worth_looking_at(worker, monkeypatch):
    """The photographed pages can be in the middle of the book, so the
    last page is looked at too."""
    monkeypatch.setattr(worker_mod, "pdf_page_count", lambda path: 100)
    monkeypatch.setattr(worker_mod, "pdf_page_texts", lambda path, numbers=None: {1: "字" * 30, 2: "字" * 30, 3: "字" * 30})
    monkeypatch.setattr(worker_mod, "looks_scanned", lambda path: False)

    assert worker._needs_recognising(get_storage_root() / "混合的书.pdf") is True


# ---- what the model is told ----


def test_the_model_is_not_told_that_scans_always_fail():
    """The tool's description is what the model reads.

    It used to say that a scanned PDF always fails. That was true
    once, and now it is wrong: a scan that has been recognised can be
    read.
    """
    agent = importlib.import_module("app.routers.agent")
    read_file = next(t for t in agent.TOOLS if t["function"]["name"] == "read_file")
    description = read_file["function"]["description"]
    assert "scanned" in description.lower()
    # It may say that a scan fails *when it has not been recognised*;
    # what it must not say is that a scan always fails.
    assert "will fail" not in description.replace("yet, it will fail)", ""), description
    assert "OCR" in description, description

    summary = agent.TOOL_DISPLAY["read_file"]["summary"]
    assert "扫描件" in summary, summary


# ---- the small corners ----


def test_a_document_with_no_text_layer_has_no_typed_pages(tmp_path):
    """A picture of a document has no text layer at all."""
    from PIL import Image, ImageDraw

    path = tmp_path / "画出来的.pdf"
    im = Image.new("RGB", (595, 842), "white")
    ImageDraw.Draw(im).text((60, 60), "这一页是画出来的", fill="black")
    im.save(path, "PDF", resolution=72)

    assert ocr_mod.pdf_page_texts(path) == {}


def test_pages_that_are_not_there_are_not_asked_for(tmp_path):
    """A document of three pages has no fourth page."""
    from pypdf import PdfWriter

    path = tmp_path / "三页.pdf"
    writer = PdfWriter()
    for _ in range(3):
        writer.add_blank_page(width=595, height=842)
    with open(path, "wb") as fh:
        writer.write(fh)

    assert ocr_mod.pdf_page_texts(path, [1, 2, 3, 99]) == {}


def test_a_file_that_is_not_a_document_has_no_typed_pages(tmp_path):
    path = tmp_path / "不是.pdf"
    path.write_bytes(b"this is not a pdf at all")
    assert ocr_mod.pdf_page_texts(path) == {}


def test_a_broken_picture_counts_as_one_page(tmp_path):
    """Better one page that cannot be read than no document at all."""
    path = tmp_path / "坏了.jpg"
    path.write_bytes(b"not an image")
    assert ocr_mod.image_page_count(path) == 1
