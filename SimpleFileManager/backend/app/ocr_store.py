"""What the OCR has already read.

Recognising a book takes minutes, so the result is kept: a scan of the
library must not be redone every time the index runs.

The text is stored beside the other databases, keyed by the path, and
judged fresh the way the index manifest is judged fresh -- by the
file's modification time and size. A file that was replaced is
recognised again; a file that did not move is not.

A document that was recognised and turned out to hold no words is
remembered too, with nothing in it. Otherwise the worker would try it
again for ever, and a photo album would be the only thing the machine
ever looked at.
"""

import os
import sqlite3
import threading
import time
from pathlib import Path
from typing import Optional

CREATE_OCR_TEXT = """
CREATE TABLE IF NOT EXISTS ocr_text (
    path       TEXT PRIMARY KEY,
    mtime      REAL NOT NULL,
    size       INTEGER NOT NULL,
    pages      INTEGER NOT NULL DEFAULT 0,
    chars      INTEGER NOT NULL DEFAULT 0,
    text       TEXT NOT NULL DEFAULT '',
    status     TEXT NOT NULL DEFAULT 'done',
    updated_at INTEGER NOT NULL
)
"""

# The pages, one by one. A book of three hundred pages takes five
# minutes of cores, and the machine may be wanted by somebody else in
# the middle of it. Writing each page down as it is recognised means
# an interrupted book is picked up where it stopped rather than
# started again.
CREATE_OCR_PAGES = """
CREATE TABLE IF NOT EXISTS ocr_pages (
    path    TEXT NOT NULL,
    page_no INTEGER NOT NULL,
    text    TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (path, page_no)
)
"""


class OcrStore:
    """The recognised text, and what has been recognised already."""

    def __init__(self, db_path: str):
        self.db_path = db_path
        # One lock for the store, the way the other stores do it: the
        # worker writes while the indexer reads, and a reader that saw
        # half of a write would put half a document into the index.
        self._lock = threading.Lock()

    def _connect(self) -> sqlite3.Connection:
        from . import db

        conn = db.connect(self.db_path)
        conn.execute(CREATE_OCR_TEXT)
        conn.execute(CREATE_OCR_PAGES)
        conn.commit()
        return conn

    def _init(self):
        conn = self._connect()
        try:
            conn.close()
        except Exception:
            pass

    def get(self, path: str) -> Optional[dict]:
        """What is known about this file."""
        conn = self._connect()
        try:
            row = conn.execute(
                "SELECT path, mtime, size, pages, chars, text, status, updated_at "
                "FROM ocr_text WHERE path = ?", (path,),
            ).fetchone()
        finally:
            conn.close()
        if row is None:
            return None
        return {
            "path": row[0], "mtime": row[1], "size": row[2], "pages": row[3],
            "chars": row[4], "text": row[5], "status": row[6], "updated_at": row[7],
        }

    def is_fresh(self, path: str, mtime: float, size: int) -> bool:
        """Whether what is stored still describes the file.

        A file that was replaced has a new modification time or a new
        size, and what was recognised for the old one is no good.
        """
        row = self.get(path)
        if row is None:
            return False
        if row["status"] == "failed":
            # A failure is remembered too, so the worker does not try
            # the same broken file for ever.
            return False
        return abs(float(row["mtime"]) - float(mtime)) < 0.001 and int(row["size"]) == int(size)

    def is_usable(self, path: str, mtime: float, size: int) -> bool:
        """Whether there is anything worth reading.

        A file that was recognised and came out almost empty is
        remembered but not served: the scan was too bad to read, and
        what came back is noise.
        """
        row = self.get(path)
        if row is None:
            return False
        if row["status"] in ("failed", "poor", "empty"):
            return False
        return self.is_fresh(path, mtime, size)

    def text_for(self, path: str, mtime: float, size: int) -> Optional[str]:
        """The recognised text, if it is still good."""
        if not self.is_usable(path, mtime, size):
            return None
        row = self.get(path)
        if row is None:
            return None
        return row["text"] or ""

    def put(self, path: str, text: str, pages: int, chars: int,
            mtime: float, size: int, status: str = "done"):
        """Remember what was recognised."""
        with self._lock:
            conn = self._connect()
            try:
                conn.execute(
                    "INSERT INTO ocr_text (path, mtime, size, pages, chars, text, status, updated_at) "
                    "VALUES (?, ?, ?, ?, ?, ?, ?, ?) "
                    "ON CONFLICT(path) DO UPDATE SET "
                    "mtime = excluded.mtime, size = excluded.size, "
                    "pages = excluded.pages, chars = excluded.chars, "
                    "text = excluded.text, status = excluded.status, "
                    "updated_at = excluded.updated_at",
                    (path, float(mtime), int(size), int(pages), int(chars),
                     text or "", status, int(time.time())),
                )
                conn.commit()
            finally:
                conn.close()

    def forget(self, path: str) -> int:
        """Forget a file: it was deleted, or moved."""
        with self._lock:
            conn = self._connect()
            try:
                count = conn.execute("DELETE FROM ocr_text WHERE path = ?", (path,)).rowcount
                conn.commit()
            finally:
                conn.close()
        return count

    def rename(self, old_path: str, new_path: str) -> int:
        """Follow a file that moved.

        The words were read out of that file, not out of its name, so
        they move with it.
        """
        with self._lock:
            conn = self._connect()
            try:
                count = conn.execute(
                    "UPDATE ocr_text SET path = ?, updated_at = ? WHERE path = ?",
                    (new_path, int(time.time()), old_path),
                ).rowcount
                conn.commit()
            finally:
                conn.close()
        return count

    # -- the pages ---------------------------------------------------------

    def put_page(self, path: str, page_no: int, text: str):
        """Remember one page, so an interrupted book can be picked up."""
        with self._lock:
            conn = self._connect()
            try:
                conn.execute(
                    "INSERT INTO ocr_pages (path, page_no, text) VALUES (?, ?, ?) "
                    "ON CONFLICT(path, page_no) DO UPDATE SET text = excluded.text",
                    (path, int(page_no), text or ""),
                )
                conn.commit()
            finally:
                conn.close()

    def pages_done(self, path: str) -> dict[int, str]:
        """The pages that are already recognised."""
        conn = self._connect()
        try:
            rows = conn.execute(
                "SELECT page_no, text FROM ocr_pages WHERE path = ?", (path,)
            ).fetchall()
        finally:
            conn.close()
        return {int(r[0]): r[1] for r in rows}

    def forget_pages(self, path: str) -> int:
        """Throw away the pages of a document that has changed."""
        with self._lock:
            conn = self._connect()
            try:
                count = conn.execute("DELETE FROM ocr_pages WHERE path = ?", (path,)).rowcount
                conn.commit()
            finally:
                conn.close()
        return count

    def documents(self, limit: int = 20) -> list[dict]:
        """The files that have been read, most recent first.

        The person who waited for the recognition wants to see what
        came out of it: whether the pages were read at all, and what
        the words were.

        A file that is no longer there is not in the list. It can be
        gone without the service hearing about it -- deleted from
        another machine, moved by hand, or removed while the machine
        was off -- and a list that still shows it would be telling
        the person about a document that does not exist.
        """
        conn = self._connect()
        try:
            rows = conn.execute(
                "SELECT path, pages, chars, status, updated_at FROM ocr_text "
                "ORDER BY updated_at DESC, rowid DESC LIMIT ?",
                (int(limit),),
            ).fetchall()
        finally:
            conn.close()
        out = []
        for r in rows:
            try:
                if not os.path.exists(r[0]):
                    continue
            except OSError:
                continue
            out.append(
                {
                    "path": r[0],
                    "pages": r[1],
                    "chars": r[2],
                    "status": r[3],
                    "updated_at": r[4],
                }
            )
        return out

    def known_paths(self) -> set[str]:
        conn = self._connect()
        try:
            rows = conn.execute("SELECT path FROM ocr_text").fetchall()
        finally:
            conn.close()
        return {r[0] for r in rows}
