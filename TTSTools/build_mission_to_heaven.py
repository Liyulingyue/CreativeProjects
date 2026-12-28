#!/usr/bin/env python3
"""把 OCR 出来的《西游记》（A Mission to Heaven, 1913）切成一章一个 Markdown。

章标题是装饰体，OCR 常常认不全，所以分两步：
  1. 从 PDF 自带的文字层里找出每一章从第几页开始（文字层虽然有错字，
     但 "CHAPTER  XX." 这一行总是认得出来的）；
  2. 正文用 OCR 的结果——它比文字层准得多。
"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

ROMAN = {"I": 1, "V": 5, "X": 10, "L": 50, "C": 100, "D": 500, "M": 1000}


def roman(s: str) -> int:
    s = s.upper()
    total = 0
    for i, c in enumerate(s):
        v = ROMAN[c]
        total += -v if i + 1 < len(s) and ROMAN[s[i + 1]] > v else v
    return total


def roman_loose(s: str) -> int | None:
    """认罗马数字，允许 OCR 混进来的杂字符。

    "XLT" 是 XLI（T 被认成了 T），"LXVIIl" 是 LXVIII（小写 l 是 I）。
    """
    s = s.strip()
    if not s:
        return None
    # 小写 l 是 I；T 也当成 I（"XLT" 其实是 XLI）
    s = s.replace("l", "I").replace("T", "I").upper()
    core = "".join(c for c in s if c in ROMAN)
    if not core:
        return None
    return roman(core)
CH_RE = re.compile(r"^\s*CHAPTER\s+([IVXLilT]+)\s*\.?\s*$", re.I)
# 有些页的章号单独一行，"CHAPTER" 后面换行才接罗马数字
CH_SPLIT_RE = re.compile(r"^\s*CHAPTER\s*$", re.I)
# 章号单独一行时的写法，OCR 会把 I 认成 l、T 认成 T
NUM_RE = re.compile(r"^\s*([IVXLilT]+)\s*\.?\s*$")
# 页眉："MISSION TO HEAVEN" 和页码
HEADER_RE = re.compile(r"^\s*MISSION TO HEAV?N\s*$|^\s*\d{1,3}\s*$")


def roman(s: str) -> int:
    s = s.upper()
    total = 0
    for i, c in enumerate(s):
        v = ROMAN[c]
        total += -v if i + 1 < len(s) and ROMAN[s[i + 1]] > v else v
    return total


def smart(s: str) -> str:
    small = {"a", "an", "the", "of", "in", "and", "or", "to", "on", "by", "with", "for"}
    out = []
    for i, w in enumerate(s.split()):
        core = w.strip("\"“”'’.,:;!?()")
        if core.isalpha() and len(core) >= 2 and core.isupper() and core not in ROMAN:
            w = w.replace(core, core.lower(), 1)
        elif core == "A":
            w = w.replace("A", "a", 1)
        out.append(w)
    s = " ".join(out)
    return s[:1].upper() + re.sub(r"(?<=[.!?] )([a-z])(?=[a-z])", lambda m: m.group(1).upper(), s[1:])


def main() -> None:
    root = Path(__file__).resolve().parent
    pdf = root / "references" / "mission-to-heaven" / "raw" / "mission-to-heaven-1913.pdf"
    pages_dir = root / "references" / "mission-to-heaven" / "ocr" / "pages"
    out_dir = root / "references" / "mission-to-heaven" / "src"
    out_dir.mkdir(parents=True, exist_ok=True)

    # 1. 文字层里找每章的起始页
    text = subprocess.run(["pdftotext", "-layout", str(pdf), "-"],
                           capture_output=True, text=True).stdout
    pages = text.split("\f")
    starts: dict[int, int] = {}
    for i, page in enumerate(pages):
        lines = page.split("\n")
        for j, line in enumerate(lines):
            m = CH_RE.match(line)
            if m:
                num = roman_loose(m.group(1))
                if num is None:
                    continue
                # 目录页里的 "CHAPTER C." 之类是误认，靠页码排除
                if num > 95 and i < len(pages) - 40:
                    continue
                starts.setdefault(num, i)
                continue
            # "CHAPTER C."：X 被吞了，实际是 CHAPTER XC
            if re.match(r"^\s*CHAPTER\s+C\s*\.\s*$", line):
                starts.setdefault(90, i)
                continue
            # "CHAPTER" 单独一行，章号在下面几行
            if CH_SPLIT_RE.match(line):
                for k in range(j + 1, min(j + 4, len(lines))):
                    m2 = NUM_RE.match(lines[k])
                    if m2:
                        num = roman_loose(m2.group(1))
                        if num is None:
                            break
                        if num > 95 and i < len(pages) - 40:
                            break
                        starts.setdefault(num, i)
                        break
                    # "CHAPTER C." 其实是 "CHAPTER XC."，X 被 OCR 吞了
                    if re.match(r"^\s*C\s*\.?\s*$", lines[k]):
                        starts.setdefault(90, i)
                        break
    print(f"文字层里认出 {len(starts)} 章的起始页")

    # 2. OCR 的每页文本
    ocr = {}
    for p in sorted(pages_dir.glob("p*.txt")):
        ocr[int(p.stem[1:])] = p.read_text(encoding="utf-8").split("\n")

    order = sorted(starts.items())
    chapters = []
    for k, (num, start) in enumerate(order):
        end = order[k + 1][1] if k + 1 < len(order) else len(ocr)
        body: list[str] = []
        for page in range(start + 1, min(end + 1, max(ocr) + 1)):
            body.extend(ocr.get(page, []))
        chapters.append((num, body))

    for old in out_dir.glob("*.md"):
        old.unlink()
    for num, body in chapters:
        # 去掉页眉页码、章标题行，剩下的合成段落
        lines: list[str] = []
        for l in body:
            s = l.strip()
            if not s:
                continue
            if HEADER_RE.match(s):
                continue
            if s.upper().startswith("CHAPTER ") and CH_RE.match(s):
                continue
            lines.append(s)
        # OCR 是按行识别的，一句话被拆成好几行；把行拼回段落
        paras: list[str] = []
        buf: list[str] = []
        for s in lines:
            if buf and (buf[-1].endswith((".", "?", "!", '."', '?"', '!"'))
                        or s.startswith(('"', "‘", "“"))):
                paras.append(" ".join(buf))
                buf = [s]
            else:
                buf.append(s)
        if buf:
            paras.append(" ".join(buf))
        text = "\n\n".join(paras)
        # 断在行尾的单词："him- self" 要接回去
        text = re.sub(r"(\w)-\s+(\w)", r"\1\2", text)
        # [OUTLINE.] 是原书里"这一章只有提纲"的标记，念出来是噪音
        text = re.sub(r"\[OUTLI\w*\.?\s*\]", "", text, flags=re.I)
        # 残留的星号
        text = re.sub(r"\s*\*+\s*", " ", text)
        name = f"{num:03d}-chapter-{num}.md"
        (out_dir / name).write_text(f"# Chapter {num}\n\n{text}\n", encoding="utf-8")
    print(f"写了 {len(chapters)} 章到 {out_dir}")
    print("章号:", [c[0] for c in chapters])


if __name__ == "__main__":
    main()
