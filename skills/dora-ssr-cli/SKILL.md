---
name: dora-ssr-cli
description: Use when developing, building, running, testing, or debugging Dora SSR game projects in this workspace on Linux (Ubuntu, apt install) — launching the engine, dora-ssr CLI (status/doctor/build/run/buildrun/stop), Web IDE connection, Lua/TS runtime gotchas, and marker-file validation. 触发词：Dora SSR、多萝、dora-ssr cli、Web IDE 8866。
---

# Dora SSR CLI（Linux Ubuntu / apt 环境已验证）

本 skill 记录的是在 **Linux（Ubuntu，apt 安装）** 环境实测过的 Dora SSR 操作事实。更完整的命令语义参考官方 skill：`references/Dora-SSR/skills/dora-cli-game-development/SKILL.md`（相对本仓库根）。

## 安装布局（Ubuntu，apt 安装）

- 引擎可执行文件：`/usr/bin/dora-ssr`（v1.10.2，apt 安装；官方文档里的 `Dora` 在 apt 安装下就是它）
- 引擎资源根：`/usr/share/dora-ssr`（`Script/`、`Audio/`、`Image/` 都直接在其下，**不带 `Assets` 一层**）
- 引擎写入路径（工作区）：`~/.local/share/IppClub/DoraSSR/` —— 游戏项目放这里，引擎的 Content 才能解析到
- Web IDE 服务：`http://localhost:8866`

## 启动引擎（一切 CLI 操作的前提）

CLI 是无头客户端，把命令转发给**正在运行的引擎**的 8866 端口；引擎没跑，一切 CLI 命令失败。从终端启动必须用：

```sh
env -u EGL_PLATFORM -u WAYLAND_DISPLAY nohup /usr/bin/dora-ssr --asset /usr/share/dora-ssr >/tmp/dora-ssr.log 2>&1 &
```

就绪判定（两条都满足才算起来了）：

```sh
ss -tln | grep 8866          # 端口监听
tail /tmp/dora-ssr.log       # 出现 "Dora Dora is ready!"
```

**两个已实测的启动失败模式：**

1. 不带 `--asset /usr/share/dora-ssr` 启动 → 引擎把当前目录当资源根，**静默卡死**：进程活着但 8866 永不监听，日志只有 `Content failed to get entry of .../Script/Lib/Dora/...`。`doctor --fix` 修不了这个（它修服务不修资源根）。
2. 终端会话带有 `EGL_PLATFORM=wayland` 环境变量时（实测的 Ubuntu 终端会话中存在该变量）→ 启动即 SIGSEGV，崩在 Mesa EGL 的 Wayland 路径。所以启动命令必须 `env -u EGL_PLATFORM`。Ubuntu GNOME 桌面图标启动不受此变量影响（gnome-shell 会话环境里没有它），但图标启动未验证 `--asset` 传参，优先用上面的命令。

## CLI 命令速查

所有命令统一加 `--asset /usr/share/dora-ssr`，并先清代理变量（代理会干扰 localhost 请求）：

```sh
D=/usr/bin/dora-ssr; A=/usr/share/dora-ssr
P=~/.local/share/IppClub/DoraSSR/<项目名>
CLIENV="env -u http_proxy -u https_proxy -u HTTP_PROXY -u HTTPS_PROXY -u ALL_PROXY -u all_proxy"

$CLIENV $D --asset $A cli status        # 只读快照：引擎版本、Web IDE 连接数、运行中的项目
$CLIENV $D --asset $A cli doctor        # 全面诊断（CLI/项目/服务）
$CLIENV $D --asset $A cli doctor --fix  # 修复本地服务（勿与 status 混用）
$CLIENV $D --asset $A cli ts install -p $P   # 装 TS 类型定义（写进项目 API/ 目录）
$CLIENV $D --asset $A cli build -p $P --lang ts   # 构建（lang: all|ts|yue|tl|xml|wa|yarn）
$CLIENV $D --asset $A cli run -p $P     # 运行
$CLIENV $D --asset $A cli buildrun -p $P
$CLIENV $D --asset $A cli stop          # 停止运行中的项目（不退出引擎）
$CLIENV $D --asset $A cli log -n 20     # 看引擎日志
$CLIENV $D --asset $A cli doc search "Sprite"  # 查 API 文档
```

注意：`build` 顶层成功也可能有逐文件失败，要看每条 `[info]/[error]` 行。

## TS/TSX 构建依赖 Web IDE 浏览器客户端（易踩）

`build --lang ts` 的编译发生在**浏览器端 Web IDE 客户端**里。`cli status` 显示 `Web IDE connected: no (0)` 时，TS 构建直接报 `Compilation failed. Web IDE not connected`。修复：在任意浏览器打开 http://localhost:8866 即可（Lua/Yue/Teal 构建不需要浏览器）。

## Lua 运行时语法坑

引擎 Lua 与 TS 绑定不同：TS 的 `Content.save(file, data)` 在 Lua 里是**冒号方法调用**：

```lua
local _ENV = Dora
Content:save("test.result", "passed")   -- ✔ 点号会报 "argument 1 is 'string', 'Content' expected"
```

单例类（Content、Director、App 等）一律冒号调用；写运行时代码只用 Dora API，禁止 DOM/Node.js/npm。

## 行为验证：标志文件模式（官方推荐）

不要靠看画面或 tail 日志判断游戏行为，用确定性标志文件：

```lua
local _ENV = Dora
Content:save("my-test.result", "running")
-- ... 场景逻辑 ...
Content:save("my-test.result", "passed")   -- 失败写 "failed: 原因"
```

跑完后轮询 `~/.local/share/IppClub/DoraSSR/my-test.result`，非 `passed` 或超时即失败。参考项目：`~/.local/share/IppClub/DoraSSR/hello`（Lua）与 `hello-ts`（TS），已在 Linux（Ubuntu/apt）环境于 2026-11-21 全链路验证通过。

## 排错顺序

1. CLI 报 JSON 解析错/空输出 → 先清代理变量重跑
2. `status` 看服务是否在、Web IDE 是否有客户端连接
3. 8866 没监听 → 引擎没起或起了没 `--asset`，按"启动引擎"一节重来
4. 启动即段错误 → `env -u EGL_PLATFORM`
5. TS 编译失败 "Web IDE not connected" → 开浏览器进 http://localhost:8866
6. 都正常但行为不对 → 标志文件验证，区分服务问题与代码问题

## TypeScript 运行时坑（Ubuntu/apt 环境实测，2026-11-22）

这几条会静默失败或编译期报错，逐条踩过：

1. **循环回调的返回值是反的**：`threadLoop` / `Node.loop` / `Node.schedule` 的回调**返回 `true` 表示停止，返回 `false` 才继续**。写成 `return frames < 4` 会在第一帧就停掉循环（症状：只执行一次、计数器停在 1、没有任何报错）。
2. **不支持相对路径 import**：报错 `Relative path imports ... are not supported. Please use the Lua style module path instead.`。正确写法是**相对项目根的斜杠路径**：`import { x } from "src/probe"`（编译成 `require("src.probe")`），不要写 `./src/probe`。
3. **键盘实例导出名是 `Keyboard`**：`import { Keyboard } from "Dora"`，用法 `Keyboard.isKeyPressed("Space")`；`KeyName` 是 const enum，数字键是 `KeyName.Num1`（值 `"1"`）。
4. **引擎 stdout 默认块缓冲**：后台运行时日志要等进程退出才刷出来。启动时加 `stdbuf -oL -eL`，否则看不到 `[info]` 日志、无法定位运行时错误。
5. **引擎不响应 SIGTERM**：停引擎要用 `pkill -9`。
6. **帧循环的几种驱动方式都可用**（实测均正常触发）：`threadLoop(fn)`（应用级）、`Director.entry.loop(fn)`（节点级）、`Director.scheduler.schedule(fn)`、`thread(() => { sleep(1); ... })`（协程）。闭包变量跨帧保持正常。
7. **Lua 与 TS 的绑定语法不同**：TS 里 `Content.save(path, data)`，Lua 里必须写 `Content:save(path, data)`（冒号）。写成点号会报 `argument 1 is 'string', 'Content' expected`。
8. **TS→Lua 兼容面**：interface、class、数组、模板字符串、闭包都可用；`Map`/`Set`/`Object.entries`/`padStart`/`repeat` 这类在 Lua 侧不保证，避开。
9. **Lua 数组不能含 nil**：数组字面量里不能放 `T | undefined` 的元素，否则编译报 `TS100046: Array element types may not include undefined or null`。要逐个判断后再 `push`。
10. **TypeScript 的控制流窄化看不见 Lua 侧的改写**：如果某个状态字段在 Lua 里被改过，直接写 `if (state.phase === "settle")` 会报 `types '"playing"' and '"settle"' have no overlap`。解法：用函数读取（`phaseOf(state)`），或把字段类型声明成 `string` 而非字面量联合。
11. **某些类名不能用作类型注解**：`Label`、`Vec2`、`VGNode` 都是「常量 + 命名空间」的导出，写 `const x: Label` 会报 `Cannot use namespace 'Label' as a type`。解法：让类型推断（`const x = Label(...)`），或自定义结构化接口。
12. **TS→Lua 不支持正则字面量**：写 `/re/` 会报 `TS100013: Unsupported node kind RegularExpressionLiteral`。`String.match`、`replace(/re/)`、`split(/re/)` 全都要手写（`indexOf` + 循环）。
13. **引擎自带的 YarnRunner 无法从 TS 侧引入**：它依赖 C++ 内嵌的 `yarncompile` / `Content` 模块，编译期打包会报 `TS100000: Could not resolve lua source files`。要么自己写一个小型 Yarn 解释器，要么让引擎侧提供该模块。
14. **无头验证要检查构建是否真的成功**：CLI 的 `buildrun` 在编译失败时可能只返回失败，而旧的 `.lua` 产物还在——于是「跑通了」是假象。验证脚本必须先检查构建退出码，并清掉旧的标志文件。

## 音效

Dora 的 `AudioSource(filename)` 需要真实音频文件，且文件须在引擎的资源搜索路径下（项目根目录会被插入搜索路径，所以项目里的 `Audio/*.wav` 可直接用 `"Audio/x.wav"` 访问）。

- 建议用脚本**程序化生成** WAV（Python + numpy + wave 模块），零外部素材、可复现、可版本控制
- `AudioSource` 是「常量 + 命名空间」的导出，**不能用作类型注解**；需要声明时自己定义结构化接口
- 首次 `AudioSource(...)` 若返回 undefined 说明文件没找到；预加载一次再播放可避免延迟

## Linux 上的编译依赖（重要）

Dora 的 TypeScript 编译**发生在浏览器端的 Web IDE 客户端里**，不是引擎内部：

- 引擎的 `/ts/build` 端点要求 `HttpServer.wsConnectionCount > 0`，即**必须有一个 Web IDE 的 WebSocket 客户端连着**
- 引擎自带的编译器（`supportsCompilerWebView`）只在 `Android` / `macOS` / `Windows` 上可用，**Linux 不在其中**
- 因此在 Linux 上：**引擎启动后，必须用浏览器打开 http://localhost:8866**，否则所有 TS 构建报 `Compilation failed. Web IDE not connected`
- 引擎重启后，已打开的标签页**不会自动重连**，需要 reload 一次页面

推论：不要随便重启引擎。若必须重启，顺序是「重启引擎 → 重载浏览器标签页 → 再构建」。

## 引擎会被宿主清理进程组带走

后台启动的引擎可能因宿主清理进程组而被终止（表现为 `cli status` 报 `Service error: Request failed`）。
对策：
- 启动时用 `setsid` 让引擎脱离当前进程组
- 构建/运行前先检查引擎存活，死了就拉起（见 `tools/dora.sh` 的 `ensure_engine`）
- 停引擎要用 `pkill -9`（引擎不响应 SIGTERM）

## 矢量绘制（nvg）

Dora 的 `VGNode` + NanoVG 可以在运行时画矢量图形，**不依赖任何位图素材**，适合程序化美术：

```ts
import { App, Color, Director, VGNode } from "Dora";
const nvg = require("nvg") as typeof import("nvg");

const vg = VGNode(App.visualSize.width, App.visualSize.height, 1, 1);
Director.entry.addChild(vg);
vg.render(() => {
	nvg.BeginPath();
	nvg.MoveTo(0, 0);
	nvg.LineTo(100, 0);
	nvg.LineTo(100, 100);
	nvg.ClosePath();
	nvg.FillColor(Color(255, 0, 0, 128));
	nvg.Fill();
});
```

要点：
- nvg **没有 `Rect`**，矩形用 `MoveTo/LineTo/ClosePath` 自绘（`RoundedRect` 可用）
- `Color` 的字段是 `.r/.g/.b/.a`（不是 x/y/z）
- nvg 的坐标系是**左上角原点、y 向下**，与 Dora 节点的「中心原点、y 向上」不同，两套坐标要分别换算
- `vg.render(fn)` 在每帧重绘时执行，闭包里直接读可变状态即可实现动画
- nvg 的方法名是**大写**（`nvg.MoveTo` / `nvg.QuadTo` / `nvg.Ellipse`），小写会报 `Property 'moveTo' does not exist`
- nvg **没有 `Rect`**，矩形用 `MoveTo/LineTo/ClosePath` 自绘；`RoundedRect` 可用
- `Color` 的字段是 `.r/.g/.b/.a`
- 坐标是**左上角原点、y 向下**，与 Dora 节点的「中心原点、y 向上」不同，两套坐标要分别换算

## 项目骨架建议

- 引擎写入路径 `~/.local/share/IppClub/DoraSSR/` 是游戏的运行时工作区，但**项目源码放仓库里更合适**，用 `cli build/run -p <绝对路径>` 指向它即可（引擎按绝对路径加载）。
- `cli ts install -p <项目>` 会生成 `tsconfig.json` 与 `API/` 类型目录，是必需的。
- 验证用标志文件写在引擎写入路径：`Content.save("name.result", "passed")` → 落盘于 `~/.local/share/IppClub/DoraSSR/name.result`。

