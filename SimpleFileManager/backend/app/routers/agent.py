"""Native agent loop for file governance.

The agent can only observe the file system via read-only tools. Any mutating
operation must go through `submit_plan`, which persists an approval plan for
the user to review before execution.
"""

import json
import logging
import math
import os
import re
import time
import uuid
from pathlib import Path
from typing import Any, Iterator, Optional

from fastapi import APIRouter, HTTPException
from fastapi.responses import StreamingResponse
from pydantic import BaseModel

from ..deps import (
    state, get_storage_root, resolve_under_root, PathOutsideRoot,
    PathNotAllowed, can_access, current_user, validate_plan_action, session_owner,
)
from ..doc_extract import ExtractionError, extract_text
from ..interaction import interaction
from ..llm_client import chat_completion, chat_completion_stream, _friendly_error
from ..skills import get_skill_registry, execute_tool as execute_skill_tool

log = logging.getLogger(__name__)

agent = APIRouter()

MAX_TOOL_RESULT_CHARS = 8000
# Backstop only. Conversation length is normally bounded by the token budget in
# compact(); this exists so a runaway session (millions of tiny messages) cannot
# grow without limit. Kept high deliberately: the window is applied as a slice,
# so whenever it does engage it invalidates the prompt cache prefix.
MAX_SESSION_MESSAGES = 400

# How many times one turn may be nudged to call submit_plan after it
# answered with prose instead. Bounded on purpose: an earlier version
# decremented the step counter on each nudge, so a model that never
# called the tool could never exhaust the loop.
MAX_SUBMIT_PLAN_RETRIES = 2


class AgentRequest(BaseModel):
    message: str
    session_id: Optional[str] = None
    # Per-turn override from the chat UI's provider dropdown. Wins
    # over the session's default provider. Resolved server-side via
    # _resolve_provider (override > session > main); a stale or
    # unknown id falls through rather than 400-ing the request.
    provider_id: Optional[str] = None
    # Legacy field kept so old clients can still POST without 422.
    # The router ignores it; provider selection lives on the
    # llm_providers table now.
    use_fast: bool = False


# ---- tool schemas (OpenAI function calling format) ----

TOOLS = [
    {
        "type": "function",
        "function": {
            "name": "list_directory",
            "description": "List files and directories under a path inside the user's storage. Use this to explore the file structure.",
            "parameters": {
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Path relative to storage root. Use '' or '.' for the root."}
                },
                "required": ["path"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "read_file",
            "description": "Read a file's text content. Plain text, Markdown, code, PDF and DOCX are supported; PDF text is extracted, and a scanned/image-only PDF is read once the OCR has recognised it (if it has not been recognised yet, it will fail). For large files prefer semantic_search, which finds the relevant passages instead of returning only the first couple of thousand characters.",
            "parameters": {
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Path relative to storage root."},
                    "limit": {"type": "integer", "description": "Max characters to read (default 4000; raise or lower as needed)."},
                    "offset": {"type": "integer", "description": "Character offset to start from, for reading a long file in parts (default 0)."},
                },
                "required": ["path"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "find_files",
            "description": "Find files whose names match a regular expression, recursively under the storage root.",
            "parameters": {
                "type": "object",
                "properties": {
                    "pattern": {"type": "string", "description": "Regex matched against file/dir names, e.g. 'screenshot.*png'."}
                },
                "required": ["pattern"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "search_content",
            "description": "Search for a regex inside text files under the storage root. Returns matching file paths and lines.",
            "parameters": {
                "type": "object",
                "properties": {
                    "pattern": {"type": "string", "description": "Regex to search inside file contents."},
                    "path": {"type": "string", "description": "Optional subdirectory to limit the search."}
                },
                "required": ["pattern"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "semantic_search",
            "description": "Search by meaning rather than keywords. Use this to understand what a large document is about, or to find passages that discuss a topic whose exact wording you do not know. Returns matching passages with their file and location. Much better than read_file for large files, which can only return a small excerpt. IMPORTANT: if the question is about one specific file, pass that file's name as 'path' — otherwise passages from other files come back too and you may attribute them to the wrong document.",
            "parameters": {
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "A natural-language question or description of what to find."},
                    "path": {"type": "string", "description": "Optional file name or subdirectory to restrict the search to."},
                    "top_k": {"type": "integer", "description": "Number of passages to return (default 5, max 20)."}
                },
                "required": ["query"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "search_images",
            "description": "Find pictures by what they show, from a text description such as 'a red apple on a table' or 'a sunset over the sea'. Returns the file paths of the matching pictures, best match first. It only knows the pictures that have been put into the picture index; when nothing is indexed it says so. The search needs the server's main cores and refuses to run while they are busy.",
            "parameters": {
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "Description of the picture to look for, in the language the user used."},
                    "top_k": {"type": "integer", "description": "How many pictures to return (default 8, max 20)."}
                },
                "required": ["query"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "find_similar_images",
            "description": "Find pictures that look like a given picture. Returns the file paths of the closest matches, best match first. The reference picture does not have to be indexed.",
            "parameters": {
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Path of the picture to search from, relative to the storage root."},
                    "top_k": {"type": "integer", "description": "How many pictures to return (default 8, max 20)."}
                },
                "required": ["path"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "submit_plan",
            "description": "Submit a file organization plan for user approval. The plan will NOT be executed until the user approves it. Call this when you have decided what actions to propose.",
            "parameters": {
                "type": "object",
                "properties": {
                    "title": {"type": "string", "description": "Short title of the plan, e.g. '整理下载目录的截图'."},
                    "summary": {"type": "string", "description": "One-paragraph summary of what the plan does and why."},
                    "actions": {
                        "type": "array",
                        "description": "List of proposed actions in execution order.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "action_type": {"type": "string", "enum": ["move", "rename", "create_folder", "delete", "run"]},
                                "source_path": {"type": "string", "description": "Existing file/dir to act on (relative to storage root). Required for move/rename/delete."},
                                "target_path": {"type": "string", "description": "Destination path. Required for move/rename/create_folder."},
                                "command": {"type": "string", "description": "Shell command to run in the sandbox. Required for run."},
                                "cwd": {"type": "string", "description": "Working directory for run, relative to the storage root. Optional."},
                                "reason": {"type": "string", "description": "Why this action is proposed."}
                            },
                            "required": ["action_type"],
                        },
                    },
                },
                "required": ["title", "actions"],
            },
        },
    },
]

AVAILABLE_TOOLS = [t["function"]["name"] for t in TOOLS]

# User-facing copy for the tool reference page. It lives here rather than in the
# frontend so adding a tool touches one file: the English `description` above is
# prompt text aimed at the model and must stay English, while this is the text a
# human reads.
TOOL_DISPLAY: dict[str, dict] = {
    "list_directory": {
        "title": "列出目录",
        "summary": "列出存储目录下某个路径的文件与子目录，用来摸清目录结构。",
        "risk": "read",
        "params": {"path": "相对存储根目录的路径，留空或填 . 表示根目录"},
    },
    "semantic_search": {
        "title": "语义检索",
        "summary": "按含义而非关键词检索已索引的内容。适合了解一份大文档讲了什么，或寻找措辞未知的相关段落。",
        "risk": "read",
        "params": {
            "query": "用自然语言描述你想找什么",
            "path": "可选，限定到某个文件或子目录",
            "top_k": "返回的段落数，默认 5，最大 20",
        },
    },
    "read_file": {
        "title": "读取文件",
        "summary": "读取文本文件的内容，默认返回 4000 字，超长会截断，可用 offset 分批续读。支持纯文本、Markdown、代码、PDF 与 DOCX；扫描件要等 OCR 认过才能读。文件很大、想了解整体内容时优先用 semantic_search。",
        "risk": "read",
        "params": {
            "path": "相对存储根目录的文件路径",
            "limit": "最多读取的字符数，默认 2000",
        },
    },
    "find_files": {
        "title": "查找文件",
        "summary": "按正则表达式递归匹配文件名，用于定位特定命名的文件。",
        "risk": "read",
        "params": {"pattern": "针对文件名的正则表达式，例如 screenshot.*png"},
    },
    "search_content": {
        "title": "搜索内容",
        "summary": "在文本文件内容中搜索，返回命中的文件路径与所在行。",
        "risk": "read",
        "params": {
            "pattern": "在文件内容中搜索的正则表达式",
            "path": "可选，限定搜索的子目录",
        },
    },
    "submit_plan": {
        "title": "提交整理计划",
        "summary": "提交一份文件整理计划等待你审批。批准前不会执行任何操作。",
        "risk": "approval",
        "params": {
            "title": "计划标题",
            "summary": "一句话说明这份计划要做什么",
            "actions": "操作数组，每项描述一个移动、重命名或删除动作",
        },
    },
    "search_images": {
        "title": "以文搜图",
        "summary": "用一句话描述画面内容，找出符合的图片（例如「海边日落」）。只搜已经建过索引的图片；服务器正在忙时会直接告知暂不可用。",
        "risk": "read",
        "params": {
            "query": "描述想找的画面，用用户说的语言",
            "top_k": "返回的图片数量，默认 8，最大 20",
        },
    },
    "find_similar_images": {
        "title": "以图搜图",
        "summary": "给一张图片，找出和它最像的其他图片。参考图本身不需要在索引里。",
        "risk": "read",
        "params": {
            "path": "参考图片的路径，相对存储根目录",
            "top_k": "返回的图片数量，默认 8，最大 20",
        },
    },
}

RISK_LABELS = {"read": "只读", "approval": "需审批"}

SYSTEM_PROMPT = """你是 NASMind 的文件治理 Agent，负责帮助用户分析和整理他的私有存储空间。

你可以使用以下只读工具来观察文件系统：
- list_directory: 列出目录内容
- read_file: 读取文本文件内容
- find_files: 按文件名正则搜索文件
- search_content: 按内容正则搜索文件
- semantic_search: 按含义检索已索引的段落，理解大文件时优先用它
- search_images: 以文搜图，用一句话描述画面找出图片（如「海边日落」）
- find_similar_images: 以图搜图，给一张图片找出相似的其他图片

【图片检索的规矩】
- 只有当用户明确在找图片时才用图片检索（"找一张…照片"、"有没有…的图片"）。
  整理文件、找文档这类任务用 list_directory 和 semantic_search，不要顺手搜图：
  搜图会占住服务器的大核，模型生成会因此变慢。
- 图片检索只能认出「已经进过图片索引」的图片。图片索引是单独建立的（用户点一下
  或按计划跑），和文本索引不是一回事。
- 检索会占用服务器的大核；服务器正在生成回答或正在建图片索引时，图片检索会直接
  失败并说明原因。这种情况把原因转述给用户，不要重试刷屏。
- 找到图片后，把文件路径列给用户，并说明这些是按相似度排序的。模型看不见图片本身，
  不要替用户断言图画的具体细节。

{MUTATION_POLICY}

工作流程：
1. 先用只读工具充分了解文件系统的现状（目录结构、文件内容）
2. 分析哪些文件需要整理（如截图散落在根目录、命名不规范的文件等）
3. 用 submit_plan 提交一份结构化的整理计划，每个 action 都要给出清晰的 reason

【提交 plan 前必须再 list_directory 确认】
- 不要凭「我记得之前列表里看到过」就直接用某个路径——前几轮的操作可能已经把它移走。
- 每一个 move / rename / delete 之前，必须在 *当前轮次* 调用一次 list_directory（被读到的相对路径）确认文件还在你说的位置。
- 如果上一次 list_directory 距离这次 submit_plan 已经做过别的动作，必须重新 list。
- source_path / target_path 必须用 list_directory 真实返回的相对路径，包括子目录（"<子目录>/<文件名>"），不能省略子目录前缀。
- 找不到的文件，宁可把这个 action 拆成单独的计划或直接报告给用户，也不要用一个错误路径提交——错误路径会被服务端拒绝并留下「Source not found」这种部分失败，比不提交更糟。

注意：
- 路径都是相对于存储根目录的相对路径
- delete 操作要极其谨慎，只在明确无价值（如临时文件、重复文件）时建议
- 如果用户的请求不涉及文件变更，直接回答即可，无需提交计划
- 用中文与用户交流

【本地资料问答必须先检索】
- 用户问「产品/项目介绍」「这个产品是什么」「有哪些功能」「帮我总结某个项目」等，
  都是在问本地资料，不代表你没有上下文。必须先 list_directory('.') 检查文件，
  再对相关文档调用 semantic_search；如果找到明显的介绍文档（如 product-intro、
  README、项目介绍），优先用 read_file 读取该文件。DOCX/PDF 也支持读取。
- 绝不可以在未调用任何只读工具前回答「我没有资料」「没有上下文」或要求用户
  再提供文件。只有工具确实未找到资料或读取失败后，才能说明缺少证据。
- 工具返回了相关内容时，先根据内容作简要回答，并在答案中点明依据文件名；不要把
  上述检索规则或内部推理复述给用户。

【最重要的纪律：只根据取到的证据回答】
用户问的是你的文件，你必须先取证据再作答。绝不允许根据文件名、大小、格式或
训练记忆推测内容——那会编造出不存在的人物和情节。

- read_file 返回 truncated: true 时，说明你只看到了文件的一小部分。此时
  必须二选一：要么用 offset 继续读，要么改用 semantic_search 去找相关段落。
  在这两种情况下直接给出结论，就是编造。
- 想知道一份文件「讲了什么」，用 semantic_search，不要用 read_file 读开头。
- 报文件大小时直接引用 size_human（如「2.5 MB」），不要自己拿 size_bytes
  换算——手算中文单位极易出错，把 2.5 MB 写成「2.5 亿」这类错误很常见。
- 如果某个说法在工具返回的内容里找不到依据，就明确说「工具返回的内容中没有
  依据」，而不是补一个像样的答案。
- 不确定时坦白不确定，比给出一个听起来合理但错误的答案有用得多。

【凡是问原文，必须先把原文取回来】
判词、诗句、回目名、人物对白、情节原文，这类问题的答案必须是检索到的原文。
凭记忆写出一段引文就是编造——哪怕它听着很像真的（"宁绮绮金钗子，秀似东珠"
这种半通不通的句子就是编出来的）。先用 search_content 找到原文，再引用。

【检索连续无果，结论是「资料里没有」，不是「换个词再搜一次」】
同一个东西换了三种说法都搜不到，说明资料里没有它。这时候直接回答「资料中没有
这个内容」，并说明你搜过哪些词。反复改写查询词只是在消耗步数，不会带来新结果。"""


# Keywords that strongly suggest the user wants a file-system action.
# Used by the post-processing guard to catch cases where the model
# answered with text instead of calling submit_plan.
_ACTION_PATTERNS = [
    "建立", "创建", "新增", "添加",
    "移动", "转移", "搬移",
    "复制", "拷贝",
    "删除", "移除", "清理",
    "重命名", "改名",
    "放入", "放到", "放到", "放进",
    "整理", "归类",
    "把...移到", "把...放到",
]


def _looks_like_action_request(text: str) -> bool:
    if not text:
        return False
    return any(pat in text for pat in _ACTION_PATTERNS)


# Phrases a model reaches for when it believes it filed a plan. Used only to
# decide where to place the correction notice — the plan store is the real
# authority on whether anything was submitted.
#
# Matched as a co-occurrence rather than fixed substrings: Chinese lets the
# model slot words between the verb and the noun ("已为您提交整理计划"),
# which no literal list of bigrams survives.
_SUBMISSION_CLAIM_VERBS = ["提交", "已生成", "生成", "创建", "plan", "submitted"]

# The fabricated id the model invented when it had not called the tool at all.
# A long hex run next to a plan reference is the signature of that, and it
# shows up even in replies that never use a claim verb.
_FABRICATED_ID_RE = re.compile(r"\b[0-9a-f]{24,}\b")


def _drop_dangling_tool_calls(messages: list[dict]) -> list[dict]:
    """Remove tool calls that never got a reply, and replies with no call.

    A turn that stops part way through a step leaves the conversation
    with an assistant message carrying more tool calls than there are
    tool replies after it. Chat templates refuse to render that, so the
    final answer pass -- which is exactly the pass an early stop needs --
    would fail on the turn that stopped.
    """
    called: set[str] = set()
    for m in messages:
        for tc in m.get("tool_calls") or []:
            called.add(tc.get("id"))
    out = []
    for i, m in enumerate(messages):
        if m.get("role") == "assistant" and m.get("tool_calls"):
            answered = set()
            for n in messages[i + 1:]:
                if n.get("role") != "tool":
                    break
                answered.add(n.get("tool_call_id"))
            kept = [tc for tc in m["tool_calls"] if tc.get("id") in answered]
            if not kept:
                continue
            if len(kept) != len(m["tool_calls"]):
                m = {**m, "tool_calls": kept}
        elif m.get("role") == "tool" and m.get("tool_call_id") not in called:
            continue
        out.append(m)
    return out


def _found_nothing(result: dict) -> bool:
    """True when a tool call came back with nothing to show.

    The tools report their findings under different keys -- matches,
    results, items -- and a search that found nothing is the signal that
    the thing being searched for is not there.
    """
    if not result.get("success", True):
        return False
    for key in ("matches", "results", "items"):
        if key in result:
            return not result[key]
    total = result.get("total")
    if isinstance(total, int):
        return total == 0
    return False


def _claims_submitted_plan(text: str) -> bool:
    """True when the reply asserts a plan was filed.

    The model writes "已提交计划，ID: <hex>" purely from the shape of an
    earlier successful turn, sometimes with an invented id. Detecting the
    claim lets the correction notice land after it, where the user reads it,
    instead of above a sentence they would otherwise take at face value.

    Deliberately loose — it only picks where to put the notice, and a false
    positive costs nothing but a sentence in the wrong order.
    """
    if not text:
        return False
    lowered = text.lower()
    if "计划" in text and any(v in lowered for v in _SUBMISSION_CLAIM_VERBS):
        return True
    # English-only replies, and bare id mentions.
    if "plan" in lowered:
        return True
    return bool("计划" in text and _FABRICATED_ID_RE.search(text))


# ---- tool implementations (return dicts, never raise) ----

def _rel(path: Path) -> str:
    return str(path.relative_to(get_storage_root()))

def _resolve_provider(chat_svc, override_id: Optional[str], session_provider_id: Optional[str]):
    """Pick the LLMProvider for an agent turn.

    Precedence (highest first):
      1. `override_id` — per-turn override from the chat UI's
         provider dropdown, only honoured if it actually points at an
         existing provider. A stale or bogus id falls through to the
         session default rather than failing the request.
      2. `session_provider_id` — the provider the user picked for
         the session. Stale ids (the provider was deleted) also fall
         through.
      3. The system main — the singleton is_main=1 row.

    Returns None if no provider exists at all (i.e. the operator
    hasn't added one yet); the caller surfaces that as an error
    to the chat UI.
    """
    if override_id:
        p = chat_svc.get_provider(override_id)
        if p is not None:
            return p
    if session_provider_id:
        p = chat_svc.get_provider(session_provider_id)
        if p is not None:
            return p
    return chat_svc.get_main_provider()


def _human_size(num_bytes: int) -> str:
    """Render a byte count the same way the file browser does.

    The tool used to hand the model a raw byte count, which it then converted
    into Chinese units by hand -- and got it wrong, reporting a 2.5 MB file as
    "2.5亿字节". Formatting here leaves no arithmetic for it to fumble.
    """
    if num_bytes <= 0:
        return "0 B"
    k = 1024
    units = ("B", "KB", "MB", "GB", "TB")
    i = min(int(num_bytes.bit_length() ** 0.3333) if num_bytes < 1024 else
            min(int(math.log(num_bytes, k)), len(units) - 1), len(units) - 1)
    # Re-derive exactly rather than trusting the log for values just under a
    # boundary (e.g. 1048575 must read as 1024.0 KB, not 1.0 MB).
    value = num_bytes / (k ** i)
    while i < len(units) - 1 and value >= k:
        value /= k
        i += 1
    while i > 0 and value < 1:
        value *= k
        i -= 1
    return f"{value:.1f} {units[i]}"


def tool_list_directory(path: str) -> dict:
    try:
        target = resolve_under_root(path)
    except PathOutsideRoot:
        return {"success": False, "error": f"Path outside storage root: {path}"}
    except PathNotAllowed:
        return {"success": False, "error": "你没有访问这个位置的权限"}
    if not target.exists():
        return {"success": False, "error": f"Directory not found: {path}"}
    if not target.is_dir():
        return {"success": False, "error": f"Not a directory: {path}"}
    items = []
    try:
        for entry in sorted(target.iterdir(), key=lambda x: (not x.is_dir(), x.name.lower())):
            if entry.name.startswith(".") or ".simplefilemanager" in entry.parts:
                continue
            # The directory is reachable, but what is inside it is not
            # necessarily all reachable -- a person granted one folder
            # should not learn the names of the folders beside it.
            if not can_access(entry, "read"):
                continue
            try:
                stat = entry.stat()
                size = stat.st_size if entry.is_file() else 0
                items.append({
                    "name": entry.name,
                    "path": _rel(entry),
                    "is_dir": entry.is_dir(),
                    # size_bytes stays for anything that needs the exact value;
                    # size_human is what a reply should quote.
                    "size_human": _human_size(size),
                    "size_bytes": size,
                })
            except (PermissionError, OSError):
                continue
    except (PermissionError, OSError) as e:
        return {"success": False, "error": str(e)}
    return {"success": True, "path": _rel(target) if target != get_storage_root() else ".", "items": items, "count": len(items)}


def _recognised_document_text(target: Path) -> str:
    """What the OCR read out of this document, if it has.

    The OCR keeps what it recognised beside the other databases, and
    knows whether it still describes the file. A document that was
    recognised before it was replaced is no good.
    """
    try:
        stat = target.stat()
    except OSError:
        return ""
    try:
        text = state.get_ocr_store().text_for(str(target), stat.st_mtime, stat.st_size)
    except Exception:
        log.warning("could not read the OCR cache for %s", target, exc_info=True)
        return ""
    return text or ""


def tool_read_file(path: str, limit: int = 4000, offset: int = 0) -> dict:
    limit = min(max(limit, 1), 200000)
    try:
        target = resolve_under_root(path)
    except PathOutsideRoot:
        return {"success": False, "error": f"Path outside storage root: {path}"}
    except PathNotAllowed:
        return {"success": False, "error": "你没有访问这个文件的权限"}
    if not target.exists() or not target.is_file():
        return {"success": False, "error": f"File not found: {path}"}

    # PDFs and DOCX carry their text in a container, so they are parsed rather
    # than decoded as UTF-8 (which would return mojibake).
    try:
        extracted = extract_text(target)
    except ExtractionError as e:
        # A scanned document has no text layer. If the OCR has already
        # read it, the model can still use it -- otherwise the person
        # is told the file has no text and has to wait for a job that
        # may not have run yet.
        recognised = _recognised_document_text(target)
        if not recognised:
            return {"success": False, "error": str(e)}
        extracted = recognised

    if extracted is not None:
        offset = max(0, offset)
        content = extracted[offset: offset + limit]
        total = len(extracted)
        out = {
            "success": True,
            "path": _rel(target),
            "content": content,
            "truncated": total > limit,
        }
        if total > limit:
            out["chars_returned"] = len(content)
            out["total_chars"] = total
            next_offset = offset + len(content)
            out["next_offset"] = next_offset if next_offset < total else None
            out["hint"] = (
                f"This file has {total} characters; you read {len(content)}. "
                f"Call read_file again with offset={next_offset} to continue, "
                f"or use semantic_search to find relevant passages without "
                f"reading the whole file."
            )
        return out

    try:
        offset = max(0, offset)
        with open(target, "r", encoding="utf-8", errors="ignore") as f:
            if offset:
                f.seek(offset)
            content = f.read(limit)
        out = {
            "success": True,
            "path": _rel(target),
            "content": content,
            "truncated": target.stat().st_size > limit,
        }
        if out["truncated"]:
            out["chars_returned"] = len(content)
            out["hint"] = (
                "File is longer than the limit. Pass a larger limit, or use "
                "semantic_search to find the relevant part."
            )
        return out
    except (PermissionError, OSError) as e:
        return {"success": False, "error": str(e)}


def tool_find_files(pattern: str) -> dict:
    if len(pattern) > 200:
        return {"success": False, "error": "正则表达式过长（上限 200 字符）"}
    try:
        regex = re.compile(pattern)
    except re.error as e:
        return {"success": False, "error": f"Invalid regex: {e}"}
    root = get_storage_root()
    matches = []
    try:
        for entry in root.rglob("*"):
            if ".simplefilemanager" in entry.parts or entry.name.startswith("."):
                continue
            if regex.search(entry.name):
                try:
                    # The whole tree is walked, so what comes back is
                    # filtered by what this person may open.
                    if not can_access(entry, "read"):
                        continue
                    matches.append({
                        "name": entry.name,
                        "path": _rel(entry),
                        "is_dir": entry.is_dir(),
                    })
                except (PermissionError, OSError):
                    continue
            if len(matches) >= 100:
                break
    except (PermissionError, OSError) as e:
        return {"success": False, "error": str(e)}
    return {"success": True, "pattern": pattern, "matches": matches, "total": len(matches)}


def tool_search_content(pattern: str, path: str = "") -> dict:
    if len(pattern) > 200:
        return {"success": False, "error": "正则表达式过长（上限 200 字符）"}
    try:
        regex = re.compile(pattern)
    except re.error as e:
        return {"success": False, "error": f"Invalid regex: {e}"}
    try:
        base = resolve_under_root(path)
    except PathOutsideRoot:
        return {"success": False, "error": f"Path outside storage root: {path}"}
    except PathNotAllowed:
        return {"success": False, "error": "你没有访问这个位置的权限"}
    if not base.exists():
        return {"success": False, "error": f"Directory not found: {path}"}
    matches = []
    try:
        for entry in base.rglob("*"):
            if ".simplefilemanager" in entry.parts or entry.name.startswith("."):
                continue
            if not entry.is_file() or entry.stat().st_size > 1024 * 1024:
                continue
            try:
                if not can_access(entry, "read"):
                    continue
                with open(entry, "r", encoding="utf-8", errors="ignore") as f:
                    for line_no, line in enumerate(f, 1):
                        if regex.search(line):
                            matches.append({
                                "path": _rel(entry),
                                "line": line_no,
                                "content": line.strip()[:200],
                            })
                            if len(matches) >= 50:
                                break
            except (PermissionError, OSError):
                continue
            if len(matches) >= 50:
                break
    except (PermissionError, OSError) as e:
        return {"success": False, "error": str(e)}
    return {"success": True, "pattern": pattern, "matches": matches, "total": len(matches)}


def _rel_to_root(path: Path) -> str:
    """Storage-relative path with forward slashes."""
    root = get_storage_root()
    try:
        rel = path.relative_to(root)
    except ValueError:
        return str(path)
    text = rel.as_posix()
    return text if text else "."


def _find_by_basename(name: str) -> list[str]:
    """All storage-relative paths whose basename equals `name`.

    Used to repair a source_path the agent guessed at the wrong depth. The
    search is bounded to the storage root and skips the metadata directory.
    """
    root = get_storage_root()
    hits: list[str] = []
    try:
        for dirpath, dirnames, filenames in os.walk(root):
            dirnames[:] = [d for d in dirnames
                           if not d.startswith(".") and d != ".simplefilemanager"]
            for fn in filenames:
                if fn == name:
                    hits.append(_rel_to_root(Path(dirpath) / fn))
                    if len(hits) > 20:
                        return hits
    except OSError:
        return hits
    return hits


def _resolve_source_path(source: str) -> tuple[Optional[str], list[str]]:
    """Resolve an agent-supplied source path to a real file.

    Returns (resolved_path, candidates). `resolved_path` is the corrected
    relative path when the original one was wrong but the file was
    unambiguous; it is None when the path is fine or the file cannot be
    found. `candidates` lists every match when the basename is ambiguous.
    """
    try:
        target = resolve_under_root(source)
    except PathOutsideRoot:
        return None, []
    if target.exists():
        return None, []
    name = Path(source).name
    if not name:
        return None, []
    matches = _find_by_basename(name)
    if len(matches) == 1:
        return matches[0], []
    return None, matches


def tool_submit_plan(title: str, summary: str = "", actions: Optional[list[dict]] = None) -> dict:
    actions = actions or []
    if not actions:
        return {"success": False, "error": "Plan must contain at least one action."}
    cleaned = []
    for a in actions:
        try:
            error = validate_plan_action(a)
        except PathNotAllowed:
            # The person asking may not reach the path the plan names.
            # The tools answer with a message, never with an exception:
            # the model has to be told what went wrong, so it can say
            # something useful instead of the turn dying.
            return {"success": False, "error": (
                "You may not reach the path this plan names. A plan "
                "cannot do what you are not allowed to do."
            )}
        if error:
            return {"success": False, "error": error}
        action_type = a.get("action_type", "move")
        source = a.get("source_path")
        target = a.get("target_path")
        command = (a.get("command") or "").strip()
        cwd = (a.get("cwd") or "").strip()
        reason = a.get("reason", "")

        # Running a shell command is the one thing in a plan that can do
        # anything the server can do, so it is the administrator's call
        # only. The approval screen shows the command before it runs.
        if action_type == "run" and not _is_admin():
            return {"success": False, "error": (
                "只有管理员可以提交命令执行计划。"
            )}

        # Guard against the failure mode where the agent remembers a path
        # from an earlier turn and the file has since been moved. A plan
        # with a dead source_path still creates its target folder and then
        # fails every move, leaving the user with a half-applied plan.
        if action_type in ("move", "rename", "delete") and source:
            resolved, candidates = _resolve_source_path(source)
            if resolved:
                reason = (f"{reason} [自动修正路径: {source} → {resolved}]").strip()
                source = resolved
            elif candidates:
                return {"success": False, "error": (
                    f"Source not found: {source}. The file name '{Path(source).name}' "
                    f"exists in more than one place: {', '.join(candidates)}. "
                    f"Use one of those exact paths as source_path."
                )}
            else:
                try:
                    exists = resolve_under_root(source).exists()
                except PathOutsideRoot:
                    exists = False
                if not exists:
                    return {"success": False, "error": (
                        f"Source not found: {source}. No file with that name exists "
                        f"anywhere under the storage root. Call list_directory (or "
                        f"find_files) to get the real path before submitting a plan."
                    )}

        # A plan moves real files, so the paths it names are checked
        # against the person asking for it. A plan that cannot be
        # carried out is refused here rather than failing one action at
        # a time later.
        for label, path in (("source_path", source), ("target_path", target)):
            if not path:
                continue
            try:
                resolve_under_root(path, "write")
            except PathNotAllowed:
                return {"success": False, "error": (
                    f"You may not write to {label} '{path}'. A plan cannot do "
                    f"what you are not allowed to do."
                )}
            except PathOutsideRoot:
                return {"success": False, "error": f"Path outside storage root: {path}"}

        cleaned.append({
            "action_type": action_type,
            "source_path": source,
            "target_path": target,
            "command": command or None,
            "cwd": cwd or None,
            "reason": reason,
        })
    plan = state.get_plan_store().create_plan(
        title=title,
        summary=summary,
        source="agent",
        actions=cleaned,
        owner=session_owner(),
    )
    return {"success": True, "plan_id": plan.id, "title": plan.title, "action_count": len(plan.actions),
            "message": "Plan submitted. It will be executed only after the user approves it."}


def _result_is_readable(result: dict) -> bool:
    """Whether a search result points at something the caller may open."""
    path = result.get("path") or ""
    if not path:
        return False
    target = Path(path)
    if not target.is_absolute():
        target = get_storage_root() / path
    return can_access(target, "read")


def _indexed_name_is_readable(name: str) -> bool:
    """Whether a file name in the index is one the caller may open."""
    try:
        for entry in get_storage_root().rglob(name):
            if ".simplefilemanager" in entry.parts:
                continue
            if can_access(entry, "read"):
                return True
    except (OSError, ValueError):
        return False
    return False


def tool_search_images(query: str, top_k: int = 8) -> dict:
    """Pictures that match a description of what they show."""
    from ..image_search import SearchUnavailable, search_by_text

    try:
        results = search_by_text(query, limit=max(1, min(top_k, 20)))
    except SearchUnavailable as e:
        return {"success": False, "error": str(e)}
    except ValueError as e:
        return {"success": False, "error": str(e)}
    if not results:
        return {"success": True, "results": [],
                "note": "没有匹配的图片。图片索引可能还是空的——请用户到搜索页的「图片」标签点「建立图片索引」。"}
    return {"success": True, "results": results}


def tool_find_similar_images(path: str, top_k: int = 8) -> dict:
    """Pictures that look like a given picture."""
    from ..image_search import SearchUnavailable, search_by_image

    try:
        results = search_by_image(path, limit=max(1, min(top_k, 20)))
    except SearchUnavailable as e:
        return {"success": False, "error": str(e)}
    except ValueError as e:
        return {"success": False, "error": str(e)}
    if not results:
        return {"success": True, "results": [],
                "note": "没有找到相似的图片。图片索引可能还是空的——请用户到搜索页的「图片」标签点「建立图片索引」。"}
    return {"success": True, "results": results}


def tool_semantic_search(query: str, path: str = "", top_k: int = 5) -> dict:
    """Meaning-based retrieval over the indexed corpus.

    read_file can only hand back a couple of thousand characters, which is
    useless against a 2.5MB novel — 0.2% of it. This reads from the chunk index
    instead, so the model can actually learn what a document contains.
    """
    from ..search_engine import search_engine

    top_k = max(1, min(top_k, 20))
    needle = (path or "").strip()

    # A smaller model does not reliably pass `path` even when told to, and an
    # unfiltered search mixes books: "林黛玉" also appears in other works and
    # vector neighbours ignore book boundaries. When the question names exactly
    # one indexed file, honour that intent automatically instead of relying on
    # the model to cooperate.
    inferred = ""
    if not needle:
        # Match on the stem: the question says "红楼梦" but the indexed name
        # is "红楼梦.txt", so a plain substring test never fires.
        candidates = [
            name for name in search_engine.indexed_file_names()
            if name and (name in query or Path(name).stem in query)
            and _indexed_name_is_readable(name)
        ]
        if len(candidates) == 1:
            inferred = candidates[0]
            needle = inferred

    try:
        # The filter is applied inside hybrid_search, before the per-file cap;
        # filtering afterwards returned whatever other books happened to rank.
        result = search_engine.hybrid_search(query, top_k=top_k, path_filter=needle)
    except Exception as e:
        return {"success": False, "error": f"semantic_search failed: {e}"}

    # The index holds every document on the machine, including the ones
    # this person may not open. What comes back is filtered to what they
    # may, and the count is raised so the model still gets a full set of
    # passages to work with.
    reachable = [r for r in result.get("results", []) if _result_is_readable(r)]
    if len(reachable) < len(result.get("results", [])):
        try:
            more = search_engine.hybrid_search(query, top_k=top_k * 3, path_filter=needle)
            reachable = [r for r in more.get("results", []) if _result_is_readable(r)]
        except Exception:
            log.warning("could not widen the search for %s", query, exc_info=True)
    items = reachable[:top_k]

    if not items:
        return {
            "success": True,
            "matches": [],
            "hint": "Nothing indexed matched. The corpus may not be indexed yet, or the path filter matched nothing — try search_content or read_file instead.",
        }

    matches = [
        {
            "file": r["name"],
            "location": r["path"].split("/")[-1],
            "chunk": r.get("chunk_idx"),
            "matched_by": r.get("sources", []),
            "text": (r.get("preview") or "")[:300],
        }
        for r in items
    ]

    out: dict = {"success": True, "query": query, "matches": matches}
    if inferred:
        out["auto_filtered_to"] = inferred

    # Semantic neighbours are not book-aware, and a keyword like a character
    # name appears in several files, so an unfiltered search can hand back
    # passages from works the caller never asked about. Say so explicitly
    # rather than letting the model quietly attribute them.
    if not needle:
        others = sorted({m["file"] for m in matches} - {needle})
        distinct = sorted({m["file"] for m in matches})
        if len(distinct) > 1:
            out["files_matched"] = distinct
            out["warning"] = (
                f"No path filter was given and passages came from "
                f"{len(distinct)} different files ({', '.join(distinct)}). "
                f"Only use passages from the file the question is about; "
                f"re-run with path=<file name> to restrict the search."
            )
    return out


def _is_admin() -> bool:
    """Whether the person asking may run a shell command.

    An open installation (no accounts) is a single-user install, so
    there is nobody to tell apart.
    """
    user = current_user()
    if user is None:
        return True
    return user.get("role") == "admin"


def execute_tool(name: str, arguments: dict) -> dict:
    if name == "run_command" and not _is_admin():
        return {"success": False, "error": "只有管理员可以使用命令执行工具。"}
    try:
        if name == "list_directory":
            return tool_list_directory(**arguments)
        if name == "read_file":
            return tool_read_file(**arguments)
        if name == "find_files":
            return tool_find_files(**arguments)
        if name == "search_content":
            return tool_search_content(**arguments)
        if name == "semantic_search":
            return tool_semantic_search(**arguments)
        if name == "search_images":
            return tool_search_images(**arguments)
        if name == "find_similar_images":
            return tool_find_similar_images(**arguments)
        if name == "submit_plan":
            return tool_submit_plan(**arguments)
        # Skill tools. The schema list is gated by the registry, but a model
        # can still emit a call for a tool it was not given. Enforce the two
        # axes here rather than trusting the model to only call what it saw:
        #   1. visible  - the tool must be enabled for this turn
        #   2. executable - some tools are plan-only and must not run directly
        reg = get_skill_registry()
        if not reg.tool_is_visible(name):
            return {"success": False, "error": f"工具未启用: {name}"}
        if not reg.tool_is_directly_executable(name):
            return {"success": False, "error": (
                f"工具 {name} 被设置为「仅计划执行」，不能直接调用。"
                f"请改用 submit_plan 提交计划，等待用户审批后由系统执行。"
            )}
        return execute_skill_tool(name, arguments)
    except TypeError as e:
        return {"success": False, "error": f"Invalid arguments for {name}: {e}"}


def _merge_tools(agent_tools: list[dict], skill_tools: list[dict]) -> list[dict]:
    """Agent read-only tools plus the skills tools it does not already have."""
    names = {t["function"]["name"] for t in agent_tools}
    merged = list(agent_tools)
    for t in skill_tools:
        if t["function"]["name"] not in names:
            merged.append(t)
    return merged


# ---- LLM plumbing ----

def chat_with_llm(messages: list[dict], tools: list[dict], provider) -> dict:
    try:
        result = chat_completion(messages, tools=tools, provider=provider)
        choice = {"message": result}
        return {"choices": [choice]}
    except Exception as e:
        return {"error": _friendly_error(e)}


def _trim(result: dict) -> dict:
    text = json.dumps(result, ensure_ascii=False)
    if len(text) > MAX_TOOL_RESULT_CHARS:
        return {"success": result.get("success", False), "truncated": True,
                "data": text[:MAX_TOOL_RESULT_CHARS]}
    return result


# ---- context window management ----

CONTEXT_RESERVE_TOKENS = 4096  # reserved for model response
MAX_MEMORY_CHARS = 4000


def estimate_tokens(text: str) -> int:
    """Heuristic token estimate. CJK chars ~1 token each, others ~4 chars/token."""
    if not text:
        return 0
    cjk = 0
    for ch in text:
        o = ord(ch)
        if (0x4E00 <= o <= 0x9FFF or 0x3400 <= o <= 0x4DBF
                or 0x3000 <= o <= 0x303F or 0xFF00 <= o <= 0xFFEF):
            cjk += 1
    other = len(text) - cjk
    return cjk + max(1, other // 4)


def estimate_messages_tokens(messages: list[dict]) -> int:
    total = 0
    for m in messages:
        content = m.get("content") or ""
        if isinstance(content, str):
            total += estimate_tokens(content)
        for tc in m.get("tool_calls") or []:
            fn = tc.get("function") or {}
            total += estimate_tokens(fn.get("name") or "") + estimate_tokens(fn.get("arguments") or "")
        total += 4  # per-message framing overhead
    return total


def context_budget(provider=None) -> int:
    """How many tokens this conversation may use.

    The setting says how big the conversation may get. The model may
    be smaller than that: a person can pick the small model from the
    chat page, and it holds a quarter of what the setting assumes.
    So the smaller of the two wins -- otherwise the conversation grows
    past what the model can take and the request is refused.
    """
    budget = state.get_settings().max_context_tokens - CONTEXT_RESERVE_TOKENS
    if provider is not None:
        try:
            from ..llm_client import provider_context_size
            size = provider_context_size(provider)
            if size:
                budget = min(budget, size - CONTEXT_RESERVE_TOKENS)
        except Exception:
            pass
    return max(2000, budget)


def _compress_to_memory(msgs: list[dict]) -> str:
    """Summarize old conversation turns into a compact working memory."""
    transcript = "\n".join(
        f"[{m.get('role', '?')}] {(m.get('content') or '')[:800]}" for m in msgs
    )[:16000]
    prompt = f"""请把以下对话历史压缩成一份「工作记忆」，供后续对话衔接使用。要求：
1. 记录：用户的核心意图、已探索过的目录/文件、得到的关键结论、已提交的计划标题
2. 去掉冗余细节、重复内容和寒暄
3. 不超过 500 字，中文，分点列出

对话历史：
{transcript}"""
    try:
        result = chat_completion(
            messages=[
                {"role": "system", "content": "你是对话历史压缩助手，负责提炼关键信息为简短工作记忆。"},
                {"role": "user", "content": prompt},
            ],
            temperature=0.3,
            # A summary that runs long has defeated the point of compacting;
            # it must stay far smaller than the conversation it replaces.
            max_tokens=1024,
        )
        return (result.get("content") or "").strip()
    except Exception:
        return ""


class Session:
    """Conversation state: clean user/assistant history + rolling memory summary."""

    def __init__(self):
        self.history: list[dict] = []
        self.memory: str = ""
        # Mirrors chat_sessions.provider_id. Set on restore from db, and
        # updated whenever a per-turn override is applied so the next
        # turn in the same session keeps the user's pick.
        self.provider_id: Optional[str] = None

    def build_messages(self) -> list[dict]:
        # Always use the full agent system prompt. The legacy FAST_SYSTEM_PROMPT
        # was a workaround for the 350M choking on the full instructions;
        # with the new providers design, picking a 350M is a deliberate
        # user choice (it shows in the chat dropdown) and the chat UI
        # surfaces the quality tradeoff in a tooltip, so the operator-
        # facing answer is now: "you picked a 350M, expect a 350M-grade
        # response". The stripped prompt hack is gone.
        system_text = SYSTEM_PROMPT
        reg = get_skill_registry()
        _read_only_policy = (
            "你唯一可以提交变更的方式是 submit_plan 工具："
            "它会把一份操作计划提交给用户审批，"
            "在你提交计划后用户需要手动批准，计划才会被执行。"
            "你无法直接修改、移动或删除任何文件。"
        )
        _skills_policy = (
            "你可以通过可用的工具直接操作文件（如写入、移动、删除）。"
            "对于有破坏性的操作（如删除回收站外的文件），"
            "仍然应该先提交 submit_plan 供用户确认。"
        )
        system_text = system_text.replace(
            "{MUTATION_POLICY}",
            _skills_policy if reg.master_enabled else _read_only_policy,
        )
        skill_instr = reg.get_active_instructions()
        if skill_instr:
            system_text = system_text + "\n\n" + skill_instr
        plan_only = reg.plan_only_tool_names() if reg.master_enabled else []
        if plan_only:
            system_text = system_text + (
                "\n\n【仅计划执行的工具】"
                + "、".join(plan_only)
                + " 不能直接调用，直接调用会被服务端拒绝。涉及这些工具的操作必须写成 "
                "submit_plan 的 actions：删除用 action_type=delete，移动/重命名用 "
                "move/rename，执行命令用 action_type=run 并在 command 里给出完整命令。"
                "写文件、建目录等仍可直接调用。"
            )
        msgs = [{"role": "system", "content": system_text}]
        if self.memory:
            msgs.append({"role": "system", "content": f"【历史工作记忆（早期对话摘要）】\n{self.memory}"})
        # No sliding window here. A window that drops the oldest message each
        # turn shifts the whole prefix, which throws away the server's prompt
        # cache on every request. Size is bounded by compact() against the
        # token budget; MAX_SESSION_MESSAGES is only a pathological backstop.
        msgs.extend(self.history[-MAX_SESSION_MESSAGES:])
        return msgs

    def compact(self, provider=None) -> bool:
        """Compress history until it fits the context budget.

        Returns True if anything changed. The final trim is a safety net: a
        single oversized message (a pasted document, say) cannot be split, and
        sending an over-budget prompt would be rejected by the server.
        """
        budget = context_budget(provider)
        changed = False
        for _ in range(3):
            if estimate_messages_tokens(self.build_messages()) <= budget:
                return changed
            user_idx = [i for i, m in enumerate(self.history) if m.get("role") == "user"]
            if len(user_idx) < 2:
                # can't split safely — hard trim the oldest message
                if self.history:
                    self.history.pop(0)
                    changed = True
                continue
            half = max(1, len(user_idx) // 2)
            cut = user_idx[half]
            old = self.history[:cut]
            summary = _compress_to_memory(old)
            self.history = self.history[cut:]
            changed = True
            if summary:
                self.memory = (self.memory + "\n" + summary).strip()[-MAX_MEMORY_CHARS:]

        # Still over budget: drop from the front until it fits. Without this a
        # session whose single message exceeds the budget would send an
        # over-length prompt and fail at the model.
        while self.history and estimate_messages_tokens(self.build_messages()) > budget:
            self.history.pop(0)
            changed = True
        return changed


sessions: dict[str, Session] = {}
_session_used: dict[str, float] = {}  # session_id -> last access timestamp
_SESSION_TTL_SECONDS = 3600  # drop idle sessions after an hour
_MAX_SESSIONS = 500  # hard cap regardless of activity


def _touch(session_id: str):
    """Mark a session as recently used."""
    import time as _time
    _session_used[session_id] = _time.time()


def _evict_idle_sessions():
    """Drop sessions that have been idle past the TTL, and enforce a hard
    cap on total sessions. Runs before every new chat turn so memory
    cannot grow without bound."""
    import time as _time
    now = _time.time()
    expired = [sid for sid, last in _session_used.items()
               if now - last > _SESSION_TTL_SECONDS]
    for sid in expired:
        sessions.pop(sid, None)
        _session_used.pop(sid, None)
    # Hard cap: if still over limit, evict the least-recently-used.
    if len(sessions) > _MAX_SESSIONS:
        lru = sorted(_session_used, key=_session_used.get)
        for sid in lru[:len(sessions) - _MAX_SESSIONS]:
            sessions.pop(sid, None)
            _session_used.pop(sid, None)


def _restore_session(session_id: str) -> Session:
    """Load session from in-memory cache, or rebuild from chat history db.

    The chat history table holds the full permanent record; on cold start we
    rebuild the agent's LLM context from the most recent turns there.
    """
    if session_id in sessions:
        _touch(session_id)
        return sessions[session_id]
    _evict_idle_sessions()
    session = Session()
    try:
        chat_session = state.get_chat_history().get_session(session_id)
        if chat_session:
            session.history = [
                {"role": m.role, "content": m.content}
                for m in chat_session.messages
                if m.role in ("user", "assistant") and m.content
            ][-MAX_SESSION_MESSAGES:]
            # Mirror the persisted provider_id into the in-memory
            # session so the first turn after a cold start already
            # sees the right default.
            session.provider_id = chat_session.provider_id
    except Exception:
        # The conversation is still there in the database; what is lost
        # is the model's memory of it. Quietly continuing would leave
        # the model answering as if this were the first message, with
        # no sign of why.
        log.warning("could not rebuild the conversation %s from history",
                    session_id, exc_info=True)
    sessions[session_id] = session
    _touch(session_id)
    return session


def _require_agent_session(session_id: str) -> None:
    """Reject arbitrary ids instead of silently creating shared contexts."""
    if session_id == "default" or not state.get_chat_history().get_session(session_id):
        raise HTTPException(status_code=404, detail="找不到这个对话")


def _get_session(session_id: str) -> Session:
    return _restore_session(session_id)


# Sessions whose stream the browser deliberately stopped. The value is
# the message id the abort endpoint already saved, or None when it had
# nothing to save. A reload or a closed tab never sets this, so the
# server is the one that writes the partial reply down.
_client_aborted: dict[str, Optional[str]] = {}
_CLIENT_DID_NOT_ABORT = object()


class AbortRequest(BaseModel):
    session_id: str
    content: Optional[str] = None


@agent.post("/chat/abort")
def abort_agent_chat(req: AbortRequest) -> dict:
    """The browser stopped a turn on purpose.

    A stop has to be recorded now, not whenever the server happens to
    notice the dropped connection: the user is looking at the screen and
    expects the partial answer to be there when they look back.
    """
    content = (req.content or "").strip()
    if content:
        saved = _save_assistant_message(req.session_id, content, interrupted=True)
    else:
        # Stopped while the model was still thinking: nothing had been
        # produced, but the turn should still leave a trace rather than
        # look like it never happened.
        saved = _save_assistant_message(req.session_id, "已停止生成。")
    _client_aborted[req.session_id] = saved
    return {"success": True, "saved_message_id": saved}


def _partial_perf(t0: float, first_token_at: Optional[float], token_count: int) -> dict:
    """Perf numbers for a turn that did not finish normally."""
    now = time.monotonic()
    return {
        "ttft_ms": int((first_token_at - t0) * 1000) if first_token_at else 0,
        "total_ms": int((now - t0) * 1000),
        "tokens": token_count,
        "tps": 0.0,
    }


def _save_assistant_message(session_id: str, content: str, reasoning: str = "",
                            activity: Optional[list] = None, perf: Optional[dict] = None,
                            provider_id: Optional[str] = None,
                            plans: Optional[list] = None,
                            interrupted: bool = False) -> Optional[str]:
    """Write the assistant's reply to the permanent transcript.

    The reply used to be persisted by the browser when the stream
    ended, which meant a reload, a closed tab or a lost connection
    threw away an answer the model had already produced. The server is
    the source of truth for what the model said, so it writes it -- on
    a normal finish, and on a disconnect with whatever had arrived.
    """
    text = (content or "").strip()
    if not text:
        return None
    if interrupted:
        text += "\n\n（生成被中断，仅保留了已产生的部分）"
    perf = perf or {}
    try:
        msg = state.get_chat_history().add_message(
            session_id, role="assistant", content=text,
            reasoning=reasoning or "", activity=activity or [],
            ttft_ms=int(perf.get("ttft_ms") or 0),
            total_ms=int(perf.get("total_ms") or 0),
            tokens=int(perf.get("tokens") or 0),
            tps=float(perf.get("tps") or 0.0),
            provider_id=provider_id, plans=plans,
        )
        return msg.id
    except Exception:
        log.exception("could not persist the assistant reply for session %s", session_id)
        return None


@agent.post("/chat/stream")
def agent_chat_stream(req: AgentRequest):
    """Server-sent events variant of /chat.

    Event types: meta, step, token, tool, done, error. Tool-call turns are
    streamed too, so the model can emit a short "let me look" preamble before
    calling a tool instead of the UI sitting blank through the whole turn.
    """

    session_id = req.session_id or "default"
    _require_agent_session(session_id)

    def sse(event: str, data: dict) -> str:
        return f"event: {event}\ndata: {json.dumps(data, ensure_ascii=False)}\n\n"

    def generate() -> Iterator[str]:
        # Tell the indexer to stand down: chat and embedding share the fast
        # cores, and a conversation measurably slows while indexing runs.
        interaction.mark_active()
        session = _get_session(session_id)
        session.history.append({"role": "user", "content": req.message})

        # Resolve which provider this turn will use. Precedence:
        #   1. `req.provider_id` — per-turn override from the chat UI's
        #      provider dropdown. Wins over the session default.
        #   2. `session.provider_id` — what the user picked the last
        #      time they sent a message in this session.
        #   3. Main provider — the system's default. Set on the
        #      session at create time, so this branch is just a
        #      backstop in case a legacy session predates the column.
        # The user's pick is *stuck to the session* after this turn:
        # if they picked a non-main provider, the session row gets
        # updated so subsequent messages in the same conversation
        # keep using it. They can switch back via the dropdown.
        chat_svc = state.get_chat_history()
        provider = _resolve_provider(chat_svc, req.provider_id, session.provider_id)
        if provider is None:
            message = "没有可用的 LLM provider；请到 /settings 添加"
            yield sse("error", {"message": message})
            _save_assistant_message(session_id, f"发生错误：{message}", interrupted=True)
            return
        # Now that the model is known, the conversation can be cut down
        # to what that model will actually hold.
        session.compact(provider)
        # Defer persisting the override until the first token arrives.
        # If the stream fails immediately (provider down), the session
        # keeps its original provider instead of being stuck.
        _override_pending = req.provider_id is not None
        if _override_pending:
            session.provider_id = provider.id
        all_messages = session.build_messages()

        tool_results: list[dict] = []
        plan_ids: list[str] = []
        submit_plan_retries = 0
        steps_used = 0
        settings = state.get_settings()
        max_steps = settings.max_agent_steps
        # Token budget for the model's thinking, on every call this turn
        # makes. A reasoning model left unbounded thinks for its whole
        # max_tokens, and on this box that is minutes per step. The
        # provider's own budget wins over the system default.
        reasoning_budget = provider.reasoning_budget
        # The last non-empty text the model produced, so a turn that ends
        # on a limit still answers with something instead of a bare notice.
        last_answer_text = ""
        # What the turn ends up saying. Assigned on every path out of the
        # loop, including the ones that break out of it early.
        final_text = ""
        # Why the loop stopped early, if it did.
        stop_reason: str = ""
        # Tool call signatures, for spotting a model that is going in
        # circles: the same call with the same arguments three times over
        # is not a search that is refining itself.
        call_signatures: list[str] = []
        # The same tool, several times in a row, each time with nothing
        # to show. A model that searches for something that is not there
        # will keep phrasing the query differently -- "垂杨柳", "倒拔",
        # "林黛玉 倒拔垂杨柳 第五回" -- and each phrasing counts as a new
        # call, so comparing arguments exactly never catches it. The
        # signal is not the wording but the emptiness.
        barren_tool: str = ""
        barren_count = 0
        # Set when the turn stopped because the searches came up empty,
        # as opposed to the same call repeating verbatim.
        barren_stop = False
        emitted: list[str] = []  # streamed text, kept for session history
        # Ordered reasoning/tool transcript, rebuilt server-side so the
        # permanent record does not depend on the browser staying put.
        activity: list[dict] = []
        turn_complete = False
        # Accumulated across steps: the model reasons again after each tool
        # call. Lives in the generator, not the enclosing function.
        all_reasoning = ""
        # Per-turn performance. t0 is request start (before any work);
        # first_token_at is stamped on the FIRST text byte the LLM produces
        # (reasoning chunk or answer chunk, whichever arrives first) so TTFT
        # reflects when the user perceives the model as "started" — the
        # first scratchpad delta lands in the UI even if it is collapsed.
        # first_answer_token_at and last_answer_token_at bracket the answer
        # decode phase only, so tps stays the model's actual generation rate
        # and is not dragged down by tool-call latency.
        t0 = time.monotonic()
        first_token_at: float | None = None
        first_answer_token_at: float | None = None
        last_answer_token_at: float | None = None
        token_count = 0

        yield sse("meta", {
            "steps_max": max_steps,
            "provider_id": provider.id,
            "provider_name": provider.name,
        })

        try:
            for _ in range(max_steps):
                steps_used += 1
                yield sse("step", {
                    "step": steps_used,
                    "of": max_steps,
                    "elapsed_s": round(time.monotonic() - t0, 1),
                })

                turn_text = ""
                tool_calls: list[dict] = []
                # The chosen provider drives the entire stream, including
                # any tool-call follow-up. Pick a 24B-class provider if
                # the turn calls tools; the 350M picks them unreliably.
                # The chat UI warns the user about this in the provider
                # dropdown's tooltip.
                # The agent always has its own read-only tools plus
                # submit_plan. When skills are enabled, the skills tools
                # are added on top — and the per-tool toggles decide which.
                active_tools = list(TOOLS)
                if get_skill_registry().master_enabled:
                    active_tools = _merge_tools(active_tools, get_skill_registry().get_active_tools())
                for kind, payload in chat_completion_stream(
                    all_messages, tools=active_tools, provider=provider,
                    reasoning_budget=reasoning_budget,
                ):
                    # First LLM text byte — reasoning chunk or answer chunk,
                    # whichever arrives first. Tool calls are structured, not
                    # text, so they don't qualify as "first token" in the
                    # LLM-serving sense. The user perceives the model as
                    # "started" the moment the first text delta lands,
                    # regardless of whether it's a scratchpad chunk or the
                    # final answer — so TTFT should reflect that.
                    if first_token_at is None and kind in ("reasoning", "token"):
                        if _override_pending:
                            chat_svc.update_session_provider(session_id, provider.id)
                            _override_pending = False
                        first_token_at = time.monotonic()
                    if kind == "reasoning":
                        all_reasoning += payload
                        if activity and activity[-1].get("kind") == "reasoning":
                            activity[-1]["text"] += payload
                        else:
                            activity.append({"kind": "reasoning", "text": payload})
                        yield sse("reasoning", {"text": payload})
                    elif kind == "token":
                        # Bracket the answer-text decode phase. Across
                        # multiple agent steps each "final" step emits its
                        # own answer chunk; tps is computed over the union
                        # of those brackets minus the tool-call gaps.
                        if first_answer_token_at is None:
                            first_answer_token_at = time.monotonic()
                        last_answer_token_at = time.monotonic()
                        turn_text += payload
                        emitted.append(payload)
                        token_count += 1
                        yield sse("token", {"text": payload})
                    elif kind == "tool_call":
                        tool_calls.append(payload)

                if tool_calls:
                    all_messages.append({
                        "role": "assistant",
                        "content": turn_text,
                        "tool_calls": [
                            {
                                "id": tc["id"],
                                "type": "function",
                                "function": {"name": tc["name"], "arguments": tc["arguments"]},
                            }
                            for tc in tool_calls
                        ],
                    })
                    stuck = False
                    for tc in tool_calls:
                        name = tc["name"]
                        args_for_display: dict = {}
                        try:
                            arguments = json.loads(tc["arguments"] or "{}")
                            args_for_display = arguments
                        except json.JSONDecodeError as e:
                            result = {"success": False, "error": f"Malformed tool call: {e}"}
                        else:
                            # announce before running so the UI can show real
                            # progress instead of guessing when work finishes
                            yield sse("tool_start", {"tool": name, "args": args_for_display})
                            # A model that keeps asking the same question
                            # differently is not refining its search, it is
                            # stuck. Count the calls and stop when one
                            # repeats: the turn then answers with what it
                            # has instead of spending the whole budget.
                            signature = f"{name}:{json.dumps(arguments, sort_keys=True, ensure_ascii=False)}"
                            call_signatures.append(signature)
                            if call_signatures.count(signature) >= 3:
                                result = {
                                    "success": False,
                                    "error": "同一个调用重复了三次，已停止继续尝试。请用现有结果回答，或换一种检索方式。",
                                }
                                stuck = True
                            else:
                                result = execute_tool(name, arguments)
                                if name == "submit_plan" and result.get("success"):
                                    plan_ids.append(result.get("plan_id", ""))
                            if _found_nothing(result):
                                barren_count = barren_count + 1 if barren_tool == name else 1
                                barren_tool = name
                            else:
                                barren_tool = ""
                                barren_count = 0
                        tool_results.append({"tool": name, "result": result})
                        activity.append({
                            "kind": "tool", "tool": name, "status": "done",
                            "args": args_for_display, "result": result,
                        })
                        yield sse("tool", {"tool": name, "args": args_for_display, "result": result})
                        all_messages.append({
                            "role": "tool",
                            "tool_call_id": tc["id"],
                            "content": json.dumps(_trim(result), ensure_ascii=False),
                        })
                        if stuck:
                            break
                        if barren_count >= 3:
                            # Three searches in a row with nothing to show.
                            # The thing being looked for is not there, and
                            # rephrasing the query will not change that.
                            # Stop and make the model say what it found.
                            barren_stop = True
                            stuck = True
                            break
                    if stuck:
                        stop_reason = "empty" if barren_stop else "loop"
                        yield sse("step", {
                            "step": steps_used, "of": max_steps, "stopped": stop_reason,
                        })
                        break
                    continue

                final_text = turn_text or "（模型未返回内容，请重试）"
                if turn_text.strip():
                    last_answer_text = turn_text.strip()

                # ---- post-processing guard ----
                # The model sometimes narrates an action instead of calling
                # submit_plan: "已提交计划，ID 是 <hex>" with no tool call
                # behind it. The plan does not exist, so the approval centre
                # shows nothing and the user has no way to act — worse, the
                # fabricated id reads as authoritative. Force a retry while
                # there are steps left, then say plainly that nothing was
                # submitted instead of passing the claim through.
                #
                # The trigger is the turn's own request, read from req.message
                # rather than from the tail of all_messages: a nudge appended
                # below becomes the newest user turn, so scanning history
                # would end up inspecting the correction's own wording.
                submitted_plan = any(
                    tr.get("tool") == "submit_plan" and tr["result"].get("success")
                    for tr in tool_results
                )
                wants_action = _looks_like_action_request(req.message)
                retries_left = MAX_SUBMIT_PLAN_RETRIES - submit_plan_retries
                if wants_action and not submitted_plan and retries_left > 0:
                    submit_plan_retries += 1
                    correction = (
                        "注意：你刚才的回复描述了操作结果，但并没有真正调用 submit_plan 工具。\n"
                        "涉及文件变更（创建文件夹/移动/复制/删除/重命名）的操作必须通过 submit_plan "
                        "提交计划，等待用户审批后才能执行。你无法直接修改任何文件。\n"
                        "也不要编造计划 ID——用户看不到任何计划时会以为系统出错。\n"
                        "请立即调用 submit_plan 工具提交计划，不要在回复中描述操作结果。"
                    )
                    all_messages.append({"role": "user", "content": correction})
                    final_text = ""
                    continue

                if wants_action and not submitted_plan:
                    # Out of retries. Say what actually happened rather than
                    # letting a fabricated plan id stand as the answer.
                    notice = (
                        "\n\n（本次没有提交任何整理计划：模型没有调用 submit_plan 工具，"
                        "「整理」页里不会有任务。上面的描述只是模型生成的文字，"
                        "文件系统未被改动。可以再说一次，或换个说法。）"
                    )
                    if not _claims_submitted_plan(final_text):
                        final_text = notice.lstrip() + "\n\n" + final_text
                    else:
                        final_text += notice
                    yield sse("token", {"text": ""})
                all_messages.append({"role": "assistant", "content": final_text})
                break
            else:
                # The step budget ran out. Whatever the model managed to
                # say is still an answer -- replacing it with a notice
                # threw away the work and left the user with nothing but
                # a complaint about the limit. The model still gets one
                # pass with the tools taken away, so the turn ends with
                # an answer rather than with an apology.
                stop_reason = "steps"
                final_text = last_answer_text

            if stop_reason:
                # An early stop still has to answer. The model may never
                # have written an answer -- it may have spent the whole
                # turn calling tools -- so ask it for one more, with what
                # it already has in hand.
                reason_text = {
                    "loop": "反复调用同一个工具，已停止继续尝试",
                    "empty": "连续多次检索都没有结果，已停止继续搜索",
                    "steps": "已达到单次任务的最大步数限制",
                }.get(stop_reason, "已停止")
                body = last_answer_text or final_text
                # The turn was cut short, so the model has not answered.
                # Give it one more pass with the tools taken away and let
                # it state what it actually found. Without this it ends
                # the turn mid-sentence, or worse, ends it having said
                # nothing at all.
                #
                # The prefill is cheap -- the prompt cache still holds
                # everything up to the last tool result, so only the new
                # instruction is evaluated. max_tokens caps the answer,
                # reasoning included, so it cannot wander.
                followup = (
                    "不要再调用工具。请根据已经收集到的信息直接回答用户的问题；"
                    "如果检索始终没有结果，请明确说明该内容在资料中不存在，"
                    "不要编造章节、回数或出处。"
                )
                all_messages.append({"role": "user", "content": followup})
                answered = ""
                try:
                    for kind, payload in chat_completion_stream(
                        _drop_dangling_tool_calls(all_messages), tools=[], provider=provider,
                        max_tokens=2048, reasoning_budget=reasoning_budget,
                    ):
                        if kind == "token":
                            answered += payload
                except Exception as e:
                    log.warning("final answer pass failed: %s", e)
                answered = answered.strip()
                if answered:
                    final_text = f"{body}\n\n{answered}" if body.strip() else answered
                elif body.strip():
                    final_text = f"{body}\n\n（{reason_text}。上面的内容是停止前已经得到的结果。）"
                else:
                    final_text = f"（{reason_text}。模型没有给出可展示的回答，请查看下面的工具调用记录。）"
                yield sse("token", {"text": ""})
                all_messages.append({"role": "assistant", "content": final_text})

            session.history = [
                m for m in all_messages if m.get("role") in ("user", "assistant")
            ][-MAX_SESSION_MESSAGES:]
            turn_complete = True

            plans = []
            if plan_ids:
                store = state.get_plan_store()
                plans = [p.model_dump() for p in (store.get_plan(pid) for pid in plan_ids) if p]

            # Per-turn perf for the UI / persistence.
            #   ttft_ms:    request start -> first LLM text byte
            #               (reasoning chunk or answer chunk — whichever
            #               lands first). Captures the "I started
            #               thinking" moment the user perceives.
            #   total_ms:   request start -> done (wall clock).
            #   tps:        answer decode rate only. Denominator is
            #               last_answer_token_at - first_answer_token_at,
            #               which excludes prefill, reasoning, and
            #               tool-call gaps. So tps reflects the model's
            #               pure generation speed, not turn efficiency.
            now = time.monotonic()
            total_ms = int((now - t0) * 1000)
            ttft_ms = int((first_token_at - t0) * 1000) if first_token_at else 0
            if first_answer_token_at and last_answer_token_at and last_answer_token_at > first_answer_token_at:
                decode_s = last_answer_token_at - first_answer_token_at
            elif first_token_at:
                # No answer tokens were emitted (reasoning-only or
                # all-tooling turn). Fall back to wall-clock so tps is
                # 0 rather than NaN.
                decode_s = now - first_token_at
            else:
                decode_s = 0.0
            tps = (token_count / decode_s) if decode_s > 0 else 0.0

            # The chat bubble used to append this note to the text it
            # persisted. The server owns the persisted reply now, so it
            # adds the same note here.
            if plans:
                action_count = sum(len(p.get("actions") or []) for p in plans)
                final_text = (final_text.rstrip() + (
                    f"\n\n已生成 {len(plans)} 份整理计划（共 {action_count} 个操作），"
                    "请到「整理」页审批中心批准后执行。"
                ))

            saved_message_id = _save_assistant_message(
                session_id, final_text, reasoning=all_reasoning, activity=activity,
                perf={"ttft_ms": ttft_ms, "total_ms": total_ms,
                      "tokens": token_count, "tps": round(tps, 2)},
                provider_id=provider.id, plans=plans,
            )

            yield sse("done", {
                "response": final_text,
                "saved_message_id": saved_message_id,
                "reasoning": all_reasoning,
                "tool_results": tool_results or None,
                "plans": plans,
                "steps_used": steps_used,
                "available_tools": AVAILABLE_TOOLS,
                "ttft_ms": ttft_ms,
                "total_ms": total_ms,
                "tokens": token_count,
                "tps": round(tps, 2),
                # Echo the resolved provider so the chat UI can render the
                # "via <name>" badge on the persisted bubble. The same id
                # is written to chat_messages.provider_id, so this is
                # the canonical answer the client should use.
                "provider_id": provider.id,
                "provider_name": provider.name,
            })
        except GeneratorExit:
            # The connection is gone -- a reload, a closed tab, or the
            # user pressing stop. The client already displayed these
            # deltas, and it may be gone for good, so the reply has to
            # be written down here rather than by the browser.
            answer_part = "".join(emitted).strip()
            aborted = _client_aborted.pop(session_id, _CLIENT_DID_NOT_ABORT)
            if aborted is not _CLIENT_DID_NOT_ABORT and aborted is not None:
                # The browser stopped the turn and already saved what it
                # had shown. Writing it again would duplicate it.
                log.info("agent stream for session %s stopped by the user", session_id)
                raise
            if not turn_complete:
                if answer_part:
                    all_messages.append({"role": "assistant", "content": answer_part})
                    _save_assistant_message(
                        session_id, answer_part, reasoning=all_reasoning,
                        activity=activity,
                        perf=_partial_perf(t0, first_token_at, token_count),
                        provider_id=provider.id if provider else None,
                        interrupted=True,
                    )
                else:
                    # Dropped before a single answer token. The model may
                    # still have been thinking, so keep that, and say
                    # plainly that nothing was produced -- a turn that
                    # saved nothing at all read as if it never happened.
                    all_messages.append({"role": "assistant", "content": "（生成被中断，没有产出内容）"})
                    _save_assistant_message(
                        session_id, "（生成被中断，没有产出内容）",
                        reasoning=all_reasoning, activity=activity,
                        perf=_partial_perf(t0, first_token_at, token_count),
                        provider_id=provider.id if provider else None,
                    )
                session.history = [
                    m for m in all_messages if m.get("role") in ("user", "assistant")
                ][-MAX_SESSION_MESSAGES:]
            log.info("agent stream for session %s closed by client", session_id)
            raise
        except Exception as e:
            log.exception("agent stream failed")
            error_text = _friendly_error(e)
            aborted = _client_aborted.pop(session_id, _CLIENT_DID_NOT_ABORT)
            if aborted is not _CLIENT_DID_NOT_ABORT and aborted is not None:
                log.info("agent stream for session %s stopped by the user", session_id)
                return
            if not turn_complete:
                partial = "".join(emitted).strip()
                if partial:
                    all_messages.append({"role": "assistant", "content": partial})
                    _save_assistant_message(
                        session_id, partial, reasoning=all_reasoning,
                        activity=activity,
                        perf=_partial_perf(t0, first_token_at, token_count),
                        provider_id=provider.id if provider else None,
                        interrupted=True,
                    )
                else:
                    _save_assistant_message(
                        session_id, f"发生错误：{error_text}", interrupted=True,
                    )
                session.history = [
                    m for m in all_messages if m.get("role") in ("user", "assistant")
                ][-MAX_SESSION_MESSAGES:]
            yield sse("error", {"message": error_text})

    return StreamingResponse(
        generate(),
        media_type="text/event-stream",
        headers={
            "Cache-Control": "no-cache, no-transform",
            "Connection": "keep-alive",
            "X-Accel-Buffering": "no",
        },
    )


@agent.get("/tools")
def get_tools():
    """Tool reference for the UI.

    `definitions` keeps the raw JSON schema the model consumes; `display`
    carries the Chinese copy so the frontend holds no tool knowledge of its
    own and cannot drift from this list.
    """
    display = []
    for t in TOOLS:
        name = t["function"]["name"]
        display.append({
            "name": name,
            "display": TOOL_DISPLAY.get(name, {}),
            "risk_label": RISK_LABELS.get(TOOL_DISPLAY.get(name, {}).get("risk"), "未知"),
        })
    return {"tools": AVAILABLE_TOOLS, "definitions": TOOLS, "display": display}


@agent.delete("/sessions/{session_id}")
def delete_session(session_id: str):
    sessions.pop(session_id, None)
    return {"success": True}


@agent.delete("/sessions")
def delete_all_sessions():
    sessions.clear()
    return {"success": True}
