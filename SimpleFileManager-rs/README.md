# SimpleFileManager-rs

SimpleFileManager 的 Rust 重写版：**一个单二进制、内嵌前端的 NAS 文件管理器**。模型、embedding、OCR 全部外接 HTTP 服务，二进制里不包含任何 Python、ONNX 或向量数据库运行时。

> 目标不是把 Python 代码逐行翻译过来，而是把边界重新划清：
> **网盘核心留在 Rust 里，AI 能力通过 HTTP 接出去。**

---

## 当前状态

### 已经可用

| 能力 | 状态 |
|---|---|
| 登录 / 用户 / 管理员 / 目录权限 | ✅ |
| API Token（read / write / admin + 吊销） | ✅ |
| 文件浏览、目录树、三种视图 | ✅ |
| 新建、移动、复制、重命名、删除 | ✅ |
| 拖拽移动（文件夹 / ".." 上层 / 面包屑任一层 / 目录树） | ✅ |
| 分片上传（断点续传、同名冲突三选一） | ✅ |
| 单请求上传（multipart） | ✅ |
| 下载、Range 断点续传、目录 zip 打包 | ✅ |
| 图片缩略图（服务端生成并缓存） | ✅ |
| 回收站（删除、还原、彻底删除、清空、保留期） | ✅ |
| 版本历史（覆盖前自动留底、还原、删除） | ✅ |
| 收藏 | ✅ |
| 共享链接（密码、有效期、下载次数、目录分享） | ✅ |
| 文件名搜索 | ✅ |
| 全文索引 + FTS5 trigram 关键词检索 | ✅ |
| 文本 / PDF / DOCX / XLSX / PPTX 抽取与预览 | ✅ |
| 重复文件检测与一键清理 | ✅ |
| 外接 LLM / Embedding / 图片 Embedding / OCR 客户端 | ✅ |
| RAG 检索问答（非流式 + SSE） | ✅ |
| Agent 对话 + 工具循环（9 个基础工具 + 技能写工具） | ✅ |
| Agent 真流式输出 / 停止并保存半截回答 | ✅ |
| 上下文预算与自动摘要压缩 | ✅ |
| 内置技能（整理 / 去重 / 摘要 / 找旧文件） | ✅ |
| 自定义技能 / 资源文件 / ZIP 导入 | ✅ |
| Bash 沙箱（`run_command` + bwrap） | ✅ |
| 计划审批（创建 / 批准 / 驳回 / 执行 / 日志） | ✅ 基础版 |
| 知识日报（生成 / 列表 / 查看） | ✅ 基础版 |
| 目录快照与对比 | ✅ 基础版 |
| 冷备（增量镜像到另一块盘 + 手动可选文件夹/定时触发） | ✅ |
| 前端内嵌进二进制 | ✅ |
| Markdown 里的 mermaid 图渲染（预览 .md 和对话里都出图） | ✅ |
| API Token 调用说明（[docs/api-tokens.md](docs/api-tokens.md)） | ✅ |
| 文本分段读写（按字符区间 / 按 markdown 章节，带乐观锁）（[docs/api-content.md](docs/api-content.md)） | ✅ |
| Agent / 技能说明（[docs/agent-skills.md](docs/agent-skills.md)） | ✅ |
| 待定的事（还没决定要不要做的，[docs/todo.md](docs/todo.md)） | 📝 |
| 单容器 Docker 部署 | ✅ |

### 还没做 / 下一步

- **图片索引 / OCR 不做时间窗口调度**：两者都在外部服务里跑，不占本机推理资源；保留手动「开始索引 / 开始识别」即可。
- **Bash 沙箱依赖系统 bubblewrap**：Ubuntu 24.04 需要安装仓库里的 `deploy/apparmor.d/bwrap` profile；没有它时 `run_command` 会拒绝执行，不会无沙箱运行。
- **自动日报调度**：手动生成已可用，定时/间隔调度未接。
- **索引监听**：当前是轮询扫描；`notify` 文件系统事件监听待接。
- **还没决定要不要做的**，都记在 [docs/todo.md](docs/todo.md) 里（比如普通账号的
  回收站要不要也按路径权限隔离）；决定了就从那份清单里划掉。
- **旧数据迁移工具**：SQLite schema 是新的统一 `app.db`，旧 Python 版的 `users.db` / `shares.db` / `versions.db` 等还没有导入脚本。

---

## 为什么这样切

原 Python 版的 AI 其实已经大部分外接：

- LLM：OpenAI 兼容 HTTP
- 文本 embedding：OpenAI 兼容 HTTP
- 图片 embedding：jina 服务 HTTP
- OCR：唯一进程内 AI（RapidOCR + ONNX），而且渲染 PDF 已经依赖外部 poppler

所以 Rust 版只保留三件事：

```
浏览器
  │
  ▼
Rust axum :8080 ── 内嵌 React 静态资源
  ├── SQLite（用户/共享/回收站/版本/FTS5/向量）
  ├── 存储根目录
  ├── HTTP → LLM（chat）
  ├── HTTP → Embedding（文本）
  ├── HTTP → 图片 Embedding
  └── HTTP → OCR
```

没有 Python、没有 nginx、没有 LanceDB、没有 ONNX Runtime。

---

## 构建与运行

### 前置

- Rust 1.85+（开发时用 1.92）
- Node 20+（只用于构建前端）
- Linux 部署建议装 `poppler-utils`（PDF 文本抽取 / OCR 页渲染）
- `run_command` 需要 `bubblewrap`；Ubuntu 24.04 还要装仓库里的 AppArmor profile：
  ```bash
  sudo apt install bubblewrap
  sudo cp deploy/apparmor.d/bwrap /etc/apparmor.d/bwrap
  sudo apparmor_parser -r /etc/apparmor.d/bwrap
  ```
- Windows 开发可选装 poppler；没有时 PDF 会回退到纯 Rust 抽取器

### 本地构建

```bash
# 1. 前端
cd frontend
npm ci
npm run build

# 2. 后端（会把 frontend/dist 嵌进二进制）
cd ..
cargo build --release

# 3. 运行
cp .env.example .env        # 至少填 INIT_PASSWORD
./target/release/sfm-rs
# http://localhost:8080
```

开发模式：

```bash
# 终端 1：Rust，默认 8080
INIT_PASSWORD=test1234 cargo run

# 终端 2：Vite，代理到 8080
cd frontend && npm run dev
```

### Docker

```bash
cp .env.example .env
# 编辑 .env，至少设置 INIT_PASSWORD

# Agent 的「执行命令」工具要自己建一个 bubblewrap 沙箱，
# 这需要创建用户命名空间。docker 自带的 seccomp 和 AppArmor
# 都不允许，所以先装一次我们自己的 AppArmor profile。
# 装到 /etc/apparmor.d/ 里，机器重启时 apparmor 会自己加载它：
sudo cp docker/apparmor/sfm-rs /etc/apparmor.d/sfm-rs
sudo apparmor_parser -r /etc/apparmor.d/sfm-rs

docker compose up -d --build
# http://localhost:8080
```

数据在 `./data`，程序数据在 `./data/.simplefilemanager/`。

**两个 profile 是改过的，不是原样的 docker 默认值**：

| 文件 | 改了什么 | 为什么 |
|---|---|---|
| `docker/seccomp-sfm.json` | 放开了 `clone(CLONE_NEWUSER)`、`unshare`、`mount`、`pivot_root` | bubblewrap 靠用户命名空间搭沙箱；docker 默认只在有 `CAP_SYS_ADMIN` 时才放行，而这里恰好把所有 capability 都丢了 |
| `docker/apparmor/sfm-rs` | 加了 `userns`、`mount`、`pivot_root` | 同上。Ubuntu 24.04 的 `kernel.apparmor_restrict_unprivileged_userns=1` 会直接拒绝受限进程建用户命名空间 |

其余部分原样保留 docker 的规则：`/proc` 不可写、`/proc/kcore` 读不了、
`/sys/firmware` 写不了。容器本身仍然是**非 root、所有 capability 都丢弃、
不能提权**。

compose 里还有一条 `systempaths=unconfined`：docker 会给 `/proc` 盖上一层
屏蔽（`/proc/kcore`、`/proc/sys` 等），而 bubblewrap 要在沙箱里挂一个
干净的 `/proc`，被盖过的地方就挂不上。这条放开的是**容器这一层**的屏蔽，
容器内的写入限制由上面的 AppArmor profile 继续管着（实测容器内写
`/proc/sys/kernel/panic` 仍然是 Permission denied）。

> `docker compose` 需要 v2。机器上若只有老的 `docker-compose`（1.x），
> 它和新版 Docker API 不兼容，会报 `KeyError: 'ContainerConfig'`。

### systemd 常驻（裸机部署）

裸机长期跑建议交给 systemd，这样机器重启后服务会自己回来：

```bash
mkdir -p ~/.config
cp deploy/sfm-rs.env.example ~/.config/sfm-rs.env
chmod 600 ~/.config/sfm-rs.env     # 至少填 INIT_PASSWORD

# 改好 deploy/sfm-rs.service 里的 User / WorkingDirectory / ExecStart
sudo cp deploy/sfm-rs.service /etc/systemd/system/sfm-rs.service
sudo systemctl daemon-reload
sudo systemctl enable --now sfm-rs
sudo systemctl status sfm-rs
```

改完 `~/.config/sfm-rs.env` 后 `sudo systemctl restart sfm-rs` 生效。

> 用 tmux 拉起也可以，但机器重启后 tmux 会话就没了，服务不会自动恢复。

---

## 配置

完整列表见 `.env.example`。核心项：

| 变量 | 默认 | 说明 |
|---|---|---|
| `STORAGE_PATH` | `./data` | 用户文件根目录 |
| `SFM_BIND` | `0.0.0.0:8080` | 监听地址 |
| `INIT_PASSWORD` | 空 | 首次启动创建 `admin` 账号；生产必填 |
| `ALLOW_INSECURE_NO_AUTH` | `false` | 仅隔离开发使用 |
| `LLM_BASE_URL` | 空 | OpenAI 兼容 chat 地址，可带 `/v1/chat/completions` |
| `LLM_MODEL` | 空 | 模型名 |
| `EMBEDDING_BASE_URL` | 空 | OpenAI 兼容 `/v1/embeddings` |
| `EMBEDDING_MODEL` | 空 | 文本 embedding 模型 |
| `IMAGE_EMBEDDING_BASE_URL` | 空 | jina 风格图片服务 |
| `OCR_BASE_URL` | 空 | 外部 OCR 服务 |
| `SFM_DATA_DIR` | `<存储根>/.simplefilemanager` | 管理目录：数据库、设置、缩略图 |
| `SFM_BACKUP_ROOT` | 空 | 冷备目录的上一级：备份盘的挂载点。不写就是不许冷备 |
| `MAX_CHUNK_BYTES` | 16 MiB | 单个分片上限 |

这些是**部署级**的配置。其余（索引间隔、回收站保留天数、上下文预算、Agent 步数、
回复长度上限……）都在页面「设置」里改，运行时写入 `data/.simplefilemanager/settings.json`。
两处都写同一个数字，是"看起来能配、其实不生效"的来源，所以这里只保留一份。

其中一个值得单独说：**「不索引的目录」**（设置 → 索引与自动化）。写进去的目录
照常在网盘里，能浏览、能下载、能按文件名找到，只是扫描时连目录都不进——放档案、
放安装包、放模型权重这类地方，不必每次扫描都读一遍。写进去之前已有的索引条目
会在下一次扫描时清掉。

模型服务（LLM / 向量）在页面「设置 → 模型服务」里添加；写进 `llm_providers` 表后，
`LLM_BASE_URL` 这类环境变量只是没有 provider 时的兜底。

还有一个值得单独说：**冷备**（设置 → 冷备）。`SFM_BACKUP_ROOT` 说的是服务可以往
哪块盘上写冷备（备份盘的挂载点），页面只能在那个目录下面挑一个地方，随时可以改；
部署里不写这一行，页面上就会说「这台机器不允许冷备」。冷备是增量镜像：大小和时间
都对得上的文件不动，源里删掉的文件目标里也删掉，两边始终一样；三个数据库用
SQLite 自己的备份接口拍快照，不直接拷文件。删东西只发生在 `netdisk/` 和 `manager/`
这两个目录里面，源没有从头读完的时候一个都不删。页面上还能分开备：只想备文件
（每个月一百多 G）而不备那几兆的账号设置，把「管理数据」关掉就是了。
手动冷备时还可以只挑几个文件夹（「选择文件夹…」）：挑中的目录照常镜像，没挑的
目录在冷备盘上一动也不动；只备一部分不会重置自动冷备的间隔。
还能写一份**「要冷备的目录」清单**（设置 → 冷备）：清单为空就是整个网盘都备，
填了就只备这些目录，其余的不复制——一百多 G 的电影没人想要第二份，
用一条清单就能把它留在外面。回收站和旧版本默认跟着走（它们是出错之后的回头路）。

换一块备份盘是命令行的事（要 root：它要停服务、改单元）：

```sh
# 只改指向：新地方从零开始，旧的留在原处
sudo /opt/sfm-rs/sfm-rs migrate-backup /srv/sdc/backup --dry-run
sudo /opt/sfm-rs/sfm-rs migrate-backup /srv/sdc/backup

# 连现有的冷备一起搬过去（同盘是改名，跨盘是拷贝加校验）
sudo /opt/sfm-rs/sfm-rs migrate-backup /srv/sdc/backup --move

# 上一次冷备是什么时候、成了没有
/opt/sfm-rs/sfm-rs backup-status
```

---

## 给脚本 / CLI 的调用方式

不需要单独的 CLI 工具。签发 token 可以在页面上做（设置 → 安全 → API Token），
也可以用接口：

```bash
curl -X POST http://localhost:8080/api/auth/tokens   -H "Authorization: Bearer $SESSION"   -H 'Content-Type: application/json'   -d '{"name":"backup","scopes":["read"],"expires_days":365}'
```

之后用 `Authorization: Bearer sfm_...` 或 `X-API-Key: sfm_...` 调用所有接口。
完整的 curl 示例、scope 规则、分片上传和错误码见
[docs/api-tokens.md](docs/api-tokens.md)。

## 外部服务契约

### LLM（chat）

`POST {LLM_BASE_URL}`（如果只给到 `/v1` 或根地址，会自动补 `/v1/chat/completions`）

```json
{
  "model": "your-model",
  "messages": [{"role": "user", "content": "..."}],
  "temperature": 0.7,
  "stream": false
}
```

响应按 OpenAI 格式读取 `choices[0].message.content`。

### 文本 Embedding

`POST {EMBEDDING_BASE_URL}`（自动补 `/v1/embeddings`）

```json
{"model": "your-embedding-model", "input": ["text one", "text two"]}
```

响应：`{"data": [{"embedding": [...]}, ...]}`。

### 图片 Embedding（jina 风格）

- `GET {IMAGE_EMBEDDING_BASE_URL}/props` → `{"media_marker": "..."}`
- `POST {IMAGE_EMBEDDING_BASE_URL}/embeddings`

```json
{
  "content": [{
    "prompt_string": "<media_marker>",
    "multimodal_data": ["<base64 image>"]
  }]
}
```

响应：`[{"embedding": [[...]]}]`。

### OCR

当前 Rust 侧只约定一个很小的接口：

`POST {OCR_BASE_URL}/ocr`

```json
{"image_base64": "...", "lang": "ch"}
```

响应：

```json
{"text": "recognised words", "confidence": 0.93}
```

`confidence` 目前不强制；如果接 PaddleOCR-VL 之类的服务，在外面加一层适配即可。PDF 逐页渲染与队列在下一步接。

---

## 数据布局

```
<STORAGE_PATH>/
├── .simplefilemanager/
│   ├── app.db              # 用户/共享/回收站/版本/计划/日报/OCR/向量
│   ├── search.db           # FTS5 trigram 关键词索引
│   ├── file_index.db       # 文件清单（mtime/size/hash）
│   ├── settings.json
│   └── thumbnails/         # 缩略图缓存
├── .trash/                 # 回收站（每项一个目录 + meta.json）
├── .versions/blobs/        # 版本内容（按 SHA-256 去重）
├── .uploads/               # 分片上传暂存
└── 用户文件...
```

旧 Python 版的数据文件（`users.db`、`shares.db`、`versions.db`、`chat_history.db`、`file_index.db`、`search.db`、`ocr.db` 等）**不会自动导入**。如果要迁移现有部署，建议先只迁移用户文件（它们本来就是普通文件），账号/共享/版本历史用一次性脚本导入；向量需要按新 schema 重建。

数据库里记的路径都是**相对存储根目录的键**（`文档/报告/a.md`），不是主机上的绝对路径。
一个键在任何一台机器上都指着同一个文件，所以整个 `<STORAGE_PATH>` 打包带走，到哪儿解都还是同一份数据 ——
共享链接照样能用，版本历史还在，向量不用重新算。

---

## 打包与迁移

整个网盘就是一个目录。要搬家，打包这个目录就行：

```bash
# 停服务，避免打包到写了一半的数据库
sudo systemctl stop sfm-rs

# 打包
tar -czf sfm-data-$(date +%F).tar.gz -C /srv/sfm /srv/sfm/data

# 在新机器上解开
mkdir -p /srv/sfm/data && tar -xzf sfm-data-2026-12-21.tar.gz -C /srv/sfm/data --strip-components=1

# 把 STORAGE_PATH 指过去，然后启动
sudo systemctl start sfm-rs
```

`~/.config/sfm-rs.env` 里的 `STORAGE_PATH` 是**部署级**配置，不在打包范围内 —— 新机器上改这一行就行，
其余的（模型服务地址、key、设置、账号、共享、版本、索引、向量、回收站）全在目录里跟着走。

两个坑：

- **`.simplefilemanager/` 里是 SQLite 数据库。** 服务运行时它们是 WAL 模式，正在写的数据还在 `-wal` 文件里，
  所以一定要**先停服务再打包**。直接 `cp` 一个还在跑着的目录，拷出来的数据库可能少最后一笔。
- **版本历史的 blob 在 `.versions/blobs/`**，是按内容哈希存的，不是按文件名。删了它，版本记录还在，内容没了。

搬过去以后第一次启动时，服务会把旧版本写下的绝对路径改写成键（只改还在指向存储根目录的那些行），
所以从旧版本升级过来的数据也能直接搬。

---

## 安全

- 密码：PBKDF2-SHA256，100,000 轮
- 会话 token：随机 32 字节，存 SQLite，7 天有效
- 媒体 URL：HMAC-SHA256 短期 token（单文件 / 单目录）
- 共享链接：可设密码、有效期、下载次数；cookie 用 HMAC 签名
- 路径：`resolve_under_root` 拒绝绝对路径越界、`..`、符号链接逃逸
- 权限：管理员不受限；普通用户按「最精确的限制」生效；`read` 限制同时挡写
- CORS：默认放开（与原版一致）；生产建议放在反向代理后并收紧

---

## 测试

```bash
cargo test
```

已有单元测试覆盖：路径越界、虚拟路径、密码哈希、共享密码、分块。

前端沿用原项目的 Playwright 测试：

```bash
cd frontend
npm test
```

---

## 和原版的关系

原 `SimpleFileManager`（Python）保持不动，作为行为参考和 AI 版。这个目录是独立的 Rust 实现，API 路径与前端契约尽量保持一致，方便直接复用前端。

迁移策略是「边界重划」，不是「逐行翻译」：

1. 网盘核心先落地（已基本完成）
2. 搜索 / RAG / OCR / 图片搜索接外部服务（大部分完成）
3. Agent 工具循环、图片索引、OCR 队列、Skills 沙箱逐步补齐

---

## License

MIT
