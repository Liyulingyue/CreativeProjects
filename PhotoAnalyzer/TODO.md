# Thumbs 缓存优化待办

## 背景
当前缩略图缓存目录为 `data/thumbs`，默认会随着浏览图片数量持续增长，缺少容量治理和失效清理机制。

## 目标
- 控制缩略图缓存体积，避免无上限增长。
- 降低缩略图键冲突风险，避免不同目录图片出现串图。
- 提供可观测、可手动触发的清理能力。

## 范围
1. 缓存回收策略
- 支持按最大容量上限清理（例如默认 1GB，可配置）。
- 支持按 TTL 清理（例如默认 30 天，可配置）。
- 推荐优先实现 LRU（最近最少使用）策略。

2. 缩略图命名与键设计
- 由当前基于 `stem + size` 的命名改为基于“规范化绝对路径 + 文件大小 + 修改时间”计算哈希。
- 保留固定后缀（如 `.jpg`），便于工具识别。

3. 失效文件清理
- 当原图不存在时，缩略图可标记为失效并清理。
- 提供一次性全量扫描清理入口。

4. 运维与使用入口
- 增加手动清理接口（API）和前端按钮（设置页或缓存页）。
- 提供只统计不删除的 dry-run 模式。

## 验收标准
1. 容量受控
- 设置上限后，缓存目录体积稳定在上限附近（允许短时波动）。

2. 一致性
- 同名同大小但不同目录图片，不再出现缩略图冲突。

3. 可恢复性
- 删除缓存后再次浏览可自动重建，不影响主流程。

4. 可观测性
- 提供缓存统计信息：总文件数、总大小、最近清理时间、最近清理回收大小。

## 实施建议（分期）
1. P1（高优先）
- 键改为路径哈希。
- 增加最大容量 + LRU 清理。

2. P2
- 增加 TTL 清理。
- 增加失效原图检测与清理。

3. P3
- 前端可视化缓存管理页面与手动操作入口。

## 风险与注意事项
- Windows 与 Linux 路径规范化策略不同，哈希前需统一规则。
- 并发生成缩略图时要避免重复写入和竞争删除。
- 清理任务建议限速或分批，避免阻塞主请求。

## 前端交付方式：保留双重内嵌与 HTTP 服务

### 背景
当前 `rust/` crate 的 `embed-frontend` feature 会在编译时将前端 `dist/` 嵌入二进制，Tauri 也会把 `frontendDist` 打进自己的 bundle。桌面包里会存在两份同源前端资源，但这样可以同时保住 GUI 窗口和 HTTP 服务两条交付路径，且都不依赖额外的本地前端目录。

### 最终方案
- desktop 和 CLI 都保留前端内嵌，不再依赖运行时磁盘目录
- desktop 继续同时支持 GUI 启动和 HTTP 服务入口
- `--serve` 模式保持自包含，独立运行时不需要额外前端文件
- Tauri GUI 继续使用 `frontendDist`，保证桌面窗口路径稳定
- 代价：桌面发行物会有双重嵌入，但这是为了交付方式一致性和离线可用性

### 已完成改动
1. `rust/src/lib.rs`
   - 保持 `embed-frontend` 内嵌前端
   - 保持 `run_server()`、`spawn_server()`、`InProcessApi::new()` 的 HTTP 服务能力

2. `desktop/src/main.rs`
   - `--serve` 模式保留为 CLI 服务入口
   - `PHOTO_ANALYZER_EXPOSE_HTTP` 保留为桌面内置 HTTP 暴露模式
   - InProcess 模式保持 Tauri 自管前端

3. `desktop/Cargo.toml`
   - 启用 `embed-frontend` feature，确保桌面和 CLI 都能保持前端内嵌

### 验收标准
- `cargo build -p photo_analyzer --features embed-frontend`：独立 exe，内嵌前端，可局域网分享
- `cargo build -p photo_analyzer_tauri`：Tauri 桌面窗口 + HTTP 服务入口内嵌前端，可局域网分享
- 桌面发行物不依赖额外前端目录即可运行

### 实施分期
1. P1
   - 保持现有双重内嵌方案，统一说明与打包脚本

2. P2
   - 如需进一步减小体积，再评估是否拆分 GUI 和 CLI 产物

3. P3
   - 文档更新

## CLI 分发与安装体验

### 背景
`rust/` + `embed-frontend` 编译出的独立 exe 已具备完整能力：启动 HTTP 服务器、内嵌前端、自动打开浏览器、局域网可访问。但当前缺少 CLI 参数支持和分发渠道，无法实现 `curl/apt install photoanalyzer` → 命令行启动 → 浏览器访问的体验。

### 现状
- 独立 exe：支持 `--port`、`--host`、`--no-open` 等 CLI 参数，默认 `0.0.0.0:8001`，自动打开浏览器
- Tauri exe：保留 `--serve` 入口，无 `--serve` 则走 Tauri GUI
- Tauri HTTP 模式（`PHOTO_ANALYZER_EXPOSE_HTTP=1`）：随机端口（bind `:0`），绑定 `127.0.0.1`，仅本机可达

### 目标
- 支持 `photoanalyzer --port 8080 --host 0.0.0.0 --no-open` 等 CLI 参数
- 支持 `curl -fsSL .../install.sh | sh` 一键安装
- 支持 `apt install photoanalyzer`（.deb 包）
- 支持 Homebrew（macOS）
- 可选：systemd unit file 实现开机自启

### 改动范围
1. ~~`rust/Cargo.toml`~~ ✅ 已完成：增加 `clap` 依赖
2. ~~`rust/src/lib.rs`~~ ✅ 已完成：`CliArgs` 结构体 + `CliArgs::parse()`，`run_server()` 加 `host` 参数
3. ~~`rust/src/main.rs`~~ ✅ 已完成：调用 `CliArgs::parse()` 替代环境变量
4. ~~`desktop/src/main.rs`~~ ✅ 已完成：`--serve` 分发 + 复用 `CliArgs::parse()`
5. ~~`desktop/Cargo.toml`~~ ✅ 已完成：启用 `embed-frontend` feature + `tokio`
6. CI / GitHub Actions
   - 手动触发（`workflow_dispatch`），可选参数：构建目标（all / cli-only / tauri-only）
   - 跨平台构建矩阵：`x86_64-linux-gnu`、`x86_64-apple-darwin`、`x86_64-windows-msvc`
   - Linux runner 预装 `libwebkit2gtk-4.1-dev`（Tauri 需要）
   - 产物上传至 GitHub Release
   - ✅ 已完成：修复 rust-cache 路径（原指向不存在的 `desktop/src-tauri/target`，缓存从未命中）
   - ✅ 已完成：三个平台均构建 `rust/` 独立 CLI 并上传
7. 安装脚本
   - `install.sh`：检测平台 → 下载对应二进制 → 放入 `/usr/local/bin/`
8. 打包
   - `cargo deb` 生成 .deb
   - Homebrew formula
   - 可选：`.rpm`、`aur`

## CLI 能力补齐（2026-11-29）

### 问题

分发的 exe 之前只能当 GUI 应用用，CLI 能力没有真正交付出去：

- `desktop/src/main.rs` 用了 `windows_subsystem = "windows"`，进程被标记为 GUI 程序，
  **收不到控制台控制事件**。实测 `--serve` 起的服务 Ctrl+C 无效，只能开任务管理器杀进程。
- `desktop/src/main.rs` 只检测 `--serve` 一个 flag，其余参数静默丢弃，
  传 `analyze` 不会报错也不会执行，直接弹 GUI 窗口。
- 独立 CLI 产物（`rust/` crate）从来没被构建和分发过，CI 只 build Tauri。
- Rust 侧没有分析 CLI，所有分析逻辑封在 HTTP handler 里；
  Python 版有的断点续传 / JSONL 增量落盘在 Rust 重写时整个丢了。

### 方案：一个文件两种用法

Windows 上 GUI subsystem 与 console subsystem 各缺一半。最终方案两者兼得。

进一步地，**形态由「有没有交互式终端」决定，用途由「子命令」决定**：

| 环境 | GUI 形态 | CLI 形态 |
|---|---|---|
| 有交互式终端（cmd / PowerShell） | 后台运行，终端立即返回 | 前台运行，输出可见，Ctrl+C 有效 |
| 自建控制台（双击） | 释放控制台，无黑窗 | 释放控制台，输出转日志文件 |
| 无控制台（服务 / 计划任务） | 释放控制台，无黑窗 | 输出转日志文件 |

控制台归属用 `GetConsoleProcessList` 判断：只有自己 → 双击场景 → 释放；
有其他进程 → 继承自用户终端 → 绝不动。

排除的方案：GUI subsystem + `AttachConsole` —— 实测 `SetStdHandle` 在 GUI 进程里
持续失败，Rust `println!` 仍走旧句柄，不可靠。

### 改动

1. `rust/src/analysis.rs`（新增）：从 `handlers/analysis.rs` 抽出分析核心逻辑，
   HTTP handler 与 CLI 共用同一份实现。
2. `rust/src/cli.rs`（新增）：clap 子命令 `serve` / `analyze` / `dedup`；
   argv 归一化让旧的 `--serve` 写法继续可用。
3. `rust/src/console.rs`（新增）：终端检测、控制台释放、输出重定向、后台拉起 GUI。
4. `rust/src/handlers/dedup.rs`：抽出 `pub fn group_by_stem`，GUI 与 CLI 共用。
5. `rust/src/lib.rs`：`models` / `services` / `paths` / `handlers` 改为 `pub mod`。
6. `desktop/src/main.rs`：去掉 `windows_subsystem`，按终端环境决定形态。
7. `rust/src/main.rs`：统一分发，无 GUI 能力时降级为 `serve`。
8. `desktop/tauri.conf.json`：`mainBinaryName: "photoanalyzer"`，安装后文件名统一。
9. 删除 `rust/src/services/state.rs`：死代码（`services.rs` 优先于它被解析），
   且内含与现役定义冲突的旧版 `AppState`。

### 顺带修掉的缺陷

- **端口被占用时仍然打开浏览器**：`run_server` 原本先 `spawn` 打开浏览器的任务、
  后 `bind` 端口。端口被占用时 `bind` 失败、进程退出，但浏览器任务照样执行，
  于是浏览器打开一个连不上的页面（`ERR_CONNECTION_REFUSED`）。
  现在改成先 `bind` 成功再开浏览器。
- **`serve` 子命令不认 `PHOTO_ANALYZER_OPEN_BROWSER`**：只有不带参数的降级路径认，
  `serve` 子命令只认 `--no-open`。现在统一。
- **不带子命令直接给路径会报错**：资源管理器「打开方式」会这样调用
  （`photoanalyzer.exe "D:\photos\a.jpg"`），原本报 `unrecognized subcommand`。
  现在接受路径参数并把它登记进目录列表。

### 验证

- PE subsystem 从 2（GUI）变为 3（console）
- Ctrl+Break 投递后干净退出（`0xC000013A`），修复前被忽略
- 双击场景枚举进程窗口：无控制台窗口残留
- 从 cmd 启动：用户终端未被隐藏，输出可见；跑 GUI 时 cmd 在 0.06s 内返回
- 端口被占用：浏览器不再打开（msedge 进程数不变）
- `PHOTO_ANALYZER_OPEN_BROWSER=false`：`serve` 子命令不再打开浏览器
- `analyze` 端到端跑通真实 API，产出 JSON / CSV / JSONL / checkpoint
- 断点续传：跳过已完成文件，且导出结果包含之前的记录
- `cargo test`：14/14 通过

### 已知限制

- ~~CLI 的 `dedup` 目前是简化版（按文件名分组），与 GUI 行为一致。~~
  真实的 EXIF 时间聚类 / pHash / embedding 引擎仍在 Python 的 `src/dedup/`，尚未移植到 Rust。

## 去重引擎移植（2026-12-04）

### 问题

GUI 的「重复组」显示 1517 组，全部是误报。根因是 `group_by_stem` 只按文件名主干分组，
不看目录也不看内容，而这批照片相机编号在三次拍摄间重置过：

| 目录 | 文件名范围 | JPG |
|---|---|---|
| 102EOSR7 | `635A8557`~`635A9999` | 1442 |
| 103EOSR7 | `635A0001`~`635A9999` | 1517 |
| 104EOSR7 | `635A0001`~`635A0084` | 84 |

重名交集 102∩103 = 1437、103∩104 = 80，合计正好 1517。
抽查 `635A0012.JPG`：两处分辨率、大小、md5 全不同。

更危险的是前端「删除选中」直接调 `deleteFile` 硬删且**没有确认** ——
点一下就会误删 1517 张照片。

### 移植内容

新增 `rust/src/dedup/`，移植 Python 侧 `src/dedup/` 的两个阶段：

- `exif.rs` —— EXIF 时间聚类（`DateTimeOriginal` + Make + Model，窗口 5s）
- `hash.rs` —— pHash / aHash / dHash + 2D DCT + 2/3 投票
- `family.rs` —— 文件族与 siblings
- `cache.rs` —— 特征缓存（sha256 键，与 Python 互通）
- `mod.rs` —— 顺序瀑布管线

依赖：`kamadak-exif`（EXIF 解析）、`sha2`（缓存键）、`rayon`（并行提取）。

### 顺带修掉的 Python 侧 bug

1. `_get_stem` 只取文件名主干、不含目录 —— 文件族跨目录串。改成 `(父目录, 主干)`。
2. `_get_all_siblings` 包含自身 —— 前端显示 `siblings.length + 1` 会多算 1。改成排除自身。
3. Rust 缓存键用 `DefaultHasher`（SipHash，跨 Rust 版本不稳定），
   与 Python 的 `sha256[:16]` 互不相通；且浮点格式化不同（`1730000000.0` vs `1730000000`）。
   统一成 sha256 + `{:?}`。

### 验证

- `cargo test` 54/54 通过（新增 30+ 个去重相关测试）
- **与 Python `imagehash` 4.3.2 对拍**：9 个哈希里 8 个逐位相同，
  唯一差异是 dhash 的 1 位（缩放器差异），远低于阈值 5
- **EXIF 对拍**：时间、品牌、型号完全一致
- **真实数据**（`G:\合肥` 3043 张，17.9 秒跑完）：
  1517 个假分组 → 267 个真实分组（265 个 EXIF 连拍组 + 2 个 pHash 组）
  pHash 那两组是间隔 10s / 8s 的拍摄，超出 EXIF 窗口但画面相似度 93%~100%，
  正好验证了「顺序瀑布」的设计意图

### 已知限制

- embedding 阶段未移植（需 ONNX 运行时 + 约 350MB CLIP 权重），前端已标注「暂未实现」。
- 缩放器不逐位对齐 Pillow，Rust 与 Python 的哈希可能有细微差异。

### 删除安全

前端「删除选中」加了 `confirm()` 确认弹窗，显示待删数量与文件名，
并说明文件直接删除、不进回收站。

### 分发策略
| 平台 | 产物 | 安装方式 |
|---|---|---|
| Windows | Tauri 安装包（含 `--serve` CLI 模式） | 双击安装，能力最全 |
| macOS | Tauri DMG（含 `--serve` CLI 模式） | 双击安装 |
| Linux 桌面 | Tauri AppImage（可选） | 下载运行 |
| Linux 服务器 | 独立 CLI 二进制（`rust/` + `embed-frontend`，无 Tauri 依赖） | `apt`/`curl` 安装 |

### 验收标准
- `photoanalyzer` 启动后浏览器自动打开，局域网设备可通过 `http://<ip>:<port>` 访问
- `photoanalyzer --port 9000 --host 0.0.0.0 --no-open` 在 9000 端口启动，不自动打开浏览器
- `curl | sh` 一条命令完成安装
- `apt install photoanalyzer` 可用（至少 Ubuntu/Debian）

### 实施分期
1. ~~P1~~ ✅ 已完成
   - ~~CLI 参数解析（clap）~~
   - ~~`--port`、`--host`、`--no-open` 支持~~
   - ~~`--serve` 分发（desktop）~~
   - ~~`embed-frontend` 启用（desktop）~~

2. P2
   - GitHub Actions CI（`workflow_dispatch` 手动触发）跨平台构建 + Release
   - `install.sh` 安装脚本

3. P3
   - `.deb` 包 + apt 仓库
   - Homebrew formula
   - systemd unit file

## 可选扩展
- 支持按目录维度统计缓存占用。
- 支持按图片类型（jpg/png/webp）分组统计。
- 支持导出缓存诊断报告。
