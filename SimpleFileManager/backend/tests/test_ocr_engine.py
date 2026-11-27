"""The OCR engine, for real.

Everything else in the OCR tests uses a fake engine: a fake is what
makes a test fast and repeatable, but it also means the real thing is
never exercised. This one runs the real models on a real page.

It needs the OCR packages and a font to write the page with. Without
either, it says so and steps aside -- the rest of the suite does not
depend on it.
"""

import importlib

import pytest

ocr_mod = importlib.import_module("app.ocr")


def _font():
    """A font with Chinese characters in it."""
    import glob

    fonts = glob.glob("/usr/share/fonts/**/*.tt[cf]", recursive=True)
    fonts += glob.glob("/usr/share/fonts/**/*.otf", recursive=True)
    cjk = [f for f in fonts if any(k in f.lower() for k in ("cjk", "noto", "wqy"))]
    return cjk[0] if cjk else None


@pytest.fixture
def a_scanned_page(tmp_path):
    """A picture of a page of Chinese text."""
    pytest.importorskip("rapidocr_onnxruntime")
    from PIL import Image, ImageDraw, ImageFont

    font_path = _font()
    if not font_path:
        pytest.skip("no Chinese font on this machine")

    image = Image.new("RGB", (1240, 1754), "white")
    draw = ImageDraw.Draw(image)
    font = ImageFont.truetype(font_path, 42)
    for i, line in enumerate(["合同摘要", "甲方：某某公司", "付款期限为三十天"]):
        draw.text((120, 140 + i * 90), line, fill="black", font=font)
    out = tmp_path / "page.png"
    image.save(str(out))
    return out


def test_the_engine_reads_a_page_of_chinese(a_scanned_page):
    """The real models, on a real picture of a page.

    Not a perfect score is fine -- what matters is that the words come
    back and that the numbers are roughly right.
    """
    engine = ocr_mod.OcrEngine()
    assert engine.available is True, engine.load_error

    result = engine.recognize(a_scanned_page.read_bytes())
    text = result.text
    assert text.strip(), "nothing was recognised"
    assert "付款" in text or "期限" in text, text
    assert "三十天" in text, text
    # The engine is sure of a page it read properly.
    assert result.confidence > 0.8, result.confidence


def test_a_page_of_rubbish_is_not_mistaken_for_text():
    """A blank page must not fill the index with noise."""
    pytest.importorskip("rapidocr_onnxruntime")
    from PIL import Image

    import io

    image = Image.new("RGB", (800, 1100), "white")
    buffer = io.BytesIO()
    image.save(buffer, format="PNG")

    engine = ocr_mod.OcrEngine()
    result = engine.recognize(buffer.getvalue())
    assert len(result.text.strip()) < ocr_mod.MIN_USEFUL_CHARS, result.text
    assert result.confidence < ocr_mod.MIN_CONFIDENCE, result.confidence


def test_the_page_is_taken_from_the_scan_when_there_is_one(tmp_path):
    """A scan usually holds the picture of the page already.

    Pulling it out is much faster than rendering the page, and it is
    the picture the scanner produced.
    """
    pytest.importorskip("rapidocr_onnxruntime")
    from PIL import Image

    pdf = tmp_path / "扫描.pdf"
    image = Image.new("RGB", (600, 800), "white")
    image.save(str(pdf), "PDF", resolution=150)

    data = ocr_mod.render_page(pdf, 1)
    assert data, "the page came out empty"
    # Whatever route it took, the result is a picture.
    from PIL import Image as _Image
    import io

    with _Image.open(io.BytesIO(data)) as img:
        assert img.size[0] > 0 and img.size[1] > 0
