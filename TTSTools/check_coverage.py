#!/usr/bin/env python3
"""核对切章后送进合成的文本没有丢正文。

做法：把原文按位置编号，再把成品的所有句子逐句回原文里找。
找不到的句子按它在原文中的位置报出来，好区分"卷首版权页"和"真的丢了正文"。

    python check_coverage.py <书名> <原始文件> <章节目录>
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build_audio as ba  # noqa: E402
import build_gutenberg as bg  # noqa: E402

WORD = re.compile(r"[a-z0-9]+")
# 原文中只对眼睛有意义的东西，不算正文
SKIP = re.compile(
    r"\[(?:Illustration|Picture|Sidenote)\b[^\[\]]*\]"  # 图注、边注
    r"|\[[A-Z0-9]{1,3}\]"  # 脚注编号
    r"|^\s*(?:FOOTNOTES|ILLUSTRATIONS|CONTENTS|INDEX)\s*:?\s*$", re.M)


def words(s: str) -> list[str]:
    return WORD.findall(s.lower())


def main() -> None:
    slug, raw, src = sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3])
    body = bg.gutenberg_body(raw)
    # 句子 -> 原文位置
    cleaned = SKIP.sub(" ", body)
    sentences: list[tuple[int, str]] = []
    pos = 0
    for para in re.split(r"\n\s*\n", cleaned):
        for sent in re.split(r"(?<=[.!?])\s+", para):
            if sent.strip():
                sentences.append((pos, sent))
        pos += len(para)

    produced: list[str] = []
    for p in sorted(src.glob("*.md")):
        md = p.read_text(encoding="utf-8").split("\n", 1)[1]
        produced.append(ba.md_to_text(bg._protect(md)))
    stream = words(" ".join(produced))
    index: dict[str, list[int]] = {}
    for i, w in enumerate(stream):
        index.setdefault(w, []).append(i)

    missing, checked = [], 0
    for pos, sent in sentences:
        ws = words(sent)
        if len(ws) < 12:
            continue
        checked += 1
        if not _found(stream, index, ws):
            missing.append((pos, sent))

    total = len(body)
    print(f"{slug}: 原文 {checked} 句，成品里找不到 {len(missing)} 句（原文 {total} 字符）")
    for pos, sent in missing[:30]:
        print(f"  [{pos / total:6.1%}] {sent[:150]}")
    if len(missing) > 30:
        print(f"  … 还有 {len(missing) - 30} 句")


def _found(stream: list[str], index: dict[str, list[int]], ws: list[str]) -> bool:
    """这一句的词在原文里按顺序出现就算在。

    不要求完全连续：清理时可能插入词（"£12" 改成 "12 pounds"），
    所以允许中间夹几个不相干的词。
    """
    for start in index.get(ws[0], []):
        if stream[start:start + len(ws)] == ws:
            return True
        window = stream[start:start + len(ws) + 30]
        k = 0
        for w in window:
            if k < len(ws) and w == ws[k]:
                k += 1
        if k == len(ws):
            return True
    return False


if __name__ == "__main__":
    main()
