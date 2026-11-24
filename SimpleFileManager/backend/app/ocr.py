"""Reading the words off a scanned page.

A scanned PDF has no text layer: every page is a picture of paper. The
words on it have to be recognised from the picture.

The engine is RapidOCR: the PP-OCR models run on ONNX, on the CPU, with
no GPU and no network. The models come inside the package, so there is
nothing to download and nothing to configure.

Two things matter for how this behaves on this machine.

The cores. Recognising one page takes about 0.8 seconds and three
CPU-seconds, so it wants four cores to itself. It takes them the way
the picture index does -- for the moment it takes, and gives them back
between pages -- so a conversation never waits for a whole book.

The pictures. A scan usually holds one JPEG per page, and pulling that
JPEG out is five times faster than rendering the page. Rendering is the
fallback for the scans that hold something else.
"""

import io
import os
import shutil
import subprocess
import tempfile
from pathlib import Path
from typing import Optional

# How many threads the recognition gets. Four is what this box has to
# spare: more is not faster (the pages are small) and only takes cores
# away from the model.
DEFAULT_THREADS = 4

# A page with fewer characters than this is not a page of text. It is a
# blank page, a cover, a picture of a picture, or a scan too bad to
# read. Putting those words in the index would fill it with rubbish,
# so a page that comes back this thin is not worth keeping.
MIN_CHARS_PER_PAGE = 20

# Rendering at 200 dpi in grey is enough to read 10-point type, and
# much cheaper than 300 dpi in colour.
RENDER_DPI = 200

# A single page render should not take this long. A PDF that makes it
# is malformed, and waiting on it would hold the cores.
RENDER_TIMEOUT_SECONDS = 60


class OcrUnavailable(Exception):
    """The OCR cannot run here: the package or poppler is missing."""


class OcrError(Exception):
    """The OCR ran and failed on this document."""


class OcrEngine:
    """The recognition itself.

    The engine loads on first use, not at import: loading it costs
    memory that a machine without scanned documents has no reason to
    spend.
    """

    def __init__(self, threads: int = DEFAULT_THREADS):
        self.threads = max(1, int(threads))
        self._engine = None
        self._load_error = ""

    @property
    def available(self) -> bool:
        return self._load() is not None

    @property
    def load_error(self) -> str:
        self._load()
        return self._load_error

    def _load(self):
        if self._engine is not None or self._load_error:
            return self._engine
        try:
            from rapidocr_onnxruntime import RapidOCR
        except ImportError as e:
            self._load_error = f"服务端没装 OCR 依赖（rapidocr-onnxruntime）：{e}"
            return None
        try:
            self._engine = RapidOCR(intra_op_num_threads=self.threads)
        except Exception as e:
            self._load_error = f"OCR 模型加载失败：{e}"
            return None
        return self._engine

    def recognize(self, image: bytes) -> str:
        """The text on one page.

        The bytes are a PNG or a JPEG. Anything Pillow can open will
        do.
        """
        engine = self._load()
        if engine is None:
            raise OcrUnavailable(self._load_error)
        try:
            import numpy as np
            from PIL import Image

            with Image.open(io.BytesIO(image)) as img:
                array = np.array(img.convert("RGB"))
        except Exception as e:
            raise OcrError(f"这一页的图打不开：{e}") from e
        try:
            result, _ = engine(array)
        except Exception as e:
            raise OcrError(f"识别失败：{e}") from e
        lines = []
        for item in result or []:
            # Each line is [box, text, score].
            if len(item) >= 2 and item[1]:
                text = str(item[1]).strip()
                if text:
                    lines.append(text)
        return "\n".join(lines)


def _which(name: str) -> Optional[str]:
    return shutil.which(name)


def poppler_missing() -> str:
    """Which of the two programs poppler needs is not there."""
    missing = [n for n in ("pdfimages", "pdftoppm") if not _which(n)]
    if not missing:
        return ""
    return f"服务端没有 poppler（{'、'.join(missing)}），渲染不了 PDF"


def pdf_page_count(path: Path) -> int:
    """How many pages the document has."""
    try:
        from pypdf import PdfReader
    except ImportError:
        return 0
    try:
        return len(PdfReader(str(path)).pages)
    except Exception:
        return 0


def looks_scanned(path: Path) -> bool:
    """Whether the document has no text worth reading.

    The first few pages are enough: a document with text on its first
    pages has a text layer, and a document whose pages are pictures
    has none. Checking three pages keeps this cheap on a book of three
    hundred.
    """
    try:
        from pypdf import PdfReader
    except ImportError:
        return False
    try:
        reader = PdfReader(str(path))
    except Exception:
        return False
    try:
        pages = reader.pages[:3]
        if not pages:
            return False
        for page in pages:
            try:
                text = page.extract_text() or ""
            except Exception:
                continue
            if len(text.strip()) >= MIN_CHARS_PER_PAGE:
                return False
        return True
    except Exception:
        return False


def _run(command: list[str], timeout: int = RENDER_TIMEOUT_SECONDS) -> subprocess.CompletedProcess:
    try:
        return subprocess.run(
            command,
            capture_output=True,
            timeout=timeout,
            check=False,
        )
    except FileNotFoundError as e:
        raise OcrUnavailable(f"缺少程序：{command[0]}") from e
    except subprocess.TimeoutExpired as e:
        raise OcrError(f"{command[0]} 超时了") from e


def _extract_embedded_image(pdf: Path, page_no: int) -> Optional[bytes]:
    """The scan's own picture of the page, if it has one.

    Pulling the JPEG out of the PDF is much faster than rendering the
    page, and it is the picture the scanner produced. Not every scan
    holds one: some store the page as a bilevel image, some hold a
    mask and a colour plane. Those come back as other formats, and
    anything that is not a JPEG or a PNG is converted.
    """
    if not _which("pdfimages"):
        return None
    with tempfile.TemporaryDirectory(prefix="sfm-ocr-") as work:
        prefix = os.path.join(work, "page")
        done = _run(["pdfimages", "-f", str(page_no), "-l", str(page_no), "-png", str(pdf), prefix])
        if done.returncode != 0:
            return None
        produced = sorted(Path(work).glob("page*"))
        for candidate in produced:
            data = candidate.read_bytes()
            if not data:
                continue
            if candidate.suffix.lower() in (".png", ".jpg", ".jpeg"):
                return data
            converted = _to_png(data)
            if converted:
                return converted
    return None


def _to_png(data: bytes) -> Optional[bytes]:
    try:
        from PIL import Image

        with Image.open(io.BytesIO(data)) as img:
            out = io.BytesIO()
            img.convert("L").save(out, format="PNG")
            return out.getvalue()
    except Exception:
        return None


def _render_page(pdf: Path, page_no: int) -> Optional[bytes]:
    """The page, rendered."""
    if not _which("pdftoppm"):
        raise OcrUnavailable(poppler_missing())
    with tempfile.TemporaryDirectory(prefix="sfm-ocr-") as work:
        prefix = os.path.join(work, "page")
        done = _run([
            "pdftoppm", "-r", str(RENDER_DPI), "-gray", "-png",
            "-f", str(page_no), "-l", str(page_no), str(pdf), prefix,
        ])
        if done.returncode != 0:
            return None
        produced = sorted(Path(work).glob("page*"))
        if not produced:
            return None
        return produced[0].read_bytes()


def render_page(pdf: Path, page_no: int) -> bytes:
    """The picture of one page.

    The scan's own picture first, the rendered page second.
    """
    if not pdf.exists():
        raise OcrError(f"文件不存在：{pdf}")
    data = _extract_embedded_image(pdf, page_no)
    if data:
        return data
    data = _render_page(pdf, page_no)
    if not data:
        raise OcrError(f"第 {page_no} 页渲染不出来")
    return data
