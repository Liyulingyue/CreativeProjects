#!/usr/bin/env python3
"""SimpleFileManager（网盘）命令行客户端 —— 只用标准库，无第三方依赖。

用法：
    python sfm.py <命令> [参数]

所有路径都是相对于存储根目录 "/" 的绝对路径，例如 /文档/报告.pdf。
中文和空格会由本脚本自动做 URL 编码（不用自己 encode）。

配置：
    与本文件同级的上一级目录里放一个 config.json：
        { "base_url": "http://主机:端口", "api_key": "sfm_..." }
    也可以用环境变量 SFM_BASE_URL / SFM_API_KEY 覆盖（优先级更高）。
"""

import argparse
import json
import mimetypes
import os
import sys
import urllib.error
import urllib.parse
import urllib.request
import uuid

HERE = os.path.dirname(os.path.abspath(__file__))
SKILL_DIR = os.path.dirname(HERE)


# ---------------------------------------------------------------- 配置与鉴权

def _find_config():
    """配置文件的位置。两个名字都认，省得用户为点小事纠结。"""
    for name in ("config.json", ".config.json"):
        path = os.path.join(SKILL_DIR, name)
        if os.path.exists(path):
            return path
    return None


def load_config():
    base_url = os.environ.get("SFM_BASE_URL")
    api_key = os.environ.get("SFM_API_KEY")
    config_path = _find_config()
    if config_path:
        with open(config_path, encoding="utf-8") as fh:
            cfg = json.load(fh)
        base_url = base_url or cfg.get("base_url")
        api_key = api_key or cfg.get("api_key")
    if not base_url or not api_key:
        where = config_path or os.path.join(SKILL_DIR, "config.json")
        sys.exit("缺少 base_url / api_key：设置环境变量 SFM_BASE_URL、SFM_API_KEY，"
                 "或填写 %s" % os.path.normpath(where))
    return base_url.rstrip("/"), api_key


BASE_URL, API_KEY = load_config()


def _request(method, endpoint, query=None, body=None, raw=False, out=None,
             content_type=None, allow_missing=False):
    url = BASE_URL + endpoint
    if query:
        url += "?" + urllib.parse.urlencode(query)

    headers = {"X-API-Key": API_KEY}
    data = None
    if body is not None:
        data = json.dumps(body, ensure_ascii=False).encode("utf-8")
        headers["Content-Type"] = "application/json"
    if content_type:
        headers["Content-Type"] = content_type

    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=300) as resp:
            payload = resp.read()
            if out:
                with open(out, "wb") as fh:
                    fh.write(payload)
                return {"saved_to": out, "bytes": len(payload)}
            if raw:
                return payload
            text = payload.decode("utf-8", "replace")
            try:
                return json.loads(text)
            except json.JSONDecodeError:
                return text
    except urllib.error.HTTPError as exc:
        detail = exc.read().decode("utf-8", "replace")
        if exc.code == 404 and allow_missing:
            return None
        if exc.code == 401:
            sys.exit("401 鉴权失败：API key 无效。")
        if exc.code == 403:
            sys.exit("403 权限不足：这个 key 做不了这件事（换 key 或让用户提权），不要重试。")
        sys.exit("HTTP %s %s: %s" % (exc.code, endpoint, detail))
    except urllib.error.URLError as exc:
        sys.exit("网络错误：%s" % exc)


def _dump(obj):
    if isinstance(obj, (dict, list)):
        print(json.dumps(obj, ensure_ascii=False, indent=2))
    else:
        print(obj)


# ---------------------------------------------------------------- 读操作

def cmd_browse(args):
    _dump(_request("GET", "/api/fs/browse", {"path": args.path}))


def cmd_tree(args):
    _dump(_request("GET", "/api/fs/tree", {"path": args.path, "depth": args.depth}))


def cmd_info(args):
    _dump(_request("GET", "/api/fs/info", {"path": args.path}))


def cmd_content(args):
    query = {"path": args.path}
    if args.offset is not None:
        query["offset"] = args.offset
    if args.limit is not None:
        query["limit"] = args.limit
    _dump(_request("GET", "/api/fs/content", query))


def cmd_preview(args):
    _dump(_request("GET", "/api/fs/preview", {"path": args.path}))


def cmd_get(args):
    """把文件内容打到标准输出（只有正文，没有 JSON 外壳）。"""
    resp = _request("GET", "/api/fs/content", {"path": args.path}, allow_missing=True)
    if resp is None:
        sys.exit("文件不存在：%s" % args.path)
    sys.stdout.write(resp.get("content", "") if isinstance(resp, dict) else str(resp))


def cmd_units(args):
    """列出文本文件被切成的块（markdown 按章节，其它文本按行）。"""
    _dump(_request("GET", "/api/fs/units", {"path": args.path}))


def cmd_unit(args):
    """读其中一块。

    响应里有两个 hash：顶层的 hash 是整个文件的，unit.hash 才是这一块的。
    写回这一块要用 unit.hash —— 见 set-unit 命令的说明。
    """
    _dump(_request("GET", "/api/fs/unit", {"path": args.path, "id": args.id}))


def cmd_search(args):
    _dump(_request("GET", "/api/search/query", {"q": args.q}))


def cmd_search_content(args):
    """按内容全文搜索。

    参数必须放在 URL 上：放 body 会被服务器忽略，搜出来永远是空的。
    """
    query = {"q": args.q, "mode": args.mode, "top_k": args.top_k}
    _dump(_request("POST", "/api/search/hybrid", query=query))


def cmd_versions(args):
    """列出某个文件的历史版本（每次覆盖都会留一份快照）。"""
    _dump(_request("GET", "/api/fs/versions", {"path": args.path}))


def cmd_restore(args):
    """把某个历史版本恢复回去。"""
    query = {"path": args.path} if args.path else None
    _dump(_request("POST", "/api/fs/versions/%s/restore" % args.version_id, query=query))


def cmd_trash(args):
    """列出回收站。"""
    _dump(_request("GET", "/api/fs/trash"))


def cmd_download(args):
    result = _request("GET", "/api/fs/download", {"path": args.path},
                      raw=True, out=args.out)
    _dump(result)


def cmd_zip(args):
    result = _request("GET", "/api/fs/download-zip", {"path": args.path},
                      raw=True, out=args.out)
    _dump(result)


# ---------------------------------------------------------------- 写操作

def _upload_bytes(remote_dir, filename, payload, ctype=None, overwrite="never"):
    """把一段字节以 filename 上传到 remote_dir。"""
    ctype = ctype or mimetypes.guess_type(filename)[0] or "application/octet-stream"
    boundary = "----sfm" + uuid.uuid4().hex
    # 服务端只认朴素的 filename="..."；用 RFC 5987 的 filename* 会被忽略（count 0）
    # 裸 UTF-8 字节写在 header 里，服务端能正确还原中文名
    body = (
        ("--%s\r\n" % boundary).encode()
        + ('Content-Disposition: form-data; name="files"; filename="%s"\r\n' % filename).encode("utf-8")
        + ("Content-Type: %s\r\n\r\n" % ctype).encode()
        + payload + b"\r\n"
        + ("--%s--\r\n" % boundary).encode()
    )
    url = BASE_URL + "/api/fs/upload?" + urllib.parse.urlencode(
        {"path": remote_dir, "overwrite": overwrite})
    req = urllib.request.Request(url, data=body, method="POST", headers={
        "X-API-Key": API_KEY,
        "Content-Type": "multipart/form-data; boundary=" + boundary,
    })
    try:
        with urllib.request.urlopen(req, timeout=600) as resp:
            return json.loads(resp.read().decode("utf-8", "replace"))
    except urllib.error.HTTPError as exc:
        sys.exit("HTTP %s: %s" % (exc.code, exc.read().decode("utf-8", "replace")))


def cmd_upload(args):
    """multipart 上传。字段名必须是 files。"""
    for local in args.local:
        if not os.path.isfile(local):
            sys.exit("本地文件不存在：%s" % local)
        name = os.path.basename(local)
        with open(local, "rb") as fh:
            payload = fh.read()
        _dump(_upload_bytes(args.remote_dir, name, payload, overwrite=args.overwrite))


def _text_arg(args):
    """正文从 --text 来，或从一个本地文件来。"""
    if args.text is not None:
        return args.text
    with open(args.file, encoding="utf-8") as fh:
        return fh.read()


def cmd_append(args):
    """往远端文件末尾追加一段内容。文件不存在则创建。"""
    _dump(_request("POST", "/api/fs/content/append", query={"path": args.path},
                   body={"text": _text_arg(args)}))


def cmd_write(args):
    """整份改写一个文本文件（PUT /api/fs/content）。"""
    body = {"text": _text_arg(args)}
    if args.if_match:
        body["if_match"] = args.if_match
    _dump(_request("PUT", "/api/fs/content", query={"path": args.path}, body=body))


def cmd_patch(args):
    """改一段文本（PATCH /api/fs/content，offset/length 按字符计）。"""
    query = {"path": args.path, "offset": args.offset}
    if args.length is not None:
        query["length"] = args.length
    body = {"text": _text_arg(args)}
    if args.if_match:
        body["if_match"] = args.if_match
    _dump(_request("PATCH", "/api/fs/content", query=query, body=body))


def cmd_set_unit(args):
    """改其中一块（PUT /api/fs/unit）。

    两件事容易搞错：

    1. --if-match 要用「这一块自己的 hash」，不是整个文件的 hash。
       GET /api/fs/unit 返回的 unit.hash 才是对的；顶层的 hash 是文件的。
       用错了不是「没检查到冲突」，而是永远 409，而且报错会说是「有人改过了」，
       把你引向错误的方向。

    2. --text 只放正文，不含标题行。带了标题会把标题写重。
       GET /api/fs/unit 返回的 body 是不含标题的那份，改它再传。
    """
    body = {"text": _text_arg(args)}
    if args.if_match:
        body["if_match"] = args.if_match
    _dump(_request("PUT", "/api/fs/unit", query={"path": args.path, "id": args.id},
                   body=body))


def cmd_append_unit(args):
    """在某一块末尾追加（POST /api/fs/unit）。

    直接接在正文末尾，不加分隔符。要换行自己带上 \\n。
    """
    body = {"text": _text_arg(args)}
    if args.if_match:
        body["if_match"] = args.if_match
    _dump(_request("POST", "/api/fs/unit", query={"path": args.path, "id": args.id},
                   body=body))


def cmd_mkdir(args):
    _dump(_request("POST", "/api/fs/create_folder",
                   body={"path": args.parent, "name": args.name}))


def cmd_move(args):
    _dump(_request("POST", "/api/fs/move", body={"src": args.src, "dest": args.dest}))


def cmd_copy(args):
    body = {"src": args.src, "dest": args.dest, "overwrite": args.overwrite}
    _dump(_request("POST", "/api/fs/copy", body=body))


def cmd_rm(args):
    _dump(_request("POST", "/api/fs/delete",
                   body={"path": args.path, "permanent": args.permanent}))


# ---------------------------------------------------------------- 辅助

def cmd_enc(args):
    """把路径编码成可直接塞进 curl URL 的形式。"""
    print(urllib.parse.quote(args.path, safe=""))


def main():
    parser = argparse.ArgumentParser(prog="sfm.py", description="SimpleFileManager 网盘客户端")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p = sub.add_parser("browse", help="列目录")
    p.add_argument("path")
    p.set_defaults(func=cmd_browse)

    p = sub.add_parser("tree", help="看目录树")
    p.add_argument("path", nargs="?", default="/")
    p.add_argument("--depth", type=int, default=2)
    p.set_defaults(func=cmd_tree)

    p = sub.add_parser("info", help="查文件信息")
    p.add_argument("path")
    p.set_defaults(func=cmd_info)

    p = sub.add_parser("content", help="读文本内容")
    p.add_argument("path")
    p.add_argument("--offset", type=int)
    p.add_argument("--limit", type=int)
    p.set_defaults(func=cmd_content)

    p = sub.add_parser("preview", help="预览文档正文")
    p.add_argument("path")
    p.set_defaults(func=cmd_preview)

    p = sub.add_parser("get", help="把文本文件内容打到标准输出")
    p.add_argument("path")
    p.set_defaults(func=cmd_get)

    p = sub.add_parser("units", help="列出文件被切成的块（markdown 按章节）")
    p.add_argument("path")
    p.set_defaults(func=cmd_units)

    p = sub.add_parser("unit", help="读其中一块")
    p.add_argument("path")
    p.add_argument("id", type=int)
    p.set_defaults(func=cmd_unit)

    p = sub.add_parser("search", help="按文件名搜索")
    p.add_argument("q")
    p.set_defaults(func=cmd_search)

    p = sub.add_parser("search-content", help="按内容全文搜索（需服务器已建索引）")
    p.add_argument("q")
    p.add_argument("--mode", default="keyword", choices=["keyword", "hybrid"])
    p.add_argument("--top_k", type=int, default=12)
    p.set_defaults(func=cmd_search_content)

    p = sub.add_parser("versions", help="列出文件的历史版本")
    p.add_argument("path")
    p.set_defaults(func=cmd_versions)

    p = sub.add_parser("restore", help="恢复某个历史版本")
    p.add_argument("version_id", type=int)
    p.add_argument("--path", help="目标文件路径")
    p.set_defaults(func=cmd_restore)

    p = sub.add_parser("trash", help="列出回收站")
    p.set_defaults(func=cmd_trash)

    p = sub.add_parser("download", help="下载文件")
    p.add_argument("path")
    p.add_argument("out")
    p.set_defaults(func=cmd_download)

    p = sub.add_parser("zip", help="打包下载整个目录")
    p.add_argument("path")
    p.add_argument("out")
    p.set_defaults(func=cmd_zip)

    p = sub.add_parser("upload", help="上传文件")
    p.add_argument("local", nargs="+")
    p.add_argument("remote_dir")
    p.add_argument("--overwrite", choices=["never", "replace", "rename"], default="never",
                   help="同名时：never=拒绝(409)，replace=覆盖(旧文件留版本快照)，rename=自动改名")
    p.set_defaults(func=cmd_upload)

    p = sub.add_parser("append", help="往远端文件末尾追加内容")
    p.add_argument("path")
    p.add_argument("--text", help="要追加的文本")
    p.add_argument("--file", help="要追加的本地文本文件")
    p.set_defaults(func=cmd_append)

    p = sub.add_parser("write", help="整份改写一个文本文件")
    p.add_argument("path")
    p.add_argument("--text")
    p.add_argument("--file")
    p.add_argument("--if-match", dest="if_match", help="读到的 hash，用于防止覆盖别人的改动")
    p.set_defaults(func=cmd_write)

    p = sub.add_parser("patch", help="改一段文本（offset/length 按字符计）")
    p.add_argument("path")
    p.add_argument("--offset", type=int, required=True)
    p.add_argument("--length", type=int)
    p.add_argument("--text")
    p.add_argument("--file")
    p.add_argument("--if-match", dest="if_match")
    p.set_defaults(func=cmd_patch)

    p = sub.add_parser("set-unit", help="改其中一块")
    p.add_argument("path")
    p.add_argument("id", type=int)
    p.add_argument("--text")
    p.add_argument("--file")
    p.add_argument("--if-match", dest="if_match",
                   help="这一块自己的 hash（GET /api/fs/unit 返回的 unit.hash），不是文件的 hash")
    p.set_defaults(func=cmd_set_unit)

    p = sub.add_parser("append-unit", help="在某一块末尾追加")
    p.add_argument("path")
    p.add_argument("id", type=int)
    p.add_argument("--text")
    p.add_argument("--file")
    p.add_argument("--if-match", dest="if_match")
    p.set_defaults(func=cmd_append_unit)

    p = sub.add_parser("mkdir", help="新建文件夹")
    p.add_argument("parent")
    p.add_argument("name")
    p.set_defaults(func=cmd_mkdir)

    p = sub.add_parser("move", help="移动或重命名")
    p.add_argument("src")
    p.add_argument("dest")
    p.set_defaults(func=cmd_move)

    p = sub.add_parser("copy", help="复制")
    p.add_argument("src")
    p.add_argument("dest")
    p.add_argument("--overwrite", choices=["never", "replace", "rename"], default="never",
                   help="目标已存在时：never=拒绝(409)，replace=覆盖，rename=自动改名")
    p.set_defaults(func=cmd_copy)

    p = sub.add_parser("rm", help="删除（默认进回收站）")
    p.add_argument("path")
    p.add_argument("--permanent", action="store_true", help="彻底删除，不进回收站（需要管理员给这把 key 开「允许永久删除」）")
    p.set_defaults(func=cmd_rm)

    p = sub.add_parser("enc", help="路径 URL 编码")
    p.add_argument("path")
    p.set_defaults(func=cmd_enc)

    args = parser.parse_args()
    args.func(args)


if __name__ == "__main__":
    main()
