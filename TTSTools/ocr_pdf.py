#!/usr/bin/env python3
"""把扫描版 PDF 逐页 OCR 成文本。

用法：
    python ocr_pdf.py <pdf> <输出目录> [--dpi 200] [--first 1] [--last 0]

每一页写一个 txt，最后合成一个 all.txt。
"""

from __future__ import annotations

import argparse
import subprocess
import sys
import tempfile
from pathlib import Path


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("pdf", type=Path)
    ap.add_argument("out", type=Path)
    ap.add_argument("--dpi", type=int, default=200)
    ap.add_argument("--first", type=int, default=1)
    ap.add_argument("--last", type=int, default=0)
    args = ap.parse_args()

    from rapidocr_onnxruntime import RapidOCR  # 导入较慢，放到这里

    out = args.out
    out.mkdir(parents=True, exist_ok=True)
    pages_dir = out / "pages"
    pages_dir.mkdir(exist_ok=True)

    n_pages = int(subprocess.run(
        ["pdfinfo", str(args.pdf)], capture_output=True, text=True
    ).stdout.split("Pages:")[1].split()[0])
    last = args.last or n_pages
    print(f"共 {n_pages} 页，要处理 {args.first}-{last}", flush=True)

    from rapidocr_onnxruntime import RapidOCR

    engine = RapidOCR()
    # 一页一页渲染：一次转一页，识别完立刻处理下一页
    with tempfile.TemporaryDirectory() as tmp:
        for i in range(args.first, last + 1):
            for old in Path(tmp).glob("p-*.png"):
                old.unlink()
            subprocess.run(["pdftoppm", "-r", str(args.dpi), "-png",
                            "-f", str(i), "-l", str(i), "-singlefile",
                            str(args.pdf), f"{tmp}/p"], check=True)
            img = Path(tmp) / "p.png"
            res, _ = engine(str(img))
            text = "\n".join(line[1] for line in (res or []))
            (pages_dir / f"p{i:04d}.txt").write_text(text, encoding="utf-8")
            if i % 10 == 0:
                print(f"  {i}/{last}", flush=True)
    # 合成一个总的
    all_text = []
    for i in range(args.first, last + 1):
        text = (pages_dir / f"p{i:04d}.txt").read_text(encoding="utf-8")
        all_text.append(f"\n\n=== PAGE {i} ===\n{text}")
    (out / "all.txt").write_text("".join(all_text), encoding="utf-8")
    print(f"完成：{out / 'all.txt'}")


if __name__ == "__main__":
    main()
