#!/usr/bin/env python3
"""检查送去合成的文本：有没有丢词、有没有残留的符号和不该念的段落。

    python check_text.py
"""

from __future__ import annotations

import re
import sys
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build_audio as ba  # noqa: E402
import build_gutenberg as bg  # noqa: E402

BOOKS = [
    ("happy-prince", "pg902"), ("just-so-stories", "pg2781"), ("aesop", "pg11339"),
    ("chinese-fairy-book", "pg29939"), ("chinese-folk-lore-tales", "pg26070"),
    ("wizard-of-oz", "pg55"), ("peter-rabbit", "pg14838"), ("tangled-tale", "pg29042"),
    ("amusements-in-mathematics", "pg16713"), ("pictorial-composition", "pg26638"),
    ("brightest-africa", "pg64675"), ("wildest-africa-1", "pg54922"),
    ("wildest-africa-2", "pg54923"), ("zoopraxography", "pg40215"),
    ("naturalistic-photography", "pg56833"),
]

WORD = re.compile(r"[A-Za-z]+|\d+")
SYMBOL = re.compile(r"[*_#<>=~^|\\$\[\]{}]")


def main() -> None:
    root = Path(__file__).resolve().parent
    grand = Counter()
    for slug, pg in BOOKS:
        raw = bg.gutenberg_body(root / "references" / slug / "raw" / f"{pg}.txt")
        src = root / "references" / slug / "src"
        lost = Counter()
        sym = Counter()
        caps = digits = 0
        total = 0
        for p in sorted(src.glob("*.md")):
            body = p.read_text(encoding="utf-8").split("\n", 1)[1]
            text = ba.md_to_text(bg._protect(body), intro="X.")
            lost.update(Counter(WORD.findall(" ".join(body.split("\n\n")[1:])))
                        - Counter(WORD.findall(text)))
            sym.update(SYMBOL.findall(text))
            for para in text.split("\n\n")[1:]:
                total += 1
                letters = [c for c in para if c.isalpha()]
                if len(para) > 40 and letters and all(c.isupper() for c in letters):
                    caps += 1
                d = sum(c.isdigit() for c in para)
                if d > 0.4 * len(para) and len(para) > 12:
                    digits += 1
        files = sorted(src.glob("*.md"))
        raw_len = len(raw)
        out_len = sum(len(p.read_text(encoding="utf-8")) for p in files)
        print(f"{slug:<28} {len(files):>3} 章 {out_len:>7} 字符 ({out_len / raw_len:5.1%})  "
              f"丢词 {sum(lost.values()):>3}  残留符号 {dict(sym)}  全大写段 {caps}  数字堆 {digits}")
        if lost:
            print("      丢的词:", dict(lost.most_common(8)))
        grand.update(sym)
    print("\n总残留符号:", dict(grand))


if __name__ == "__main__":
    main()
