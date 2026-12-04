# Scripts

这个目录放的是 PhotoAnalyzer 的打包脚本。

## 有哪些脚本

| 脚本 | 产物 | 说明 |
|---|---|---|
| `build_tauri_release.ps1` | `desktop/target/release/bundle/**` | 桌面应用（WebView 窗口）。**同时具备 GUI 和 CLI 两种用法** |
| `build_cli_release.ps1` | `rust/target/release/photo_analyzer.exe` | 纯命令行版本，不依赖 WebView，适合服务器环境 |

## 构建流程

两个脚本都是 2 步：

1. 构建前端资源
   - 在 `web/frontend` 下执行 `npm run build`
   - 生成 `web/frontend/dist`
2. 构建 Rust Release 可执行文件
   - `build_tauri_release.ps1` → 在 `desktop/` 下执行 `npm run tauri:build`
   - `build_cli_release.ps1` → 在 `rust/` 下执行 `cargo build --release --features embed-frontend`

任一步失败，脚本都会以非 0 状态退出。

## 行为说明

- 脚本通过 `Scripts/..` 自动推导项目根目录，所以从任意当前目录执行都可以。
- 前端构建必须先成功，否则不会继续 Rust 构建。
- Rust 构建使用 `--features embed-frontend`，会把前端 dist 打进二进制，
  因此运行时不需要额外的资源目录。
- Tauri 桌面版把后端库直接编进桌面壳进程，不额外复制 sidecar 可执行文件。

## 环境要求

- Node.js 和 npm 已安装，并在 PATH 中
- Rust 工具链已安装，并在 PATH 中（可用 cargo）
- 前端依赖已安装（`web/frontend/node_modules` 存在）

## 桌面版：一个文件，两种用法

`build_tauri_release.ps1` 产出的安装包里有**一个**可执行文件，两种方式都能用：

```powershell
# 1. 双击 / 直接运行 → 图形界面
photoanalyzer.exe

# 2. 命令行 → 子命令
photoanalyzer.exe serve --port 8001 --no-open
photoanalyzer.exe analyze "D:\photos" --csv
photoanalyzer.exe dedup "D:\photos"
```

Release 构建用的是 console subsystem，GUI 模式启动时会主动释放自建的控制台，
所以双击不会留黑窗；同时命令行下 Ctrl+C 能正常停掉服务。

## 纯 CLI 版

`build_cli_release.ps1` 产出的是没有图形界面能力的版本：

```powershell
# 不带子命令运行时退化为启动 HTTP 服务
photo_analyzer.exe serve --port 8001
```

适合 Linux 服务器等没有图形环境的场合（不依赖 webkit2gtk）。

## 典型发版流程

1. 打开终端并进入 `PhotoAnalyzer/Scripts`
2. 执行 `.\build_tauri_release.ps1`（桌面版）或 `.\build_cli_release.ps1`（纯 CLI）
3. 等待出现 `Build complete`
4. 到对应的 `target/release` 下取产物

## 关于 BAT 注释的编码兼容

- Windows `cmd.exe` 对批处理文件编码比较敏感。
- 在某些代码页下，`.bat` 里的中文注释即使写在 `REM` 后面，也可能被误解析为命令片段，出现乱码报错。
- 因此本仓库里的 `.bat` 注释使用 ASCII，避免误解析。
- 中文说明优先放在本 README 和 `*.ps1` 里。
