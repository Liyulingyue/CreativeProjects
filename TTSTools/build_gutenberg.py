#!/usr/bin/env python3
"""Project Gutenberg 电子书 -> 分章 MP3。

分两步：

    python build_gutenberg.py split <profile> <输入文件> <章节目录>
    python build_gutenberg.py tts <章节目录> <输出目录> --name <书名> [选项]

split 把 Gutenberg 的全文切成一章一个 Markdown 文件（``NN-标题.md``），tts 把每章
合成一个 MP3，并生成播放列表。合成部分复用 build_audio.py 里的 md_to_text /
chunk_text / synth_chapter，音色、重试、断点续跑的行为和它一致。

每个 profile 对应一本书的切分规则。多数是通用规则加几本书特有的处理，
规则写在文件后面的 GENERIC / TIDY 两张表里。

通用切分 profile（GENERIC）支持的选项：

    heading        标题行的正则（整行匹配）
    title_next     标题写在标题行的下一行
    title_two_lines  章号和标题分成两行，中间还空一行
    title_case     标题转成词首大写
    label          章节标题的模板，可用 {g1} {g2} {title} {n} {part}
    part           分卷标题的正则，{part} 是卷名
    start / stop   正文起止的位置
    front_title    正文之前那一段（序言）的标题
    front_start    序言从哪一行开始
    front_stop     序言到哪一行为止（用来避开目录）
    strip          要整段删掉的正则
    group          每几章合成一章
    keep           只保留第几章
    drop_para      整段不要的（用 tidy_chapters 里的规则）

特有的 profile：

    lang-nights  The Arabian Nights Entertainments（Andrew Lang 选编），Gutenberg #128 纯文本
    flatland     Flatland: A Romance of Many Dimensions（E. A. Abbott），Gutenberg #97 纯文本
    cme-html     Calculus Made Easy（S. P. Thompson），Gutenberg #33283 的 images HTML
    tangled-tale  A Tangled Tale（Lewis Carroll），谜题在前、解答统一在书末
    amusements   Amusements in Mathematics（Henry Dudeney），430 道题和各自的解答
    aesop        Aesop's Fables（G. K. Chesterton 译）
    zoopraxography  Descriptive Zoopraxography（Eadweard Muybridge）
    naturalistic-appendix  Naturalistic Photography 的附录《Science and Art》讲稿
"""

from __future__ import annotations

import argparse
import asyncio
import difflib
import json
import re
import sys
from html import unescape
from html.parser import HTMLParser
from pathlib import Path

# 用 `python -I` 运行时脚本目录不在 sys.path 里，手动加上才能导入 build_audio。
sys.path.insert(0, str(Path(__file__).resolve().parent))
import build_audio as ba  # noqa: E402


# ---------------------------------------------------------------------------
# Gutenberg 文本通用处理
# ---------------------------------------------------------------------------
START_RE = re.compile(r"^\*\*\* START OF (?:THE|THIS) PROJECT GUTENBERG EBOOK[^\n]*$", re.M)
END_RE = re.compile(r"^\*\*\* END OF (?:THE|THIS) PROJECT GUTENBERG EBOOK", re.M)
DROP_LINE_RE = re.compile(r"^\[(?:Illustration|Pg\.?|Page|Footnote)[^\]]*\]$", re.I)


TRANSCRIBER_RE = re.compile(r"^\s*\[?Transcriber[’']?s?\s+[Nn]otes?\b", re.M)


def gutenberg_body(path: Path) -> str:
    """读入全文，只保留 START / END 标记之间的正文。

    书末的 Transcriber's Note 是制作电子书的人写的校勘记录，不属于原书，一并切掉。
    只认位置靠后的那一处：有的书在卷首的说明里也会提到它。
    """
    raw = path.read_text(encoding="utf-8-sig").replace("\r\n", "\n").replace("\r", "\n")
    m = START_RE.search(raw)
    if m:
        raw = raw[m.end():]
    m = END_RE.search(raw)
    if m:
        raw = raw[:m.start()]
    tail = [m for m in TRANSCRIBER_RE.finditer(raw) if m.start() > len(raw) * 0.6]
    if tail:
        raw = raw[:tail[-1].start()]
    return raw


def to_paragraphs(lines: list[str]) -> list[str]:
    """按空行分段，段内的折行合并成一行。"""
    paras: list[str] = []
    buf: list[str] = []
    for ln in lines:
        s = ln.strip()
        if DROP_LINE_RE.match(s):
            continue
        if not s:
            if buf:
                paras.append(" ".join(buf))
                buf = []
        else:
            buf.append(_tidy(s))
    if buf:
        paras.append(" ".join(buf))
    return paras


def _tidy(s: str) -> str:
    """老式排版的清理：反引号其实是引号，[n] 是脚注编号，都不该念出来。"""
    return re.sub(r"\[\d+\]", "", s.replace("`", "'"))


def slugify(title: str) -> str:
    return re.sub(r"[^a-z0-9]+", "-", title.lower()).strip("-")[:40] or "untitled"


def write_chapters(out_dir: Path, chapters: list[tuple[str, list[str]]]) -> None:
    out_dir.mkdir(parents=True, exist_ok=True)
    for old in out_dir.glob("*.md"):
        old.unlink()
    for i, (title, paras) in enumerate(chapters):
        name = f"{i:02d}-{slugify(title)}.md"
        body = "\n\n".join(paras)
        (out_dir / name).write_text(f"# {title}\n\n{body}\n", encoding="utf-8")


# ---------------------------------------------------------------------------
# profile: The Arabian Nights Entertainments (Andrew Lang)
# ---------------------------------------------------------------------------
def _norm_title(s: str) -> str:
    """去掉大小写和标点，只留字母数字，用于比较标题。

    目录和正文的拼写并不总是一致（目录写 Calendar，正文写 Calender），
    完全相等比不上时再按相似度兜底。
    """
    return re.sub(r"\s+", " ", re.sub(r"[^a-z0-9 ]+", " ", s.lower())).strip()


def split_lang_nights(text: str) -> list[tuple[str, list[str]]]:
    """标题就是和目录完全一致的单独一行，按目录顺序在正文里逐个找。"""
    lines = text.split("\n")
    toc_i = lines.index("Contents")
    # 目录里的 "Preface" 带缩进，正文标题顶格写，所以这里不能 strip。
    body_i = next(i for i in range(toc_i + 1, len(lines)) if lines[i] == "Preface")

    titles: list[str] = []
    for ln in lines[toc_i + 1: body_i]:
        s = ln.strip()
        if not s:
            continue
        # 缩进更深且以小写字母开头的是上一条标题折行的后半截。
        if ln.startswith("    ") and s[0].islower() and titles:
            titles[-1] += " " + s
        else:
            titles.append(s)

    # 目录顺序和正文顺序不完全一致（有的故事嵌在另一个故事里讲），
    # 所以每个标题各自在全文里找位置，最后按正文位置排序。
    candidates: list[tuple[int, int, str]] = []
    for i in range(body_i, len(lines)):
        for k in (1, 2, 3):  # 标题可能折成多行
            seg = lines[i:i + k]
            joined = " ".join(x.strip() for x in seg)
            # 标题自成一段：这几行都非空、后面紧跟空行、总长有限。
            if not all(x.strip() for x in seg) or len(joined) > 120:
                continue
            if i + k < len(lines) and lines[i + k].strip():
                continue
            candidates.append((i, i + k, joined))

    marks: list[tuple[str, int, int]] = []
    for t in titles:
        hits = [c for c in candidates if _norm_title(c[2]) == _norm_title(t)]
        if not hits:
            scored = max(((difflib.SequenceMatcher(None, _norm_title(c[2]), _norm_title(t)).ratio(), c)
                          for c in candidates), key=lambda x: x[0], default=(0.0, None))
            if scored[0] < 0.95:
                raise SystemExit(f"正文里找不到标题所在行：{t!r}")
            hits = [scored[1]]
        marks.append((t, hits[0][0], hits[0][1]))
    marks.sort(key=lambda m: m[1])

    chapters = []
    for n, (t, _, heading_end) in enumerate(marks):
        end = marks[n + 1][1] if n + 1 < len(marks) else len(lines)
        chapters.append((t, to_paragraphs(lines[heading_end:end])))
    return chapters


# ---------------------------------------------------------------------------
# profile: Flatland
# ---------------------------------------------------------------------------
SECTION_RE = re.compile(r"^§ (\d+) (.+)$")
PART_RE = re.compile(r"^PART (I{1,3}|IV|V)$")
ROMAN = {"I": "One", "II": "Two", "III": "Three", "IV": "Four", "V": "Five"}


def split_flatland(text: str) -> list[tuple[str, list[str]]]:
    """章节标题形如 ``§ 1 Of the Nature of Flatland``，每部分以 ``PART I`` 开头。"""
    lines = text.split("\n")
    secs: list[tuple[int, int, str, str]] = []
    part_title = ""
    for i, ln in enumerate(lines):
        m = PART_RE.match(ln.strip())
        if m:
            name = next((x.strip() for x in lines[i + 1:i + 6] if x.strip()), "")
            part_title = f"Part {ROMAN.get(m.group(1), m.group(1))}: {name.title()}"
            continue
        m = SECTION_RE.match(ln)
        if m:
            secs.append((i, int(m.group(1)), m.group(2).strip(), part_title))

    chapters = []
    for n, (start, num, title, part_title) in enumerate(secs):
        end = secs[n + 1][0] if n + 1 < len(secs) else len(lines)
        paras = to_paragraphs(lines[start + 1:end])
        # 每部分的第一节先把部分名念出来。
        if n == 0 or secs[n - 1][3] != part_title:
            paras.insert(0, f"{part_title}.")
        chapters.append((f"Section {num}. {title}", paras))
    return chapters


# ---------------------------------------------------------------------------
# profile: Calculus Made Easy (images HTML)
# ---------------------------------------------------------------------------
def speak_math(alt: str) -> str:
    """把公式图片的替代文本（LaTeX 风格）改成读得出来的写法。"""
    s = alt.strip()
    if not s:
        return ""
    if "StartLayout" in s:
        # 多行推导念不出来，用一句话带过。
        return " (derivation omitted.) "
    while True:
        # 先处理最内层的分数，循环到没有嵌套为止。
        new = re.sub(
            r"StartFraction ((?:(?!StartFraction|EndFraction).)+?) Over "
            r"((?:(?!StartFraction|EndFraction).)+?) EndFraction",
            r"(\1) over (\2)", s, count=1,
        )
        if new == s:
            break
        s = new
    s = re.sub(r"RootIndex (\S+) StartRoot (.+?) EndRoot", r"the \1-th root of \2", s)
    s = re.sub(r"StartRoot (.+?) EndRoot", r"the square root of \1", s)
    # 顺序有意义：先处理更具体的写法。
    rules = [
        (r"\bRootIndex\b", "index "),
        (r"\bpound sign\b", "pounds"),
        (r"\bdollar sign\b", "dollars"),
        (r"\bpartial differential\b", "d"),
        (r"\bdifferential\b", "d"),
        (r"\bintegral\b", "the integral of"),
        (r"\bSuperscript ring\b", " degrees"),
        (r"\bSuperscript\s+", "to the power "),
        (r"\bSubscript\s+", "sub "),
        (r"\bupper ([A-Za-z])\b", r"capital \1"),
        # f(x) 念成 "f of x"；函数名必须是单独的一个字母，否则 "equals (x…)" 会被误伤。
        (r"(?<![A-Za-z])([A-Za-z]) left parenthesis ([^()]{1,25}?) right parenthesis", r"\1 of \2"),
        # 其余括号念成 "the quantity …"，保住分组的含义。
        (r"\bleft[- ](?:parenthesis|bracket|brace)\b", " the quantity "),
        (r"\bright[- ](?:parenthesis|bracket|brace)\b", ", "),
        (r"\bd([xy])\b", r"d \1"),  # dx / dy 拆开念，免得读成一个词
        (r"\bplus[- ]or[- ]minus\b", "plus or minus"),
        (r"\bless[- ]than[- ]or[- ]equal\b", "less than or equal to"),
        (r"\bgreater[- ]than[- ]or[- ]equal\b", "greater than or equal to"),
        (r"\bnot[- ]equals?\b", "not equal to"),
        (r"\bless[- ]than\b", "less than"),
        (r"\bgreater[- ]than\b", "greater than"),
        (r"\binfinity\b", "infinity"),
        (r"\bring\b", " degrees"),
        (r"\bperiod\b", "."),
        (r"\bcomma\b", ","),
        (r"\bsemicolon\b", ";"),
        (r"\bcolon\b", ":"),
        (r"\bellipsis\b", "..."),
        (r"\bBaseline\b|\bBlank\b|\bnormal\b", ""),
        # 插图说明里直接写的符号。
        ("²", " squared"), ("³", " cubed"), ("·", " times "), ("×", " times "), ("−", " minus "),
        (r"\s*=\s*", " equals "),
        (r"~(\d)", r"about \1"),
    ]
    for pat, rep in rules:
        s = re.sub(pat, rep, s)
    return " " + re.sub(r"\s+", " ", s).strip() + " "


class _Paragraphs(HTMLParser):
    BLOCK = {"p", "div", "h1", "h2", "h3", "h4", "h5", "h6", "li", "tr", "table",
             "blockquote", "br", "pre", "section", "article", "ul", "ol", "center"}

    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.paras: list[str] = []
        self.buf: list[str] = []

    def handle_starttag(self, tag, attrs):
        if tag in self.BLOCK:
            self.flush()
        if tag == "img":
            self.buf.append(speak_math(unescape(dict(attrs).get("alt") or "")))
        elif tag in ("sup", "sub"):
            self.buf.append(" ")

    def handle_endtag(self, tag):
        if tag in self.BLOCK:
            self.flush()

    def handle_data(self, data):
        self.buf.append(data)

    def flush(self):
        t = re.sub(r"\s+", " ", "".join(self.buf)).strip()
        self.buf = []
        t = re.sub(r"\s*\[Pg \d+\]", "", t)
        t = _tidy(t)
        if t:
            self.paras.append(t)


def split_cme(path: Path) -> list[tuple[str, list[str]]]:
    """公式是图片，只能靠替代文本；章节标题是 ``CHAPTER II.`` 加下一行的标题。"""
    parser = _Paragraphs()
    parser.feed(path.read_text(encoding="utf-8-sig"))
    paras = parser.paras
    start = next(i for i, p in enumerate(paras) if p == "PROLOGUE")
    chapter_re = re.compile(r"^CHAPTER ([IVXL]+)\.$")
    chapters: list[list] = []
    expect_title = False
    for p in paras[start:]:
        if p.startswith(("TABLE OF STANDARD FORMS", "ANSWERS.", "THE FULL PROJECT GUTENBERG")):
            break
        if expect_title:
            chapters[-1][0] = f"Chapter {chapters[-1][0]}. {p.rstrip('.').title()}"
            expect_title = False
            continue
        if p == "PROLOGUE":
            chapters.append(["Prologue", []])
        elif p.startswith("EPILOGUE AND APOLOGUE"):
            chapters.append(["Epilogue and Apologue", []])
        elif (m := chapter_re.match(p)):
            chapters.append([m.group(1), []])
            expect_title = True
        elif chapters:
            chapters[-1][1].append(p)
    return [(t, ps) for t, ps in chapters]


# ---------------------------------------------------------------------------
# profile: Walter Crane《Line and Form》（#25290）/《The Bases of Design》（#47967）
#           Arthur W. Dow《Composition》（#45410）
# ---------------------------------------------------------------------------
_ALL_CAPS = re.compile(r"^[A-Z0-9 ,'’\-—:;&().]+$")
_SMALL_WORDS = {"a", "an", "the", "of", "in", "and", "or", "to", "on", "by", "with", "for"}
# 严格的罗马数字写法，"CIVIL""MILD" 这类碰巧只含 I/V/X/L/C 的单词不算
_ROMAN = re.compile(r"(?=[MDCLXVI])M{0,3}(?:CM|CD|D?C{0,3})(?:XC|XL|L?X{0,3})(?:IX|IV|V?I{0,3})")


def _smart_title(s: str) -> str:
    """全大写的标题转成词首大写，介词和冠词保持小写，罗马数字章号保持大写。"""
    out = []
    for i, w in enumerate(s.title().split()):
        core = w.strip("().,;:")  # "The Eight Immortals (II)" 里罗马数字带着括号
        if _ROMAN.fullmatch(core.upper()):
            out.append(w.replace(core, core.upper(), 1))
        elif i and w.lower() in _SMALL_WORDS:
            out.append(w.lower())
        else:
            out.append(w)
    # title() 会把 "ELEPHANT’S" 的 S 也大写成 "Elephant’S"，这里改回小写。
    return re.sub(r"([’'])S\b", r"\1s", " ".join(out))


def _cut_tail_index(lines: list[str]) -> list[str]:
    """书末的 INDEX 不属于正文，切掉。"""
    for i in range(len(lines) - 1, -1, -1):
        if lines[i].strip() == "INDEX":
            return lines[:i]
    return lines


def _join_wrapped_title(title: str, body: list[str]) -> tuple[str, int]:
    """标题折到了下一行就并进来。返回（标题，正文里要跳过的行数）。

    只在下一行全是的大写、且本行以介词结尾或已经写到行尾时才并，免得把正文里
    紧跟标题的大写小标题误当成标题的一部分。
    """
    k = 0
    while k < len(body) and not body[k].strip():
        k += 1
    while (k < len(body) and _ALL_CAPS.match(body[k].strip())
           and (title.split()[-1].upper() in {"TO", "OF", "IN", "AND", "THE", "ON", "BY", "WITH", "FOR"}
                or len(title) >= 60)):
        title += " " + body[k].strip()
        k += 1
    return title, k


def _lower_dropcaps(paras: list[str]) -> list[str]:
    """段首的装饰性大写首词改回普通大小写（WHEN we … -> When we …）。"""
    out = []
    for p in paras:
        m = re.match(r"^([A-Z]{2,})(\s+)(.*)$", p)
        if m and re.search(r"[a-z]", p):
            p = m.group(1).capitalize() + m.group(2) + m.group(3)
        out.append(p)
    return out


LAF_CHAPTER_RE = re.compile(r"^\s+CHAPTER ([IVXL]+)\s*$")


def split_line_and_form(text: str) -> list[tuple[str, list[str]]]:
    """正文标题居中（带缩进），目录里的顶格写；紧跟标题的缩进段落是本章提要。

    正文段落都顶格，缩进行只可能是页眉短语和图注，直接丢掉。
    """
    text = re.sub(r"\[Illustration[^\]]*\]", "", text, flags=re.S)
    text = text.replace("--", "—").replace("^", "")
    text = text.replace("*", "")  # 脚注星号
    # 插图编号，如 [f018]、[f018, f019]、[fig077a]
    text = re.sub(r"\[(?:fig)?\d+[a-z]?(?:[,\s]+(?:fig)?\d+[a-z]?)*\]", "", text)
    text = text.replace("[", "").replace("]", "")  # 图注被拆散后残留的括号
    lines = _cut_tail_index(text.split("\n"))
    heads = [i for i, ln in enumerate(lines) if LAF_CHAPTER_RE.match(ln)]
    chapters = []
    for n, h in enumerate(heads):
        end = heads[n + 1] if n + 1 < len(heads) else len(lines)
        body = lines[h + 1:end]
        synopsis, k = [], 0
        while k < len(body) and not body[k].strip():
            k += 1
        while k < len(body) and body[k].strip():
            synopsis.append(body[k].strip())
            k += 1
        # 提要的第一个主题就是本章标题。
        topic = re.split(r"—", synopsis[0])[0].strip(" .").replace("_", "") if synopsis else ""
        numeral = LAF_CHAPTER_RE.match(lines[h]).group(1)
        prose = [ln for ln in body[k:] if not ln[:1].isspace()]
        chapters.append((f"Chapter {numeral}. {topic}", to_paragraphs(prose)))
    return chapters


BOD_CHAPTER_RE = re.compile(r"^CHAPTER ([IVXL]+)\.(?:--|—)(.+)$")


def split_bases_of_design(text: str) -> list[tuple[str, list[str]]]:
    """标题形如 ``CHAPTER I.--OF THE ARCHITECTURAL BASIS``，全大写。"""
    text = re.sub(r"\[Illustration[^\]]*\]", "", text, flags=re.S)
    text = text.replace("--", "—")
    # 脚注星号，以及图注被拆散后残留的括号。
    text = text.replace("*", "").replace("[", "").replace("]", "")
    lines = _cut_tail_index(text.split("\n"))
    heads = [i for i, ln in enumerate(lines) if BOD_CHAPTER_RE.match(ln.strip())]
    chapters = []
    for n, h in enumerate(heads):
        end = heads[n + 1] if n + 1 < len(heads) else len(lines)
        m = BOD_CHAPTER_RE.match(lines[h].strip())
        body = lines[h + 1:end]
        title, k = _join_wrapped_title(m.group(2).strip(), body)
        paras = [p for p in _lower_dropcaps(to_paragraphs(body[k:])) if not _is_caption(p)]
        chapters.append((f"Chapter {m.group(1)}. {_smart_title(title)}", paras))
    return chapters


def _is_caption(p: str) -> bool:
    """几乎整段都是大写词的，是没被整段删掉的插图说明，不是正文。"""
    words = re.findall(r"[A-Za-z]+", p)
    if len(p) <= 60 or len(words) <= 3:
        return False
    caps = sum(1 for w in words if w.isupper() and len(w) > 1)
    return caps > 0.6 * len(words)


DOW_HEAD_RE = re.compile(r"^(?:([IVXL]+)\.—(.+)|(I)\. (.+)|(BEGINNINGS|CONCLUSION))\s*$")


def split_composition(text: str) -> list[tuple[str, list[str]]]:
    """标题形如 ``II.—JAPANESE MATERIALS AND BRUSH PRACTICE``，首尾两章只有 BEGINNINGS / CONCLUSION。"""
    text = text.replace("\u2010", "-")
    # 方括号里是图注，可能折成多行；按段落整体去掉。
    text = re.sub(r"(?m)^[ \t]*\[[^\[\]]*\][ \t]*\n", "", text)
    text = re.sub(r"\[[^\[\]]{0,200}\]", "", text)  # 夹在句子里的图注引用（可能折行），如 [No. 31. …]
    lines = text.split("\n")
    # 目录里也有一个 BEGINNINGS，取最后那个（正文里的）。
    start = max(i for i, ln in enumerate(lines) if ln.strip() == "BEGINNINGS")
    heads = [i for i in range(start, len(lines)) if DOW_HEAD_RE.match(lines[i].strip())]
    chapters = []
    for n, h in enumerate(heads):
        end = heads[n + 1] if n + 1 < len(heads) else len(lines)
        m = DOW_HEAD_RE.match(lines[h].strip())
        body = lines[h + 1:end]
        if m.group(1):
            title, k = _join_wrapped_title(m.group(2).strip(), body)
            label = f"Chapter {m.group(1)}. {_smart_title(title)}"
        elif m.group(3):
            label, k = f"Chapter {m.group(3)}. {_smart_title(m.group(4).strip())}", 0
        else:
            label, k = m.group(5).title(), 0
        # 不带方括号、和图注重复的段落以 No. 3 / Plate IV 开头，也去掉。
        paras = [p for p in to_paragraphs(body[k:])
                 if not re.match(r"^(?:No\. \d+|Plate [IVXL]+)\b", p)]
        chapters.append((label, paras))
    return chapters


# ---------------------------------------------------------------------------
# 通用切分：标题格式简单的书，配一组规则就能切
# ---------------------------------------------------------------------------
_CAPS_LINE = re.compile(r"^[A-Z0-9][A-Z0-9 ,'’\-!&.?;:()]*$")
_WORD4 = re.compile(r"[A-Za-z]{4,}")
_ILLUS = r"\[(?:Illustration|Picture|Sidenote)[^\[\]]*\]"  # 插图说明和边注：只对眼睛有意义
_BRACKET_BLOCK = r"\[[^\[\]]{0,2000}\]"  # 方括号里的图注，可能折行，也可能很长
_CAPTION_START = re.compile(r"\[(?:Illustration|Picture|Sidenote)\b")
_PAGE_REF = re.compile(r"\[?p\. ?\d+\]?$")
_ITALIC_LINE = re.compile(r"^\s*_[^_]+_(\])?\s*$")


def _caption_like(s: str) -> bool:
    """这一行是图注还是正文。

    图注的写法无非三种：几乎全大写、摄影师署名（斜体或带 phot.）、以及光一个页码。
    """
    if not s:
        return True
    letters = [c for c in s if c.isalpha()]
    if not letters:
        return True
    if sum(c.isupper() for c in letters) / len(letters) >= 0.6:
        return True
    if re.search(r"phot\.|photograph by", s, re.I):
        return True
    if _ITALIC_LINE.match(s):
        return True
    return bool(_PAGE_REF.match(s))


def _drop_caption_blocks(text: str) -> str:
    """删掉插图说明。

    多数图注是一行 [Illustration: …]，正则就够了；但也有写成好几段的，
    这时要逐行判断图注和正文的分界。
    """
    # 先删掉一行写完的图注和边注
    text = re.sub(r"\[(?:Illustration|Picture|Sidenote)\b[^\[\]]*\]", "", text)
    lines = text.split("\n")
    out: list[str] = []
    i = 0
    while i < len(lines):
        m = _CAPTION_START.search(lines[i])
        if not m:
            out.append(lines[i])
            i += 1
            continue
        out.append(lines[i][:m.start()])  # 图注之前的话留着
        i += 1
        # 图注接着的几行，直到出现正文为止
        while i < len(lines) and _caption_like(lines[i].strip()):
            i += 1
    return "\n".join(out)


def _is_title_line(s: str) -> bool:
    s = s.strip()
    return bool(s) and bool(_CAPS_LINE.match(s)) and any(c.isalpha() for c in s)


def _ranges(spec: str) -> set[int]:
    """'3-10,12' -> {3, …, 10, 12}"""
    out: set[int] = set()
    for part in spec.split(","):
        a, _, b = part.strip().partition("-")
        out.update(range(int(a), int(b or a) + 1))
    return out


def generic_split(text: str, opt: dict) -> list[tuple[str, list[str]]]:
    # 标题规则按整行匹配，否则任何以 I、V、X 开头的句子都会被当成章节标题。
    heading_re = re.compile(opt["heading"]) if opt.get("heading") else None
    if opt.get("drop_captions"):
        text = _drop_caption_blocks(text)
    for pat in opt.get("strip", []):
        text = re.sub(pat, "", text)
    for a, b in opt.get("replace", []):
        text = re.sub(a, b, text)
    lines = text.split("\n")
    # 前言在正文之前：把 front_start 到正文起点之间的部分单独留下来
    front_lines: list[str] = []
    if opt.get("front_title") and opt.get("front_start"):
        frx = re.compile(opt["front_start"])
        fhit = next((i for i, ln in enumerate(lines) if frx.search(ln)), None)
        if fhit is not None:
            body_start = len(lines)
            if opt.get("start"):
                srx = re.compile(opt["start"])
                hits = [i for i, ln in enumerate(lines) if srx.search(ln)]
                if hits:
                    body_start = hits[opt.get("start_occurrence", 1) - 1]
            front_lines = lines[fhit:body_start]
            # 前言里夹着目录，目录不要
            if opt.get("front_stop"):
                # front_stop 可以给多个标记：目录出现在最后一个前言之后
                pats = opt["front_stop"]
                pats = [pats] if isinstance(pats, str) else pats
                ers = [re.compile(x) for x in pats]
                cut = None
                for i, ln in enumerate(front_lines):
                    if any(rx.search(ln) for rx in ers):
                        cut = i
                        break
                if cut is not None:
                    front_lines = front_lines[:cut]
            lines = lines[fhit:]
    if opt.get("start"):
        rx = re.compile(opt["start"])
        hits = [i for i, ln in enumerate(lines) if rx.search(ln)]
        lines = lines[hits[opt.get("start_occurrence", 1) - 1]:] if hits else []
    if opt.get("stop"):
        rx = re.compile(opt["stop"])
        lines = lines[:next((i for i, ln in enumerate(lines) if rx.search(ln)), len(lines))]
    if opt.get("drop_line"):
        rx = re.compile(opt["drop_line"])
        lines = ["" if rx.search(ln) else ln for ln in lines]
    if opt.get("drop_indented"):
        lines = ["" if ln[:1].isspace() else ln for ln in lines]
    part_re = re.compile(opt["part"]) if opt.get("part") else None

    def next_nonblank(i: int):
        return next((k for k in range(i + 1, len(lines)) if lines[k].strip()), None)

    def is_heading(i: int) -> bool:
        if not heading_re.fullmatch(lines[i].strip()):
            return False
        # 目录里的标题行后面紧跟的还是标题行，正文标题后面是正文。
        if opt.get("prose_follow"):
            j = next_nonblank(i)
            if j is not None and heading_re.fullmatch(lines[j].strip()):
                return False
        return True

    def title_after(i: int) -> tuple[str, int]:
        """标题写在下一行：要么全大写，要么独占一行且不像一句话。返回（标题，正文起始行）。

        有的书把章号和标题分成两行、中间还空一行（``I`` / ``The Spell of the Elelescho``），
        这时要往下再找一行，把两行拼起来。
        """
        j = next_nonblank(i)
        if j is None:
            return "", i + 1
        s = lines[j].strip()
        core = s.strip('"“”')  # 有的标题带引号，判断和取名时先去掉
        standalone = (j + 1 >= len(lines) or not lines[j + 1].strip()) and not core.endswith(
            (".", "!", "?", ":", ";"))
        if _is_title_line(core) or standalone:
            # 章号单独一行、标题在再下一行
            if opt.get("title_two_lines") and len(core) <= 4 and core.upper() == core:
                k = next_nonblank(j)
                if k is not None:
                    nxt = lines[k].strip().strip('"“”')
                    if _is_title_line(nxt) or len(nxt.split()) <= 8:
                        return f"{core} {nxt}", k + 1
            return core, j + 1
        return "", i + 1

    def finish(body: list[str]) -> list[str]:
        paras = to_paragraphs(body)
        if opt.get("drop_para"):
            rx = re.compile(opt["drop_para"])
            paras = [p for p in paras if not rx.search(p)]
        if opt.get("drop_diagram"):
            # 用字母和数字摆出来的示意图，没有一个是 4 个字母以上的词。
            paras = [p for p in paras if _WORD4.search(p)]
        return paras

    if opt.get("single_title"):
        chapters = [(opt["single_title"], finish(lines))]
    else:
        part = ""
        raw: list[tuple[str, int, int]] = []  # (标题, 正文起始行, 标题所在行)
        n = 0
        i = 0
        while i < len(lines):
            s = lines[i].strip()
            if part_re and part_re.fullmatch(s):
                title, start = title_after(i) if opt.get("part_title_next") else (s, i + 1)
                part = _smart_title(title.rstrip(".")) + ". " if title else ""
                i = start
                continue
            if is_heading(i):
                m = heading_re.fullmatch(s)
                n += 1
                groups = m.groups() + ("", "")
                title, start = title_after(i) if opt.get("title_next") else (s, i + 1)
                if opt.get("title_case"):
                    title = _smart_title(title.rstrip("."))
                g1 = _smart_title(groups[0].rstrip(".")) if opt.get("title_case") and groups[0] else groups[0]
                g2 = _smart_title(groups[1].rstrip(".")) if opt.get("title_case") else groups[1]
                label = opt.get("label", "{title}").format(
                    g1=g1, g2=g2, h=s, title=title, n=n, part=part).strip()
                raw.append((label, start, i))
            i += 1
        chapters = []
        if raw and opt.get("front_title"):
            front = front_lines if front_lines else lines[:raw[0][2]]
            if not front_lines and opt.get("front_start"):
                rx = re.compile(opt["front_start"])
                hit = next((i for i, ln in enumerate(front) if rx.search(ln)), None)
                if hit is not None:
                    front = front[hit:]
            chapters.append((opt["front_title"], finish(front)))
        for k, (label, a, _) in enumerate(raw):
            b = raw[k + 1][2] if k + 1 < len(raw) else len(lines)
            chapters.append((label, finish(lines[a:b])))

    size = opt.get("group")
    if size:
        grouped = []
        for k in range(0, len(chapters), size):
            chunk = chapters[k:k + size]
            label = opt.get("group_label", "{title}").format(a=k + 1, b=k + len(chunk), title=chunk[0][0])
            grouped.append((label, [p for _, ps in chunk for p in ps]))
        chapters = grouped
    if opt.get("keep"):
        keep = _ranges(opt["keep"])
        chapters = [c for k, c in enumerate(chapters, 1) if k in keep]
    if opt.get("min_chars"):
        chapters = [(t, ps) for t, ps in chapters if sum(map(len, ps)) >= opt["min_chars"]]
    if opt.get("split_equal") and len(chapters) == 1:
        paras = chapters[0][1]
        size = -(-len(paras) // opt["split_equal"])
        chapters = [(f"{chapters[0][0]}, part {k + 1} of {opt['split_equal']}", paras[k * size:(k + 1) * size])
                    for k in range(opt["split_equal"])]
    return chapters


# ---------------------------------------------------------------------------
# profile: A Tangled Tale（#29042）—— 谜题在前面，解答统一放在书末
# ---------------------------------------------------------------------------
TT_KNOT_RE = re.compile(r"^KNOT ([IVXL]+)\.$")
TT_ANSWER_RE = re.compile(r"^ANSWERS TO KNOT ([IVXL]+)\.$")


def split_tangled_tale(text: str) -> list[tuple[str, list[str]]]:
    text = text.replace("--", "—")
    lines = text.split("\n")
    knots = [(i, m.group(1)) for i, ln in enumerate(lines) if (m := TT_KNOT_RE.match(ln.strip()))]
    answers = {m.group(1): i for i, ln in enumerate(lines) if (m := TT_ANSWER_RE.match(ln.strip()))}
    chapters = []
    for n, (i, num) in enumerate(knots):
        end = knots[n + 1][0] if n + 1 < len(knots) else answers.get("I", len(lines))
        body = lines[i + 1:end]
        title_line = next((ln.strip() for ln in body if ln.strip()), "")
        title = _smart_title(title_line.rstrip(".")) if title_line else num
        if num in answers:
            a = answers[num]
            later = [v for v in answers.values() if v > a]
            a_end = min(later) if later else len(lines)
            # 把这一章的解答接在谜题后面，听的时候不用翻到书末。
            body = body + ["", f"Answers to Knot {num}."] + lines[a + 1:a_end]
        chapters.append((f"Knot {num}. {title}", to_paragraphs(body)))
    # 最后一章的解答后面是出版社的广告页，从 [TURN OVER. 起都不要。
    paras = chapters[-1][1]
    cut = next((k for k, p in enumerate(paras) if p.startswith("[TURN OVER")), len(paras))
    chapters[-1] = (chapters[-1][0], paras[:cut])
    # 卷首的题词和前言
    front = []
    try:
        start = next(i for i, ln in enumerate(lines) if ln.strip() == "To My Pupil.")
    except StopIteration:
        start = None
    if start is not None:
        try:
            end = next(i for i, ln in enumerate(lines) if ln.strip() == "CONTENTS.")
        except StopIteration:
            end = None
        if end is not None:
            front = to_paragraphs(lines[start:end])
    if front:
        chapters.insert(0, ("To My Pupil. Preface", front))
    return tidy_chapters(chapters, TIDY["tangled-tale"])


# ---------------------------------------------------------------------------
# profile: Amusements in Mathematics（#16713）—— 题目和解答各按编号排
# ---------------------------------------------------------------------------
AM_HEAD_RE = re.compile(r"^(\d+)\.?\s*(?:--|—)\s*(.+)$")  # 题号后是破折号，标题有的带句号有的不带
AM_DIAGRAM = re.compile(r"[|+*=]")


def _am_head(line: str) -> re.Match | None:
    """认出题目标题行。

    题目区里 "7--4, 8--5, which means…" 这类算式也会撞上同样的写法，
    但真正的标题都是全大写，用这一点区分。
    """
    m = AM_HEAD_RE.match(line.strip())
    if not m:
        return None
    letters = [c for c in m.group(2) if c.isalpha()]
    if not letters or sum(c.isupper() for c in letters) / len(letters) < 0.7:
        return None
    return m


def _looks_like_diagram(p: str) -> bool:
    """用字符摆出来的示意图，念出来只有噪音。

    两种样子：几乎没有小写字母又夹着 | + * = 这些符号；
    或者是用竖线搭起来的表格（整段没有句号收尾）。
    """
    letters = [c for c in p if c.isalpha()]
    if not letters:
        return True
    if "|" in p and not re.search(r"[.!?][\"'”’)]?\s*$", p):
        return True
    lower = sum(c.islower() for c in letters) / len(letters)
    return lower < 0.1 and bool(AM_DIAGRAM.search(p))


def _amusements_sections(lines: list[str]) -> list[tuple[int, str]]:
    """从目录里读出分节：[(层级, 名称)]，层级 1 是大节，2 是小节。"""
    try:
        start = next(i for i, ln in enumerate(lines) if ln.strip() == "CONTENTS")
    except StopIteration:
        return []
    sections = []
    for ln in lines[start + 1:start + 60]:
        if not ln.strip():
            continue
        m = re.match(r"^(\s+)(.+?)\s+(\d+|[ivxl]+)\s*$", ln)
        if not m:
            break
        indent = len(m.group(1))
        name = m.group(2).strip()
        if name.upper() in {"SOLUTIONS", "INDEX"}:
            break
        if name.upper() == "PREFACE":
            continue
        sections.append((1 if indent <= 4 else 2, name))
    return sections


def split_amusements(text: str, per_chapter: int = 12) -> list[tuple[str, list[str]]]:
    """全收：题目按编号，解答按同样的编号排在题目后面。

    题目区和解答区的标题写法一样（``1.--A POST-OFFICE PERPLEXITY.``），
    所以第二次出现 1 号题就是解答区的开头。
    """
    text = _drop_caption_blocks(text).replace("--", "—")
    lines = text.split("\n")
    heads = [(i, int(m.group(1)), m.group(2)) for i, ln in enumerate(lines)
             if (m := _am_head(ln))]
    first = next(k for k, h in enumerate(heads) if h[1] == 1)
    second = next(k for k, h in enumerate(heads) if h[1] == 1 and k > first)
    head_at = {i for i, _, _ in heads}

    def body_of(k: int) -> list[str]:
        i = heads[k][0]
        end = heads[k + 1][0] if k + 1 < len(heads) else len(lines)
        return lines[i + 1:end]

    # 目录里的分节名，用来判断正文里哪一行是节标题
    known = {name.upper() for _, name in _amusements_sections(lines)}

    def is_section(s: str) -> bool:
        core = s.strip().rstrip(".").upper()
        return bool(core) and core in known and len(core) > 4

    def clean(body: list[str]) -> list[str]:
        # 用字母和数字摆出来的示意图没有 4 个字母以上的词
        out = []
        for p in to_paragraphs(body):
            if not _WORD4.search(p) or _looks_like_diagram(p):
                continue
            if is_section(p):
                continue
            out.append(p)
        return out

    # 题目区：按节标题把内容分堆。一遍扫描，分清"题目正文""节标题""节里的引文散文"。
    items: list[tuple[str, object]] = []  # ("prose", (节名, 正文)) 或 ("puzzle", (号, 标题, 正文, 节名))
    section = ""
    region = lines[heads[first][0]:heads[second][0]]
    region_start = heads[first][0]
    bounds: list[int] = []  # 题目正文与散文段的边界（相对 region）
    events: list[tuple[int, str, object]] = []  # (位置, "head"/"section", 数据)
    for idx, ln in enumerate(region):
        s = ln.strip()
        if (hm := _am_head(s)):
            events.append((idx, "head", hm))
        elif is_section(s):
            events.append((idx, "section", s.rstrip(".").title()))
    # 每个题目正文到下一个"题目标题或节标题"为止；其余是散文
    prose_parts: list[tuple[int, int, str]] = []  # (起, 止, 节名)
    for n, (idx, kind, data) in enumerate(events):
        end = events[n + 1][0] if n + 1 < len(events) else len(region)
        if kind == "section":
            section = data
            if idx > 0:
                prose_parts.append((idx, end, section))
        else:
            items.append(("puzzle", (int(data.group(1)), data.group(2),
                                      clean(region[idx + 1:end]), section)))
    for start, end, sec in prose_parts:
        body = clean(region[start:end])
        if body:
            items.append(("prose", (sec, body)))

    answers = {num: clean(body_of(k)) for k, (_, num, _) in enumerate(heads) if k >= second}

    # 组章：同一节里每 per_chapter 道题一章
    chapters: list[tuple[str, list[str]]] = []
    cur_label = ""
    cur: list[str] = []
    count = 0
    first_num = 0
    for kind, val in items:
        if kind == "prose":
            sec, ps = val
            if ps:
                chapters.append((sec or "Miscellaneous", ps))
            continue
        num, title, body, sec = val
        if not cur:
            cur_label = sec or "Puzzles"
            cur = []
            count = 0
            first_num = num
        title = title.strip().rstrip(".,")
        cur.append(f"Puzzle {num}. {_smart_title(title)}.")
        cur.extend(body)
        if num in answers:
            cur.append("Answer.")
            cur.extend(answers[num])
        count += 1
        if count % per_chapter == 0:
            chapters.append((f"{cur_label}. Puzzles {first_num} to {num}", cur))
            cur = []
    if cur:
        chapters.append((f"{cur_label}. Puzzles {first_num} to {num}", cur))

    preface_start = next(i for i, ln in enumerate(lines) if ln.strip() == "PREFACE")
    chapters.insert(0, ("Preface", clean(lines[preface_start + 1:heads[first][0]])))
    # 卷首的题诗和币值说明，都是有内容价值的
    front = clean(lines[:preface_start])
    front = [p for p in front if not p.startswith("AMUSEMENTS IN MATHEMATICS")]
    if front:
        chapters.insert(0, ("Note on the Currency", front))
    return tidy_chapters(chapters, TIDY["amusements"])


# ---------------------------------------------------------------------------
# profile: Æsop's Fables（#11339）—— 目录和正文标题写法相同，要绕开目录
# ---------------------------------------------------------------------------
def split_aesop(text: str) -> list[tuple[str, list[str]]]:
    body = generic_split(text, dict(
        heading=r"[A-ZÆ][A-Z ,'’\-]+$", prose_follow=True, title_case=True,
        group=10, group_label="Fables {a} to {b}",
        start=r"^THE FOX AND THE GRAPES$", start_occurrence=3,
        drop_line=r"^=.*=$", replace=[[r"--", "—"]]))
    lines = text.split("\n")
    intro = next(i for i, ln in enumerate(lines) if ln.strip() == "INTRODUCTION")
    toc = next(i for i, ln in enumerate(lines) if i > intro and ln.strip() == "THE FOX AND THE GRAPES")
    return tidy_chapters([("Introduction", to_paragraphs(lines[intro + 1:toc]))] + body)


# ---------------------------------------------------------------------------
# profile: Descriptive Zoopraxography（#40215）—— Muybridge 讲动物运动摄影的小册子
# ---------------------------------------------------------------------------
def split_zoopraxography(text: str) -> list[tuple[str, list[str]]]:
    """正文只有四部分：序、缘起、器材与方法、步法。

    再往后是讲演简介、报纸好评和图版订阅广告，都不要。
    """
    text = re.sub(_ILLUS, "", text).replace("--", "—")
    lines = text.split("\n")

    def find(pred, start: int = 0) -> int:
        return next(i for i in range(start, len(lines)) if pred(lines[i].strip()))

    preface = find(lambda s: s == "PREFACE.")
    intro = find(lambda s: s == "INTRODUCTION.")
    apparatus = find(lambda s: s == "STUDIO, APPARATUS, AND METHOD OF WORKING.")
    gaits = find(lambda s: s.startswith("We will now resume the subject proper"))
    end = find(lambda s: s.startswith("The figures in the series of circles"), gaits)
    parts = [
        ("Preface", preface, intro),
        ("Introduction. How the Investigation Began", intro, apparatus),
        ("Studio, Apparatus, and Method of Working", apparatus, gaits),
        ("The Gaits of the Horse", gaits, end),
    ]
    return tidy_chapters([(title, to_paragraphs(lines[a + 1:b])) for title, a, b in parts])


# ---------------------------------------------------------------------------
# 送去合成之前的段落清理
#
# 老书排版里有很多只对眼睛有意义的东西：首字下沉（段首的 "HIGH above the city"）、
# 用下划线标的斜体（_Answer._）、方括号里的脚注标记、星号分隔线、全大写的图注。
# 念出来要么是噪音，要么会被当成缩写字母拼读。
# ---------------------------------------------------------------------------
_SEPARATOR = re.compile(r"^[\s*·•_=~—–-]+$")
# 老书的斜体标记全是下划线，删掉即可；_Fitch_burg 这种断字也会因此接回 Fitchburg
_UNDERSCORE = re.compile(r"_")
_FOOTNOTE_MARK = re.compile(r"\[[A-Z0-9]{1,3}\]")  # 脚注编号，念出来只是数字
_DROPCAP = re.compile(r"^[“\"‘']?([A-Z]{2,})(?=[,;:!?]*\s+[“\"‘']*[a-z])")
_FUNCTION_WORD = re.compile(
    r"\b(the|and|of|is|to|in|that|it|for|has|have|was|were|who|which|with|as|by|be|this|not|are|"
    r"or|his|her|at|on|but|from|they|all|if|one|you|we|he|she|so|no|when|there|their|what|into|"
    r"than|then|will|would|been|can|may|must|do|does|did|said|i)\b", re.I)
_EXPO_BRACE = re.compile(r"\^\{([^{}]*)\}")
_ECHO_PREFIX = re.compile(r"^(?:Chapter|Knot) [IVXL]+\. ")


def _exponent(m: re.Match) -> str:
    """x^{2} 念成 "x squared"，x^{3} 念成 "x cubed"，其余念成 "x to the power of n"。"""
    n = m.group(1)
    if n == "2":
        return " squared"
    if n == "3":
        return " cubed"
    return f" to the power of {n}"


def _norm_text(s: str) -> str:
    return re.sub(r"[^a-z0-9]", "", s.lower())


def _is_separator(p: str) -> bool:
    return len(p.strip()) >= 3 and bool(_SEPARATOR.match(p))


def _is_caps_para(p: str) -> bool:
    letters = [c for c in p if c.isalpha()]
    return len(p.split()) >= 2 and len(letters) >= 4 and sum(c.isupper() for c in letters) >= 0.9 * len(letters)


def _unshout(p: str) -> str:
    """全大写的一段恢复大小写：短的是标题，按标题写；长的是图注或名单，按句子写。"""
    if len(p.split()) <= 6:
        return _smart_title(p)
    words = []
    for w in p.split():
        core = w.strip("\"“”‘’'(),;:!?")
        # 缩写的首字母（E. W.）、罗马数字和单个的 I / O 保持大写
        if core.isalpha() and len(core) >= 2 and core.isupper() and not _ROMAN.fullmatch(core):
            w = w.replace(core, core.lower(), 1)
        elif core == "A":
            w = w.replace("A", "a", 1)
        words.append(w)
    s = " ".join(words)
    # 句首字母大写；后面只跟一个点的不是句首，是缩写
    s = s[:1].upper() + re.sub(r"(?<=[.!?] )([a-z])(?=[a-z])", lambda m: m.group(1).upper(), s[1:])
    return re.sub(r"(?<=[.!?] )a(?=\W)", "A", s)


def _fix_dropcaps(p: str, vocab: set[str]) -> str:
    """首字下沉：段首那个词被排成了全大写，其实是书里别处也出现的普通词。"""
    m = _DROPCAP.match(p)
    if m and not _ROMAN.fullmatch(m.group(1)) and m.group(1).lower() in vocab:
        return m.group(1)[0] + m.group(1)[1:].lower() + p[m.end():]
    return p


def _looks_like_prose(p: str) -> bool:
    letters = [c for c in p if c.isalpha()]
    return (len(_FUNCTION_WORD.findall(p)) >= 2
            or (len(p.split()) >= 12 and letters and sum(c.islower() for c in letters) >= 0.3 * len(letters)))


def _is_name_list(p: str) -> bool:
    """《A Tangled Tale》的 CLASS LIST 是一串人名：几乎每个词都首字母大写。"""
    words = re.findall(r"[A-Za-z][A-Za-z'’.-]*", p)
    if not words:
        return False
    upper = sum(1 for w in words if w[0].isupper())
    return upper / len(words) >= 0.6 and len(_FUNCTION_WORD.findall(p)) <= 4


def _drop_class_lists(paras: list[str]) -> list[str]:
    """《A Tangled Tale》每章解答末尾按等第列出答对读者的姓名，念出来只是一串人名。"""
    out, in_list = [], False
    for p in paras:
        if _norm_text(p).startswith("classlist"):
            in_list = True
            continue
        if in_list:
            if _is_separator(p):
                in_list = False
                continue
            if _is_name_list(p):
                continue
            if not _looks_like_prose(p):
                continue
            in_list = False
        out.append(p)
    return out


def tidy_chapters(chapters: list[tuple[str, list[str]]], opt: dict | None = None) -> list[tuple[str, list[str]]]:
    """每章的段落列表过一遍清理。opt 是这本书特有的规则：

    replace      [(正则, 替换)]，先于通用清理执行，用来处理还带着原始标记的写法（1,000_l._）
    drop_para    [正则]，整段丢掉（re.search），比如示意图
    class_lists  丢掉解答部分的 CLASS LIST
    drop_between (起, 止)，把两段之间的内容整段丢掉，比如出版社的广告
    """
    opt = opt or {}
    replace = [(re.compile(a), b) for a, b in opt.get("replace", [])]
    drop = [re.compile(a) for a in opt.get("drop_para", [])]
    between = opt.get("drop_between")
    vocab = set(re.findall(r"\b[a-z][a-z’']+\b", "\n".join(p for _, ps in chapters for p in ps)))
    out = []
    for title, paras in chapters:
        ps = []
        for p in paras:
            for rx, repl in replace:
                p = rx.sub(repl, p)
            p = _EXPO_BRACE.sub(_exponent, p)
            p = _UNDERSCORE.sub("", p)
            p = _FOOTNOTE_MARK.sub("", p)
            p = re.sub(r"\s+", " ", p.replace("[", "").replace("]", "")).strip()
            if not p or any(rx.search(p) for rx in drop):
                continue
            ps.append(p)
        if between:
            start_rx, end_rx = (re.compile(b) for b in between)
            cut = [k for k, p in enumerate(ps) if start_rx.search(p)]
            if cut:
                k = cut[0]
                stop = next((j for j in range(k + 1, len(ps)) if end_rx.search(ps[j])), len(ps))
                ps = ps[:k] + ps[stop:]
        echo = _norm_text(_ECHO_PREFIX.sub("", title))
        while ps and _norm_text(ps[0]) == echo:
            ps.pop(0)  # 标题已经念过，正文开头重复的标题行不再念
        if opt.get("class_lists"):
            ps = _drop_class_lists(ps)
        ps = [_unshout(p) if _is_caps_para(p) else _fix_dropcaps(p, vocab) for p in ps if not _is_separator(p)]
        out.append((title, ps))
    return out


def _tt_money(m: re.Match) -> str:
    """1,000_l._ / 1_s._ 2_d._：l. s. d. 是拉丁文的镑、先令、便士。"""
    n, unit = m.group(1), m.group(2)
    if unit == "d":
        return f"{n} pence" if n != "1" else "1 penny"
    word = "pound" if unit == "l" else "shilling"
    return f"{n} {word}" if n == "1" else f"{n} {word}s"


def _dollars(m: re.Match) -> str:
    n = m.group(1)
    s = f"{n} dollar" + ("" if n == "1" else "s")
    return s + (f" and {m.group(2)} cents" if m.group(2) else "")


# 送去合成前每本书额外的清理，键和 GENERIC / SPLITTERS 里的一致
TIDY: dict[str, dict] = {
    "tangled-tale": dict(
        replace=[
            (r"\[\*\*\s*sqrt\]", " the square root of "),
            (r"\[\*\*\s*therefore\]", " therefore "),
            (r"\[\s*×\s*(\d+)\s*\]", r" multiplied by \1"),
            (r"(\d[\d,]*)_([lsd])\._", _tt_money),
        ],
        # 家谱图、oughts and crosses 的记号表这类用字符摆出来的示意图
        drop_para=[r"\|", r"^[()ox ]+$"],
        class_lists=True),
    "amusements": dict(
        replace=[
            # 表格里的同上符号："  9  "  351 "  3159" 是说 9 × 351 = 3159
            (r"(\d+) +\" +(\d+) +\" +(\d+)", r"\1 multiplied by \2 equals \3"),
            # 幂：2^n 念成 "2 to the power of n"
            (r"(?<=[0-9a-zA-Z])\^(\(?[0-9n]+[+\-]?[0-9]*\)?)", r" to the power of \1"),
            (r"[{}]", " "),
            # 旧币制：£12, 18s. 11d. / 6s. 6d. / 4½d.
            (r"£(\d+),(\d+)s\.(?:\s*(\d+)d\.)?",
             lambda m: f"{m[1]} pounds, {m[2]} shillings" + (f" and {m[3]} pence" if m[3] else "")),
            (r"£(\d+)",
             lambda m: f"{m[1]} pound" + ("" if m[1] == "1" else "s")),
            (r"(\d+)s\.\s*(\d+)d\.",
             lambda m: f"{m[1]} shilling" + ("" if m[1] == "1" else "s") + f" and {m[2]} pence"),
            # 年份后面的 s 不是先令（1900s.）
            (r"(?<!\d)(\d{4})s\.", r"\1s"),
            (r"(\d+)s\.",
             lambda m: f"{m[1]} shilling" + ("" if m[1] == "1" else "s")),
            (r"(\d+)([½¾¼])d\.", r"\1\2 pence"),
            (r"(\d+)d\.",
             lambda m: f"{m[1]} pence" if m[1] != "1" else "1 penny"),
            # 书里说幂用 ^ 表示，这里改成念得出来的说法
            (r"Exponents are represented in this text by \^.*", "Exponents are written as a number with a caret after it."),
            # 记号表：一行行用字符摆出来的棋盘
            (r"(?m)^[+*=]+$", ""),
        ],
        drop_para=[r"^[+*=]+$"]),
    "brightest-africa": dict(
        replace=[(r"\$(\d+)(?:\.(\d{2}))?", _dollars)],
        # 引文的版权声明
        drop_para=[r"^Reprinted through (the )?courtesy"]),
    # 卷末有出版社的广告和参考文献表
    "wildest-africa": dict(
        replace=[(r"=(\d[^=]*?)=", r"\1")],
        drop_para=[r"^=+|=+$"],
        drop_between=(r"^(?:LONDON: HUTCHINSON|Some Exceptional Reviews|FOOTNOTES:)", r"^FOOTNOTES:")),
}


# ---------------------------------------------------------------------------
# profile: Naturalistic Photography 的附录——《Science and Art》讲稿
# ---------------------------------------------------------------------------
def split_naturalistic_appendix(text: str) -> list[tuple[str, list[str]]]:
    """讲稿分三节，每节单独一章；后面的书评广告和索引都不要。"""
    text = _drop_caption_blocks(text).replace("--", "—")
    lines = text.split("\n")
    try:
        start = next(i for i, ln in enumerate(lines) if ln.strip() == "SCIENCE AND ART.")
    except StopIteration:
        return []
    end = next((i for i in range(start, len(lines))
                if lines[i].strip() == "INDEX" or lines[i].strip().startswith("“_If any one wants to convert")),
               len(lines))
    body = lines[start:end]
    # 讲稿里的节标题是单独一行罗马数字（第一节没有标题，直接接开场白）
    marks = [i for i, ln in enumerate(body) if re.fullmatch(r"\s*[IVX]+\.\s*", ln)]
    chapters = []
    head = body[:marks[0]] if marks else body
    if head:
        chapters.append(("Science and Art", to_paragraphs(head)))
    for k, i in enumerate(marks):
        j = marks[k + 1] if k + 1 < len(marks) else len(body)
        label = body[i].strip().rstrip(".")
        chapters.append((f"Science and Art. {label}", to_paragraphs(body[i + 1:j])))
    return tidy_chapters(chapters, TIDY.get("naturalistic-appendix", {}))


# ---------------------------------------------------------------------------
# 每本书的规则
# ---------------------------------------------------------------------------
_DASH = [[r"--", "—"]]
GENERIC: dict[str, dict] = {
    "happy-prince": dict(
        heading=r"(The Happy Prince|The Nightingale and the Rose|The Selfish Giant|The Devoted Friend|"
                r"The Remarkable Rocket)\.",
        label="{g1}", strip=[_ILLUS], stop=r"^Printed by BALLANTYNE", replace=_DASH),
    "just-so-stories": dict(
        heading=r"[A-Z][A-Z ,'’\-!]+", prose_follow=True, title_case=True,
        start=r"^HOW THE WHALE GOT HIS THROAT$", replace=_DASH),
    "chinese-fairy-book": dict(
        heading=r"[IVXL]+", title_next=True, title_case=True, label="{title}", strip=[_ILLUS],
        front_title="Preface", front_start=r"^PREFACE\s*$",
        front_stop=r"^CONTENTS\s*$", start=r"^NURSERY FAIRY TALES$"),

    "chinese-folk-lore-tales": dict(
        heading=r"[IVXL]+", title_next=True, title_case=True, start=r"^I$", strip=[_ILLUS], replace=_DASH),
    "wizard-of-oz": dict(
        heading=r"Chapter ([IVXL]+)", title_next=True, label="Chapter {g1}. {title}",
        front_title="Introduction", start=r"^Introduction$", strip=[_ILLUS]),
    "peter-rabbit": dict(
        single_title="The Tale of Peter Rabbit",
        start=r"Once upon a time there were four little Rabbits", stop=r"THE END", strip=[_ILLUS]),
    # 这本书的方括号里全是图版说明（画名和作者），正文里已经讲过同样的道理
    "pictorial-composition": dict(
        heading=r"CHAPTER ([IVXL]+) - (.+)", title_case=True, label="Chapter {g1}. {g2}",
        front_title="Preface", front_start=r"^PREFACE\s*$",
        front_stop=r"^CONTENTS\s*$",
        start=r"^CHAPTER I - INTRODUCTORY$",
        strip=[_BRACKET_BLOCK], replace=_DASH + [[r"\*", ""]]),
    # 方括号里除了插图说明，还有作者引用时补的字句，后者的文字要留着，只去掉括号
    "brightest-africa": dict(
        heading=r"CHAPTER ([IVXL]+)", title_next=True, title_case=True, label="Chapter {g1}. {title}",
        front_title="Foreword by Theodore Roosevelt", front_start=r"^I have written this Foreword",
        front_stop=r"^CONTENTS\s*$", start=r"^CHAPTER I$",
        strip=[_ILLUS], drop_line=r"^FOOTNOTE:\s*$", replace=_DASH),
    # 两卷的章号连着排：第一卷 I–VII，第二卷 VIII–XVI，所以从正文里第一个独立的罗马数字行开始。
    "wildest-africa": dict(
        heading=r"([IVXL]+)", title_next=True, title_two_lines=True, label="Chapter {g1}. {title}",
        front_title="Preface", front_start=r"^I never dreamed that my book",
        front_stop=r"^Contents of Vol[.]",
        start=r"^[IVXL]+$", strip=[_ILLUS],
        drop_line=r"^.*\[p\. \d+\]\s*$",  # 图版标题后面跟的页码
        replace=_DASH),
    # 第二卷讲的是 1890 年的暗房技术，只留结论一章；引言、第一卷（艺术原则）和第三卷（绘画艺术）全要。
    "naturalistic-photography": dict(
        heading=r"(CHAPTER [IVXL]+)\.", title_next=True, title_case=True,
        part=r"BOOK [IVXL]+\.", part_title_next=True, label="{part}{g1}. {title}",
        front_title="Introduction", start=r"^\s*INTRODUCTION\.\s*$", start_occurrence=2,
        stop=r"^\s*APPENDIX",
        strip=[_ILLUS],  # 每段旁边都有一条 [Sidenote: …] 边注
        replace=_DASH + [[r"(?m)^=+$", ""], [r"==", ""], [r"(?<!\d)=(?!\d)", ""], [r"\^", ""]]),
    # 附录 II 是一篇完整的讲稿《Science and Art》，值得单独收进来
    "naturalistic-appendix": dict(
        heading=r"(SCIENCE AND ART)\.", title_next=True, title_case=True,
        label="{g1}", start=r"^\s*SCIENCE AND ART\.\s*$", start_occurrence=1,
        strip=[_ILLUS],
        replace=_DASH + [[r"(?m)^=+$", ""], [r"==", ""], [r"(?<!\d)=(?!\d)", ""], [r"\^", ""]]),
}

def _generic(name: str, opt: dict):
    def run(p: Path) -> list[tuple[str, list[str]]]:
        return tidy_chapters(generic_split(gutenberg_body(p), opt), TIDY.get(name, {}))
    return run


SPLITTERS = {
    "lang-nights": lambda p: split_lang_nights(gutenberg_body(p)),
    "flatland": lambda p: split_flatland(gutenberg_body(p)),
    "cme-html": split_cme,
    "crane-laf": lambda p: split_line_and_form(gutenberg_body(p)),
    "crane-bod": lambda p: split_bases_of_design(gutenberg_body(p)),
    "dow-composition": lambda p: split_composition(gutenberg_body(p)),
    "tangled-tale": lambda p: split_tangled_tale(gutenberg_body(p)),
    "amusements": lambda p: split_amusements(gutenberg_body(p)),
    "aesop": lambda p: split_aesop(gutenberg_body(p)),
    "zoopraxography": lambda p: split_zoopraxography(gutenberg_body(p)),
    **{name: _generic(name, opt) for name, opt in GENERIC.items()},
    # 放在最后，覆盖 GENERIC 里同名的那条
    "naturalistic-appendix": lambda p: split_naturalistic_appendix(gutenberg_body(p)),
}


# ---------------------------------------------------------------------------
# 合成
# ---------------------------------------------------------------------------
def _protect(md: str) -> str:
    """行首的 "1. " 是书里的编号，md_to_text 会把它当成 Markdown 列表符号删掉。

    加一个反斜杠它就不认了，而 _clean_prose 最后一步会把反斜杠去掉。
    """
    return re.sub(r"(?m)^(\d+)\.", r"\1\\.", md)


async def tts(args: argparse.Namespace) -> None:
    src, out = Path(args.src), Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    files = sorted(p for p in src.glob("*.md"))
    if args.only:
        files = [p for p in files if any(p.name.startswith(o) for o in args.only)]
    if not files:
        raise SystemExit(f"{src} 里没有章节文件")

    manifest = []
    failed: list[str] = []
    for i, p in enumerate(files, 1):
        title = ba.title_from_md(p)
        # 第一章先把书名念出来。
        intro = f"{args.book_title} {title}." if i == 1 and args.book_title else f"{title}."
        md = p.read_text(encoding="utf-8")
        # 标题已经由 intro 念过，章节文件里的标题行要去掉，否则会念两遍。
        body = md.split("\n", 1)[1] if md.startswith("#") else md
        text = ba.md_to_text(_protect(body), intro=intro)
        chunks = ba.chunk_text(text)
        mp3 = out / (p.stem + ".mp3")
        if args.dry_run:
            print(f"{p.name:<52} {len(text):>7} 字符  {len(chunks):>3} 块")
            continue
        if mp3.exists() and not args.force:
            print(f"[{i}/{len(files)}] {p.name:<44} 已存在，跳过")
            manifest.append({"file": p.name, "title": title, "out": mp3.name, "skipped": True})
            continue
        # 单章失败不中断整本：记下来，最后再报，重跑时只会补没生成的章节。
        try:
            secs, info = await ba.synth_chapter(chunks, lambda _: args.voice, mp3, force_voice=args.voice)
        except Exception as e:  # noqa: BLE001
            failed.append(p.name)
            print(f"[{i}/{len(files)}] {p.name:<44} 合成失败：{e}", file=sys.stderr)
            continue
        manifest.append({
            "file": p.name, "title": title, "out": mp3.name, "chars": len(text),
            "chunks": len(chunks), "seconds_est": round(secs), "chunk_voices": info,
        })
        print(f"[{i}/{len(files)}] {p.name:<44} {len(text):>6} 字符 / {len(chunks):>2} 块 / 约 {secs / 60:5.1f} 分钟")
        await asyncio.sleep(ba.INTER_CHAPTER_SLEEP)

    if args.dry_run:
        return
    meta_dir = out.parent / "meta"
    meta_dir.mkdir(exist_ok=True)
    (meta_dir / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2), encoding="utf-8")
    by_name = {m["file"]: m for m in manifest}
    playlist = out.parent / f"{args.name}.m3u"
    lines = ["#EXTM3U"]
    for p in files:
        m = by_name.get(p.name)
        if m:
            lines.append(f"#EXTINF:-1,{m['title']}")
            lines.append(f"audio/{m['out']}")
    playlist.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"\n播放列表：{playlist}")
    if failed:
        print(f"有 {len(failed)} 章合成失败：{', '.join(failed)}", file=sys.stderr)
        sys.exit(1)


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)

    sp = sub.add_parser("split", help="全文 -> 分章 Markdown")
    sp.add_argument("profile", choices=sorted(SPLITTERS))
    sp.add_argument("input", type=Path)
    sp.add_argument("src", type=Path)

    tp = sub.add_parser("tts", help="分章 Markdown -> MP3")
    tp.add_argument("src", type=Path)
    tp.add_argument("out", type=Path)
    tp.add_argument("--name", required=True, help="播放列表文件名（不含 .m3u）")
    tp.add_argument("--book-title", default="", help="第一章开头念的书名")
    tp.add_argument("--voice", default=ba.VOICE_EN)
    tp.add_argument("--only", nargs="*", default=[], help="只处理文件名以这些前缀开头的章节")
    tp.add_argument("--force", action="store_true", help="重新合成已存在的章节")
    tp.add_argument("--dry-run", action="store_true", help="只统计，不合成")

    args = ap.parse_args()
    if args.cmd == "split":
        chapters = SPLITTERS[args.profile](args.input)
        write_chapters(args.src, chapters)
        for i, (t, ps) in enumerate(chapters):
            print(f"{i:02d}  {sum(len(x) for x in ps):>7} 字符  {len(ps):>3} 段  {t}")
        print(f"\n共 {len(chapters)} 章，写在 {args.src}")
    else:
        asyncio.run(tts(args))


if __name__ == "__main__":
    main()
