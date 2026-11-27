"""Recognising the text of the scanned documents.

A scanned PDF has no text layer, so the words on it have to be read off
the pictures. That is slow -- about a second a page on this box -- and
it wants the cores, so the work is done carefully:

  * the cores are taken for the moment it takes to recognise one
    page, and given back between pages. A conversation therefore waits
    for at most one page, never for a whole book;
  * while somebody is talking, the worker does not take the cores at
    all. The model has priority, the same way it has priority over the
    picture index;
  * a document is recognised a page at a time, and the text so far is
    written down as it goes. A book that is interrupted half way
    through is picked up where it stopped rather than started again.

The recognised text is kept in the OcrStore, so the same book is never
recognised twice.
"""

import logging
import threading
import time
from pathlib import Path
from typing import Optional

from .cpu_pool import CpuPoolBusy, get_big_pool
from .interaction import interaction
from .ocr import (
    IMAGE_EXTENSIONS,
    MIN_CHARS_PER_PAGE,
    MIN_CONFIDENCE,
    MIN_USEFUL_CHARS,
    OcrEngine,
    OcrError,
    OcrResult,
    OcrUnavailable,
    image_page_bytes,
    image_page_count,
    looks_like_document_image,
    looks_scanned,
    pdf_page_count,
    pdf_page_texts,
    render_page,
)

log = logging.getLogger(__name__)

# How long to wait for the cores before giving up on a page. The
# picture index waits two minutes; the same patience is right here,
# because the alternative is to skip a page of a book forever.
POOL_WAIT_TIMEOUT = 120.0

# How many pages one document may take in one go before the worker
# takes a breath. A book of three hundred pages is five minutes of
# cores, and the machine is a shared one.
PAGES_PER_BREATH = 40

# How long to wait between breaths, and how long to wait when somebody
# is talking.
BREATH_SECONDS = 5.0
YIELD_SECONDS = 2.0

# How long one document waits for a quiet moment before it gives up
# for now. A conversation that lasts all evening must not hold the
# document for ever: the pages that are done are kept, and the book is
# picked up again later.
MAX_YIELD_SECONDS = 120.0

# How long to wait before looking for more documents when there are
# none. The scan is cheap, but not free, and a library of a hundred
# thousand files is walked in full every time. The wait grows when
# there is nothing to do, so an idle machine does not keep walking the
# tree for ever.
IDLE_SECONDS = 30.0
MAX_IDLE_SECONDS = 300.0

# How many of the waiting documents are listed for the person to see.
# A library of scans can have hundreds of them, and a list of hundreds
# is a list nobody reads.
WAITING_PATHS_SHOWN = 20

# Documents larger than this are not recognised: they are not books,
# they are something else, and a person who put one there probably
# knows what it is.
MAX_DOCUMENT_BYTES = 200 * 1024 * 1024


def _fresh_status(**overrides) -> dict:
    status = {
        "running": False,
        "paused": False,
        "documents": 0,
        "documents_done": 0,
        "documents_failed": 0,
        "pages": 0,
        "pages_done": 0,
        "chars": 0,
        "current": "",
        "waiting": 0,
        "waiting_paths": [],
        "started_at": None,
        "finished_at": None,
        "error": "",
    }
    status.update(overrides)
    return status


class OcrWorker:
    """Reads the words off the scanned documents, one page at a time."""

    def __init__(self, store=None, engine=None):
        self._lock = threading.Lock()
        self._thread: Optional[threading.Thread] = None
        self._stop = False
        # Set when the worker is told to stop. The waits use it, so a
        # stop does not have to wait out a sleep.
        self._stop_event = threading.Event()
        self._paused = False
        self._resume_event = threading.Event()
        self._resume_event.set()
        self._status = _fresh_status()
        self._store = store
        self._engine = engine

    # -- the parts that can be swapped out in a test ------------------------

    @property
    def store(self):
        if self._store is None:
            from .deps import state

            self._store = state.get_ocr_store()
        return self._store

    @property
    def engine(self) -> OcrEngine:
        if self._engine is None:
            self._engine = OcrEngine()
        return self._engine

    # -- control -----------------------------------------------------------

    def start(self, limit: int = 0) -> dict:
        """Start recognising, in the background.

        `limit` caps the number of pages (0 means as many as there
        are).
        """
        with self._lock:
            if self._thread and self._thread.is_alive():
                # Inside the lock: the status is read directly. Asking
                # for it through status() would take the same lock
                # again, and a lock that is not reentrant deadlocks.
                return {**self._status, "started": False,
                        "reason": "识别已经在跑了"}
            self._stop = False
            self._stop_event.clear()
            self._paused = False
            self._resume_event.set()
            self._status = _fresh_status(running=True, started_at=time.time())
            self._thread = threading.Thread(
                target=self._run, args=(limit,), daemon=True, name="ocr-worker")
            self._thread.start()
        return {**self.status(), "started": True}

    def pause(self) -> dict:
        with self._lock:
            if not (self._thread and self._thread.is_alive()):
                return {**self._status, "paused": False, "started": False,
                        "reason": "没有正在进行的识别"}
            self._paused = True
            self._status["paused"] = True
            self._resume_event.clear()
        return {**self.status(), "started": True}

    def resume(self) -> dict:
        with self._lock:
            if not (self._thread and self._thread.is_alive()):
                return {**self._status, "paused": False, "started": False,
                        "reason": "没有正在进行的识别"}
            self._paused = False
            self._status["paused"] = False
            self._resume_event.set()
        return {**self._status, "started": True}

    def stop(self) -> dict:
        with self._lock:
            self._stop = True
            self._stop_event.set()
            self._paused = False
            self._status["paused"] = False
            self._resume_event.set()
        return self.status()

    def status(self) -> dict:
        with self._lock:
            return dict(self._status)

    # -- the work ----------------------------------------------------------

    def _run(self, limit: int) -> None:
        try:
            self._work(limit)
        except Exception:
            log.exception("the OCR worker failed")
        finally:
            with self._lock:
                self._status["running"] = False
                self._status["finished_at"] = time.time()
                self._status["current"] = ""

    def _work(self, limit: int) -> None:
        idle = IDLE_SECONDS
        while not self._stop:
            if self._paused:
                # A pause waits here rather than ending the run, so
                # that "resume" continues where it stopped.
                self._resume_event.wait(0.5)
                continue
            document = self._next_document()
            if document is None:
                # Nothing to do. The wait is interruptible, so a stop
                # does not have to wait out the whole idle time, and it
                # grows while there is nothing to do.
                self._stop_event.wait(idle)
                idle = min(MAX_IDLE_SECONDS, idle * 2)
                continue
            idle = IDLE_SECONDS
            if limit and self._status["pages_done"] >= limit:
                break
            self._recognise(document)
            if self._stop:
                break

    def _next_document(self) -> Optional[Path]:
        """The next document that has to be recognised.

        The whole tree is looked at, not just up to the first one, so
        that the number of documents still waiting is known: a person
        asking "how many are left" should get an answer.
        """
        from .deps import get_storage_root

        root = get_storage_root()
        waiting = 0
        waiting_paths: list[str] = []
        chosen: Optional[Path] = None
        for candidate in self._candidates(root):
            if self._stop:
                break
            try:
                stat = candidate.stat()
            except OSError:
                continue
            if stat.st_size > MAX_DOCUMENT_BYTES:
                continue
            if self.store.is_fresh(str(candidate), stat.st_mtime, stat.st_size):
                continue
            if candidate.suffix.lower() in IMAGE_EXTENSIONS:
                # A photograph of a document. The picture is the page,
                # so there is nothing to render -- but most photographs
                # are not documents, and the recognition must not chew
                # through a photo album.
                if not self._images_wanted():
                    continue
                if not looks_like_document_image(candidate):
                    continue
            elif not self._needs_recognising(candidate):
                continue
            waiting += 1
            if len(waiting_paths) < WAITING_PATHS_SHOWN:
                waiting_paths.append(str(candidate))
            if chosen is None:
                chosen = candidate
        with self._lock:
            self._status["waiting"] = waiting
            self._status["waiting_paths"] = waiting_paths
        return chosen

    def _images_wanted(self) -> bool:
        """Whether the photographs are to be read as well.

        Some pictures are documents photographed on a phone -- a
        meeting, a receipt -- and some are just pictures. The person
        who owns the library decides whether the pictures are worth
        the machine's time at all.
        """
        from .deps import state

        try:
            return bool(state.get_settings().ocr_images)
        except Exception:
            log.warning("could not read the settings", exc_info=True)
            return True

    def _needs_recognising(self, path: Path) -> bool:
        """Whether this document has pages that have to be recognised.

        A document can be typed and photographed at the same time: a
        cover typed in Word and the body photographed, say. Only the
        photographed pages need the recognition; the typed ones are
        read as they are.

        Whether such a document needs the recognition is decided on a
        few pages -- the first three and the last -- because deciding
        it for a book of three hundred pages should not take half a
        minute. A document whose photographed pages are only in the
        middle is missed; it is still read (the typed pages are), just
        not recognised.
        """
        if looks_scanned(path):
            return True
        pages = pdf_page_count(path)
        if pages <= 0:
            return False
        checked = [1, 2, 3, pages]
        with_text = pdf_page_texts(path, checked)
        return len(with_text) < len(set(checked))

    def _candidates(self, root: Path):
        """The documents and the photographs under the storage root.

        Hidden places are left out: they hold deleted and half-written
        files, and a photograph of a deleted document is not worth
        reading.
        """
        patterns = ["*.pdf", "*.jpg", "*.jpeg", "*.png", "*.tif", "*.tiff", "*.bmp", "*.webp"]
        seen: set[Path] = set()
        for pattern in patterns:
            try:
                found = sorted(root.rglob(pattern))
            except (PermissionError, OSError):
                continue
            for entry in found:
                if entry in seen:
                    continue
                if any(part.startswith(".") for part in entry.parts):
                    continue
                if not entry.is_file():
                    continue
                seen.add(entry)
                yield entry

    def _recognise(self, path: Path) -> None:
        """One document, page by page.

        Each page is written down as it is recognised, so a book that
        is interrupted half way through is picked up where it stopped
        rather than started again.
        """
        with self._lock:
            self._status["documents"] += 1
            self._status["current"] = str(path)
        if path.suffix.lower() in IMAGE_EXTENSIONS:
            pages = image_page_count(path)
            typed: dict[int, str] = {}
        else:
            pages = pdf_page_count(path)
            # The pages that were typed are read as they are; the
            # photographed ones are recognised.
            typed = pdf_page_texts(path)
        if pages <= 0:
            self._failed(path, "打不开这个 PDF")
            return
        with self._lock:
            self._status["pages"] += pages

        already = self.store.pages_done(str(path))
        collected: list[str] = []
        confidences: list[float] = []
        waited = 0.0
        finished = False
        try:
            # A while loop, not a for one: a page that had to wait is
            # tried again, and a for loop would hand it the next number
            # instead.
            page_no = 1
            while page_no <= pages:
                if self._stop:
                    break
                if self._paused:
                    self._resume_event.wait(0.5)
                    continue
                if page_no in already:
                    # Recognised in an earlier run.
                    collected.append(already[page_no])
                    confidences.append(1.0)
                    page_no += 1
                    continue
                if page_no in typed:
                    # This page was typed, not photographed: no
                    # recognition, and no cores either.
                    collected.append(typed[page_no])
                    confidences.append(1.0)
                    page_no += 1
                    continue
                # The model has priority: if somebody is talking, wait
                # rather than take the cores away from them. The wait
                # has a limit -- a conversation that lasts all evening
                # must not hold the document for ever.
                if interaction.is_busy():
                    waited += YIELD_SECONDS
                    if self._stop:
                        break
                    if waited >= MAX_YIELD_SECONDS:
                        # Come back to this document later. The pages
                        # that are done are kept, and the book is
                        # picked up where it stopped.
                        with self._lock:
                            self._status["current"] = ""
                        return
                    time.sleep(YIELD_SECONDS)
                    continue
                result = self._recognise_page(path, page_no)
                page_no += 1
                if result is None:
                    continue
                collected.append(result.text)
                confidences.append(result.confidence)
                self.store.put_page(str(path), page_no - 1, result.text)
                with self._lock:
                    self._status["pages_done"] += 1
                    self._status["chars"] += len(result.text)
                if (page_no - 1) % PAGES_PER_BREATH == 0:
                    # A book is minutes of cores. The machine is a
                    # shared one.
                    time.sleep(BREATH_SECONDS)
            finished = page_no > pages
        except OcrUnavailable as e:
            self._failed(path, str(e))
            return
        except OcrError as e:
            self._failed(path, str(e))
            return

        if not finished:
            # The book was not finished. What was recognised is kept,
            # page by page, and the rest comes later. Nothing is
            # written down as "done": a half-read book that claimed to
            # be read would be a book that is searchable and wrong.
            with self._lock:
                self._status["current"] = ""
            return

        whole = "\n\n".join(chunk for chunk in collected if chunk.strip())
        self.store.put(
            str(path), whole, pages, len(whole),
            self._mtime(path), self._size(path),
            status=self._quality(collected, confidences),
        )
        with self._lock:
            self._status["documents_done"] += 1
            self._status["current"] = ""
        self._ask_for_a_scan()

    def _quality(self, collected: list[str], confidences: list[float]) -> str:
        """What came out of the recognition.

        A document that comes back unreadable was too bad to read -- a
        photograph of a wall, a page of shadows, a page so blurred
        that the words are guesses. Such a document is remembered as
        such: it is not put into the index (rubbish in the index is
        worse than nothing), and it is not tried again for ever (the
        file has not changed, so the second attempt would give the
        same rubbish).

        What tells a good page from a bad one is **how sure the engine
        was**, not how many characters came back. A receipt says four
        lines and says them right; a blurred page says four lines and
        says them wrong. Counting the characters would throw the
        receipt away and keep the blur.
        """
        written = sum(len(chunk.strip()) for chunk in collected)
        if written <= 0:
            return "empty"
        if written < MIN_USEFUL_CHARS:
            # There is something, but too little to be worth anything.
            return "poor"
        if confidences:
            # The mean of the pages that were read. A book with one
            # blurred page in it is still a book.
            mean = sum(confidences) / len(confidences)
            if mean < MIN_CONFIDENCE:
                return "poor"
        return "done"

    def recognise_now(self, path: Path) -> str:
        """Recognise one file, in the foreground.

        For the files the worker does not pick: a photograph of a
        document that does not look like one, or a scan the worker
        judged not to be a scan. The pages already recognised are kept,
        so this is not a second full pass over a book.
        """
        self._recognise(path)
        row = self.store.get(str(path))
        return (row or {}).get("text", "")

    def _ask_for_a_scan(self) -> None:
        """Ask the indexer to look again.

        The file on disk did not change -- only what is known about it
        did -- so the watcher has nothing to report and the scan would
        not happen until the next time round. A person who waited for
        the recognition should not have to wait for that as well.
        """
        try:
            from .indexer import indexer

            indexer.scan_async()
        except Exception:
            log.warning("could not ask the indexer for a scan", exc_info=True)

    def _page_image(self, path: Path, page_no: int) -> bytes:
        """The picture of one page.

        A photograph of a document is the page; a document has to be
        rendered.
        """
        if path.suffix.lower() in IMAGE_EXTENSIONS:
            data = image_page_bytes(path, page_no)
            if data:
                return data
            raise OcrError("这张图片打不开")
        return render_page(path, page_no)

    def _recognise_page(self, path: Path, page_no: int) -> Optional[OcrResult]:
        """One page: the cores for as long as it takes."""
        try:
            with get_big_pool().hold(timeout=POOL_WAIT_TIMEOUT):
                image = self._page_image(path, page_no)
                return self.engine.recognize(image)
        except CpuPoolBusy:
            log.info("the cores stayed busy; leaving page %d for later", page_no)
            return None
        except OcrUnavailable:
            raise
        except OcrError:
            raise
        except Exception:
            log.exception("could not recognise a page")
            return None

    def _failed(self, path: Path, reason: str) -> None:
        """Remember that this document could not be read.

        It is remembered so the worker does not try it again for ever:
        a broken file is broken until somebody replaces it.
        """
        try:
            self.store.put(
                str(path), "", 0, 0,
                self._mtime(path), self._size(path), status="failed",
            )
        except Exception:
            log.exception("could not record the failed document")
        with self._lock:
            self._status["documents_failed"] += 1
            self._status["current"] = ""
            self._status["error"] = reason

    def _mtime(self, path: Path) -> float:
        try:
            return path.stat().st_mtime
        except OSError:
            return 0.0

    def _size(self, path: Path) -> int:
        try:
            return path.stat().st_size
        except OSError:
            return 0


ocr_worker = OcrWorker()
