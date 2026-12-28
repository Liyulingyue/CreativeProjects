#!/usr/bin/env python3
"""找出原文中完全没被成品覆盖的行区间。

做法：原文每一行单独在成品里找一遍（按词比对），
连续若干行都找不到的，就是漏掉的内容。

    python check_gaps.py <原始文件> <章节目录>
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build_audio as ba  # noqa: E402
import build_gutenberg as bg  # noqa: E402

WORD = re.compile(r"[a-z0-9]+")


def words(s: str) -> list[str]:
    return WORD.findall(s.lower())


def main() -> None:
    raw, src = Path(sys.argv[1]), Path(sys.argv[2])
    body = bg.gutenberg_body(raw)
    lines = body.split("\n")

    produced = []
    for p in sorted(src.glob("*.md")):
        md = p.read_text(encoding="utf-8").split("\n", 1)[1]
        produced.append(ba.md_to_text(bg._protect(md)))
    stream = words(" ".join(produced))
    index: dict[str, list[int]] = {}
    for i, w in enumerate(stream):
        index.setdefault(w, []).append(i)

    def present(ws: list[str]) -> bool:
        for s in index.get(ws[0], []):
            if stream[s:s + len(ws)] == ws:
                return True
            win = stream[s:s + len(ws) + 30]
            k = 0
            for w in win:
                if k < len(ws) and w == ws[k]:
                    k += 1
            if k == len(ws):
                return True
        return False

    miss = []
    for i, ln in enumerate(lines):
        ws = words(ln)
        if len(ws) < 5:
            continue
        miss.append((i, not present(ws)))

    # 归并连续缺失的区间
    groups: list[list[int]] = []
    for i, gap in miss:
        if gap:
            if groups and i - groups[-1][1] <= 4:
                groups[-1][1] = i
            else:
                groups.append([i, i])
    total = len(body)
    shown = 0
    for a, b in groups:
        chunk = " ".join(lines[a:b + 1])
        real = [w for w in words(chunk) if len(w) > 3]
        if len(real) < 20:
            continue
        shown += 1
        print(f"\n=== 行 {a}-{b}（原文 {a / len(lines):.1%}-{b / len(lines):.1%}，{len(real)} 个实词）")
        print("   ", " ".join(chunk.split())[:320])
    if not shown:
        print("没有明显缺失的正文段落")


if __name__ == "__main__":
    main()
