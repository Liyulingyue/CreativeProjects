"""Three things the person who owns the library asked for.

  * the pictures can be left alone: some photographs are a meeting
    photographed on a phone and worth reading, some are just pictures;
  * what the recognition read should be visible -- otherwise there is
    no way to tell whether it read the page or photographed the wall;
  * the recognised words should be searchable by meaning, not only by
    word.
"""

import importlib

import pytest

from app.deps import get_storage_root, state

ocr_mod = importlib.import_module("app.ocr")
store_mod = importlib.import_module("app.ocr_store")
worker_mod = importlib.import_module("app.ocr_worker")


class _FakeEngine:
    def __init__(self, text="会议纪要：第一条，预算三万；第二条，下周验收。" * 3):
        self.text = text
        self.confidence = 1.0
        self.calls = 0

    def recognize(self, image: bytes):
        self.calls += 1
        return ocr_mod.OcrResult(self.text, self.confidence)


@pytest.fixture
def worker(tmp_path):
    worker = worker_mod.OcrWorker(store=store_mod.OcrStore(str(tmp_path / "ocr.db")))
    worker._engine = _FakeEngine()
    return worker


def _document_photo(tmp_path, name="会议纪要.jpg"):
    """A picture that looks like a document."""
    from PIL import Image, ImageDraw

    path = tmp_path / name
    img = Image.new("RGB", (1200, 1600), "white")
    draw = ImageDraw.Draw(img)
    for i in range(20):
        draw.text((100, 120 + i * 60), "会议纪要" * 4, fill="black")
    img.save(path)
    return path


# ---- the pictures can be left alone ----


def test_the_pictures_are_left_alone_when_the_owner_says_so(worker, tmp_path, monkeypatch):
    """A library of photographs should not be chewed through."""
    photo = _document_photo(tmp_path)
    root = get_storage_root()
    (root / "照片").mkdir(parents=True, exist_ok=True)
    (root / "照片" / photo.name).write_bytes(photo.read_bytes())

    monkeypatch.setattr(worker_mod, "looks_like_document_image", lambda path: True)
    monkeypatch.setattr(worker, "_images_wanted", lambda: False)

    assert worker._next_document() is None, "照片还是被挑走了"


def test_the_pictures_are_read_when_the_owner_wants_it(worker, tmp_path, monkeypatch):
    """The same picture, with the switch on."""
    photo = _document_photo(tmp_path)
    root = get_storage_root()
    (root / "照片").mkdir(parents=True, exist_ok=True)
    (root / "照片" / photo.name).write_bytes(photo.read_bytes())

    monkeypatch.setattr(worker_mod, "looks_like_document_image", lambda path: True)
    monkeypatch.setattr(worker, "_images_wanted", lambda: True)

    assert worker._next_document() is not None


def test_the_switch_is_read_from_the_settings(worker, monkeypatch):
    """The switch is a setting, not a constant."""
    class _Settings:
        ocr_images = False

    monkeypatch.setattr(state, "get_settings", lambda: _Settings())
    assert worker._images_wanted() is False

    class _On:
        ocr_images = True

    monkeypatch.setattr(state, "get_settings", lambda: _On())
    assert worker._images_wanted() is True


def test_a_broken_settings_read_does_not_stop_the_pictures(worker, monkeypatch):
    """Better to guess than to stop."""
    def _boom():
        raise RuntimeError("no settings")

    monkeypatch.setattr(state, "get_settings", _boom)
    assert worker._images_wanted() is True


# ---- what the recognition read is visible ----


def test_the_recognised_text_can_be_looked_at(worker, tmp_path):
    """The words are in the cache, and the cache will hand them over."""
    photo = _document_photo(tmp_path)
    worker._recognise(photo)

    row = worker.store.get(str(photo))
    assert row is not None
    assert row["text"]


def test_the_list_of_recognised_files_is_in_order(tmp_path):
    """Most recent first: the file just read is the one you look at."""
    store = store_mod.OcrStore(str(tmp_path / "ocr.db"))
    first = tmp_path / "先.txt"
    second = tmp_path / "后.txt"
    for path in (first, second):
        path.write_text("字")

    stat = first.stat()
    store.put(str(first), "字", 1, 1, stat.st_mtime, stat.st_size)
    stat = second.stat()
    store.put(str(second), "字", 1, 1, stat.st_mtime, stat.st_size)

    docs = store.documents(limit=20)
    assert [d["path"] for d in docs][:2] == [str(second), str(first)]
    assert docs[0]["chars"] == 1


def test_a_file_that_was_never_read_has_nothing_to_show(worker, tmp_path):
    """No file, no text: the interface says so rather than making it up."""
    path = tmp_path / "没有.pdf"
    path.write_bytes(b"%PDF")
    assert worker.store.get(str(path)) is None


# ---- the recognised words are searchable by meaning ----


def test_the_recognised_words_go_into_the_index_and_the_vectors(worker, tmp_path, monkeypatch):
    """Not only the keyword channel.

    The indexer reads the file once and hands the same text to both:
    the keyword index and the embedding. A scanned document that is
    only in the keyword index can be found by word but not by meaning,
    which is half an answer.
    """
    from app import indexer as indexer_mod

    photo = _document_photo(tmp_path)
    worker._recognise(photo)
    # The indexer reads the cache the whole service shares.
    monkeypatch.setattr(state, "get_ocr_store", lambda: worker.store)

    indexer = indexer_mod.AutoIndexer()
    content = indexer._read_content(str(photo))
    assert content, "索引器没有从认出来的字里拿到文本"
    assert "会议纪要" in content


def test_a_file_that_is_no_longer_there_is_not_in_the_list(tmp_path):
    """The list must not tell the person about a document that does
    not exist.

    A file can go without the service hearing about it: deleted from
    another machine, moved by hand, removed while the machine was
    off.
    """
    store = store_mod.OcrStore(str(tmp_path / "ocr.db"))
    there = tmp_path / "还在.pdf"
    there.write_bytes(b"%PDF")
    gone = tmp_path / "没了.pdf"
    gone.write_bytes(b"%PDF")

    stat = there.stat()
    store.put(str(there), "字", 1, 1, stat.st_mtime, stat.st_size)
    stat = gone.stat()
    store.put(str(gone), "字", 1, 1, stat.st_mtime, stat.st_size)
    gone.unlink()

    paths = [d["path"] for d in store.documents(limit=20)]
    assert str(there) in paths
    assert str(gone) not in paths, "已经不存在的文件还挂在清单上"
