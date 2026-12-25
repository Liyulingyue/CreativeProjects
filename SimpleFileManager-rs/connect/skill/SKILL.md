---
name: sfm-netdisk
description: 访问 SimpleFileManager 网盘（HTTP 文件管家，像网络文件夹一样读写远端文件）。当用户要把文件上传/下载到网盘、列出或整理网盘目录、按名字或内容找远端文件、读取网盘上的文本或文档（PDF/Word/Excel/PPT）正文、批量打包下载目录、增改远端文本文件时使用。触发词：网盘、SimpleFileManager、sfm、上传到网盘、网盘文件、远端文件、存储根目录。
---

# SimpleFileManager 网盘（HTTP 直连）

一个用 HTTP 访问的网盘：路径是一棵目录树，所有操作都是 HTTP 接口，不需要 SDK、不需要装任何东西。

## 地址与密钥

这两个值在 `config.json` 里（跟本文件同目录），也可以用环境变量覆盖：

- `config.json` 里的 `base_url`：网盘地址，例如 `http://你的网盘地址:端口`
- `config.json` 里的 `api_key`：密钥，例如 `sfm_...`
- 环境变量 `SFM_BASE_URL` / `SFM_API_KEY` 优先级更高

每次请求带一个请求头，二选一：

```
Authorization: Bearer sfm_...
X-API-Key: sfm_...
```

**不要把密钥放进 URL 的查询参数**——会落进访问日志。

## 路径规则

- 所有路径都相对存储根目录 `"/"`，且是绝对路径：`/文档/报告.pdf`。
- 中文和空格需要 URL 编码（`encodeURIComponent` / `urllib.parse.quote`）。
- 用 `scripts/sfm.py` 或 `scripts/sfm.sh` 时编码已自动处理，直接写中文路径即可。

## 首选：命令行客户端

`scripts/sfm.py` 只依赖 Python 标准库，`scripts/sfm.sh` 是 Git Bash 包装（解决下面的 MSYS 路径坑）。

```bash
cd scripts

# ---- 读 ----
bash sfm.sh browse /                  # 列目录
bash sfm.sh tree / --depth 3          # 看目录树
bash sfm.sh info "/文档/报告.pdf"      # 文件信息（大小/时间/mime）
bash sfm.sh get "/笔记.md"             # 文本内容打到标准输出（无 JSON 外壳）
bash sfm.sh content "/笔记.md"         # 读文本内容（JSON，含 hash，可加 --offset --limit 分页）
bash sfm.sh preview "/报告.docx"       # 抽文档正文（PDF/Word/Excel/PPT）
bash sfm.sh units "/笔记.md"           # 看文件被切成几块（markdown 按章节）
bash sfm.sh unit "/笔记.md" 2          # 读第 2 块
bash sfm.sh search "报告"              # 按文件名搜索
bash sfm.sh search-content "牛肉"      # 按文件内容搜索（需服务器已建索引）

# ---- 写文本（服务端直接改，不用下载再传）----
bash sfm.sh append "/健康档案/饮食记录.md" --text "## 新的一节"    # 末尾追加
bash sfm.sh write "/笔记.md" --text "整份新内容"                   # 整份改写
bash sfm.sh patch "/笔记.md" --offset 10 --length 5 --text "XY"    # 改一段（字符计）
bash sfm.sh set-unit "/笔记.md" 2 --text "这一节的新正文"          # 改其中一节
bash sfm.sh append-unit "/笔记.md" 2 --text "追加到这节末尾"        # 往某一节末尾追加

# ---- 文件操作 ----
bash sfm.sh download "/报告.pdf" ./报告.pdf
bash sfm.sh zip "/文档" ./文档.zip      # 打包下载整个目录
bash sfm.sh upload ./报告.pdf "/收件箱"  # 上传（可多个本地文件）
bash sfm.sh mkdir / "新目录"
bash sfm.sh move "/a.pdf" "/b/a.pdf"    # 移动/重命名
bash sfm.sh copy "/a.pdf" "/b/a.pdf"
bash sfm.sh rm "/a.pdf"                # 删除（默认进回收站）
bash sfm.sh rm "/a.pdf" --permanent    # 彻底删除（需要管理员给这把 key 开「允许永久删除」，否则 403）
bash sfm.sh versions "/健康档案/饮食记录.md"   # 历史版本
bash sfm.sh restore 3 --path "/健康档案/饮食记录.md"   # 回滚到某一版
```

不用 bash 时直接 `python scripts/sfm.py <命令> ...`，但**远端路径参数要自己避开 MSYS 转换**（见下）。

## Windows / Git Bash 的坑（实测，必读）

MSYS 会把命令行里以 `/` 开头的参数当 Windows 路径转换：

- `python sfm.py browse /` → 服务端收到 `/C:/Program Files/Git` → 报「找不到这个路径」。
- `curl -d '{"name":"测试目录"}'` → 参数被转成 ANSI 码页 → 服务端报 `invalid unicode code point`。

对策：

1. **优先用 `bash sfm.sh ...`**——脚本里已 `MSYS_NO_PATHCONV=1` 关闭转换，并对本地文件路径用 `cygpath -w` 转回 Windows 形式。
2. 直接用 curl 时，**JSON body 写进文件**再用 `--data-binary @file`；查询串里的中文要预先百分号编码成纯 ASCII。
3. `python sfm.py` 直调时先 `export MSYS_NO_PATHCONV=1`。

## 完整 HTTP 接口

### 读

| 做什么 | 请求 |
| --- | --- |
| 列目录 | `GET /api/fs/browse?path=/文档` |
| 看目录结构 | `GET /api/fs/tree?path=/&depth=2` |
| 查文件信息 | `GET /api/fs/info?path=/报告.pdf` |
| 读文本内容 | `GET /api/fs/content?path=/笔记.md&offset=0&limit=50000` |
| 看文件切成几块 | `GET /api/fs/units?path=/笔记.md` |
| 读其中一块 | `GET /api/fs/unit?path=/笔记.md&id=2` |
| 预览文档（PDF/Word/Excel/PPT 抽正文） | `GET /api/fs/preview?path=/报告.docx` |
| 下载文件 | `GET /api/fs/download?path=/报告.pdf` |
| 打包下载整个目录 | `GET /api/fs/download-zip?path=/文档` |
| 历史版本 | `GET /api/fs/versions?path=/笔记.md` |
| 回收站 | `GET /api/fs/trash` |
| 按文件名找 | `GET /api/search/query?q=关键词` |
| 按内容全文搜 | `POST /api/search/hybrid?q=关键词&mode=keyword&top_k=12` |

### 写

| 做什么 | 请求 |
| --- | --- |
| 整份改写文本文件 | `PUT /api/fs/content?path=/笔记.md {"text":"…"}` |
| 改一段文本（offset/length 按字符计） | `PATCH /api/fs/content?path=/笔记.md&offset=0&length=5 {"text":"…"}` |
| 在文件末尾追加 | `POST /api/fs/content/append?path=/笔记.md {"text":"…"}` |
| 改其中一块 | `PUT /api/fs/unit?path=/笔记.md&id=2 {"text":"…"}` |
| 在某一块末尾追加 | `POST /api/fs/unit?path=/笔记.md&id=2 {"text":"…"}` |
| 还原某个历史版本 | `POST /api/fs/versions/{id}/restore?path=/笔记.md` |
| 上传文件 | `POST /api/fs/upload?path=/ （multipart，字段名 files）` |
| 新建文件夹 | `POST /api/fs/create_folder {"path":"/","name":"新目录"}` |
| 移动或重命名 | `POST /api/fs/move {"src":"/a.pdf","dest":"/b/a.pdf"}` |
| 复制 | `POST /api/fs/copy {"src":"/a.pdf","dest":"/b/a.pdf","overwrite":"never"}` |
| 删除（默认进回收站） | `POST /api/fs/delete {"path":"/a.pdf","permanent":false}` |

## 改文本的规矩（实测，踩过坑）

- **偏移量按字符数，不是字节**。一个汉字算一个字。
- **只能改文本文件**。图片、PDF、Word 那些只能整份取整份存。
- **写入的文件必须是 UTF-8**，不是的话服务器会拒绝（400）。
- **改之前先读，把读到的 hash 带上**（`if_match`）。别人在你之前改过同一个文件时会返回 409 并且不写任何东西。

### 写「其中一块」时的两条硬规矩

**一、`if_match` 要用这一块自己的 hash，不是整个文件的 hash。**

`GET /api/fs/units` 返回里有两个 hash：

```json
{
  "hash": "cd59dec8…",              ← 整个文件的 hash
  "units": [
    { "id": 1, "hash": "020ec8c9…" }, ← 每一块自己的 hash
    { "id": 2, "hash": "fdb0298e…" }
  ]
}
```

改第 2 块要带 `units[1].hash`（或 `GET /api/fs/unit` 返回的 `unit.hash`）。

**带错的后果不是「没检查到冲突」，而是永远 409**：

```
拿文件的 hash 写单元 → 409「这一块在你读之后被人改过了。你手上的是 cd59dec8…，现在是 fdb0298e…」
拿这一块自己的 hash  → 200
```

那条报错会把你引向完全错误的方向——不是「你拿错了 hash」，而是「有人改过了」。重新读一次还是拿同一个 hash，会一直转下去。

**二、`text` 是那一节的正文，不含标题行。**

`PUT /api/fs/unit` 的 `text` 只放正文。传完整小节（含 `## 标题`）会把标题写进正文，服务器重新解析时标题会重复一次：

```
正确：{"text":"新的正文"}              → 正文换了，标题还是原来的
错误：{"text":"## 标题\n新的正文"}       → 文件里变成两个 "## 标题"
```

正确做法：先 `GET /api/fs/unit` 拿到 `text`（含标题）和 `body`（不含标题），改 `body` 再传。

### 追加到某一块末尾

`POST /api/fs/unit`（追加）直接接在正文末尾，**不加分隔符**。要换行自己带上 `\n`。

### 条件写（if_match）实测

```
GET /api/fs/unit?path=/笔记.md&id=2
→ {"body":"内容一", "text":"## 第一节\n内容一",
   "unit":{...,"hash":"b9fb25c3..."}, "hash":"34129e22..."}

PUT /api/fs/unit?path=/笔记.md&id=2  {"text":"新正文","if_match":"b9fb25c3..."}
→ 200 {"chars":30,"hash":"ea84e4e9..."}

# 再用同一个旧 hash 写 → 409
{"detail":"这一块在你读之后被人改过了。你手上的是 b9fb25c3...，现在是 3734ebc5...。重新读一次再写。"}
```

不带 hash 也能写，只是变成「谁最后写谁赢」。

## 内容搜索的两个要点

1. **参数必须放在 URL 上**，放 body 会被忽略，搜出来永远是空的
   （body 传法返回 `{"items":[],"query":"","total":0}`）。
2. **走服务器的内容索引**，服务器没建过索引就搜不到东西。索引只能由管理员触发
   （`POST /api/settings/auto_index/run` 需要 admin scope，普通 key 是 403）。

```bash
# 搜内容：参数在 URL 上
curl -X POST -H "X-API-Key: sfm_xxx" \
  "http://你的网盘地址:端口/api/search/hybrid?q=%E7%89%9B%E8%82%89&mode=keyword&top_k=12"
```

`mode=keyword` 走全文索引；`mode=hybrid` 还要向量服务，没配 embedding 时会返回
`semantic_error: "还没有配置向量服务，语义搜索没有运行"`，但 keyword 部分照常工作。

## 怎么改远端文件：选对接口

**服务端直接支持改文本，不必再「下载 → 改 → 传回」。**

| 你想干什么 | 用哪条 | 传了多少 |
| --- | --- | --- |
| 往文件末尾加一段 | `append` | 只传新增的那段 |
| 改文件中间的一处 | `patch --offset --length` | 只传改动的那几个字符 |
| 改某个章节 | `units` 找 id → `set-unit` | 只传那一节的正文 |
| 往某个章节末尾加 | `append-unit` | 只传新增的那段 |
| 整份替换 | `write` | 全文 |
| 改二进制（PDF/图片） | 只能整份上传 | 全文 |

**每次写入服务端都会自动留版本快照**，备注会写明是哪种操作
（「被接口整份改写」「被接口在末尾追加了一段」「被接口改了第 16 块」）。

## 同名冲突：never / replace / rename

服务端**默认不覆盖**。`upload` 和 `copy` 都接受 `overwrite` 参数，取值只有三个：

| 取值 | 行为 |
| --- | --- |
| `never`（默认） | 拒绝，返回 **409**「XXX 已经存在」，附带已存在文件的 name/size/modified |
| `replace` | 覆盖。旧文件先做版本快照（可撤销），目录不能用文件替换（409） |
| `rename` | 自动改名（`饮食记录(1).md`），不覆盖 |

`move` **没有** overwrite 参数，目标存在一律 409。

## 兜底：版本快照与回收站

改坏文件有后门：

```bash
bash sfm.sh versions "/健康档案/饮食记录.md"     # 列出快照（含 id、大小、note）
bash sfm.sh restore 3 --path "/健康档案/饮食记录.md"   # 回滚
```

删错文件也有兜底：`rm` 默认进回收站，`GET /api/fs/trash` 能看到条目（含原始路径、删除时间），
`POST /api/fs/trash/{entry_id}/restore` 能还原。

**实测：`restore` 能完整还原被写坏的文本**——曾因给 `set-unit` 传了含标题的正文
导致标题重复，用 `restore` 一条命令就回到干净状态。

## 实测行为

- **上传**：字段名必须是 `files`；目标目录不存在会返回「目标不是一个目录」，**不会自动建目录**——先 `create_folder`。
- **上传的中文文件名**：multipart 里要写朴素的 `filename="报告.txt"`（原始 UTF-8 字节）。用 RFC 5987 的 `filename*=UTF-8''` 服务端不认，会静默返回 `{"count":0,"uploaded":[]}`。
- **move 同时是重命名**（`src` → `dest` 改个名即可）。
- **copy** 带 `overwrite:"never"` 时目标已存在会返回「目标已经存在」（409）。
- **delete** `permanent:false` → 进回收站，返回值 `path` 是回收站条目 id（如 `20261222-081106-af9ba2`）；`permanent:true` → 彻底删除，不可恢复，而且默认 key 没有这个权限（403），要管理员在设置页打开「允许永久删除」。
- **content** 支持 `offset`/`limit` 分页，响应里的 `next_offset` 是下一页起点，`total_chars` 是总字符数；**响应里带 `hash`**。
- **preview** 对纯文本也可用，返回 `kind: "text"`；文档返回 `kind: "document"`，正文在 `content` 字段。
- **search/query** 是对文件名的子串匹配（大小写不敏感），目录也参与匹配。
- **browse** 响应里带 `disk`（总容量/已用/剩余）和 `thumbnail_token`。

## 错误处理

| 状态码 | 含义 | 处理 |
| --- | --- | --- |
| 401 | 密钥无效 | 换密钥，别重试 |
| 403 | 权限不足（这个 key 做不了这件事） | **停止重试**，告诉用户需要提权或换 key |
| 404 | 路径不存在 | 先 `browse`/`tree` 确认真实路径，别猜 |
| 409 | 冲突：同名存在，或 `if_match` 哈希过期 | 重新读一遍再写 |
| 400 | 请求体不合法（常见于中文被 ANSI 转码、或非 UTF-8） | 用 `--data-binary @file` 传 body |

## 注意

- 删除、覆盖会真的动用户的远端数据。批量操作前先 `browse` 确认目标路径。
- 用 `permanent:true` 前确认目标——那不进回收站；没被管理员授权时它会直接 403，不会误删。
- **测试新接口时用临时文件，别拿用户的真实档案试。** 写坏了虽然能 `restore`，但会产生一堆快照版本。
