# 🚀 CreativeProjects

<div align="center">

**Liyulingyue 的创意项目合集**

一个汇集各类创意项目的仓库：文件管理与 NAS、LLM 服务与智能体、模型推理与部署、评测基准、视觉与语音、桌面与移动应用、Web 应用、工具库，以及一组 Agent Skill。

目前共 **39 个项目** 和 **7 个 Skill**。

</div>

---

## 📑 快速导航

| 分类 | 项目 | 描述 |
|------|------|------|
| 📁 文件管理 | [SimpleFileManager](#simplefilemanager) | 面向树莓派 / N100 / NAS 的轻量智能文件管理助手 |
| 📁 文件管理 | [SimpleFileManager-rs](#simplefilemanager-rs) | 上者的 Rust 重写版，单二进制、内嵌前端的 NAS 文件管理器 |
| 🤖 LLM 服务与封装 | [AgentLearn](#agentlearn) | Agent、MCP 与 Skill 设计的实验与参考实现 |
| 🤖 LLM 服务与封装 | [ErnieToolCallsProxy](#ernietoolcallsproxy) | 给不支持原生 Tool Calls 的模型加上工具调用的代理 |
| 🤖 LLM 服务与封装 | [OpenAIRerankServer](#openairerankserver) | 兼容 OpenAI 格式的本地文档重排服务 |
| 🤖 LLM 服务与封装 | [OpenAIJsonWrapper](#openaijsonwrapper) | 轻量的 OpenAI 结构化输出解析封装，四种语言实现 |
| 🧠 模型推理与部署 | [MoEAllocator](#moeallocator) | 把 MoE 模型的专家拆到多台设备的分布式推理框架 |
| 🧠 模型推理与部署 | [MixPipeRust](#mixpiperust) | 受 MediaPipe 启发的 Rust 多模态推理流水线框架 |
| 🧠 模型推理与部署 | [PaddleOCR-VL-CPU](#paddleocr-vl-cpu) | 让 PaddleOCR-VL 在 CPU 和边缘设备上运行 |
| 🧠 模型推理与部署 | [PaddleOCR-VL-GGUF](#paddleocr-vl-gguf) | PaddleOCR-VL 的 llama.cpp 版，视觉编码器加 GGUF 语言模型 |
| 📊 评测与测试 | [SearchBenchmark](#searchbenchmark) | 在主流榜单上评估自研与竞品 Search API |
| 📊 评测与测试 | [OpenAIConcurrencyTesting](#openaiconcurrencytesting) | OpenAI 格式 API 的并发性能与连接稳定性测试 |
| 📊 评测与测试 | [MyDeepEval](#mydeepeval) | 基于 OpenAIJsonWrapper 的轻量 LLM 评估库 |
| 📊 评测与测试 | [QAGeneration](#qageneration) | 按长度分布约束生成问答对的脚本 |
| 📊 评测与测试 | [DeepEvalTest](#deepevaltest) | DeepEval 评测试验脚本 |
| 📊 评测与测试 | [RagasTest](#ragastest) | Ragas RAG 评测试验脚本 |
| 📷 视觉与语音 | [PhotoAnalyzer](#photoanalyzer) | 用多模态模型自动分析旅行照片 |
| 📷 视觉与语音 | [VoiceStager](#voicestager) | V-Stage：语音录制 → ASR 识别 → 填充输入框 |
| 📷 视觉与语音 | [CameraMentor](#cameramentor) | 摄像头画面实时分析的 PWA |
| 📷 视觉与语音 | [TTSTools](#ttstools) | 把 Rust Book 转成 MP3 的脚本 |
| 🖥️ 桌面与移动应用 | [AIWallpaper](#aiwallpaper) | AI 生成壁纸的动态桌面壁纸引擎 |
| 🖥️ 桌面与移动应用 | [WorkerMonitor](#workermonitor) | 带姿态识别与久坐提醒的桌面健康监控 |
| 🖥️ 桌面与移动应用 | [OCodeController](#ocodecontroller) | 把 OpenCode 封装成原生体验的 OpenHarmony 应用 |
| 🖥️ 桌面与移动应用 | [OCodeControllerBackend](#ocodecontrollerbackend) | OCodeController 的 FastAPI 后端 |
| 🖥️ 桌面与移动应用 | [WatchAccMeasurer](#watchaccmeasurer) | HarmonyOS 手表加速度计测量工具 |
| 🌐 Web 应用 | [TravelSites](#travelsites) | 时空驱动的旅游目的地发现平台 |
| 🌐 Web 应用 | [MBTIProject](#mbtiproject) | 通用问卷测评平台「测评实验室」 |
| 🌐 Web 应用 | [LeadersPseudoIMBT](#leaderspseudoimbt) | 类 IMBT 领导特性调研与分析工具 |
| 🌐 Web 应用 | [OhMyDashboard](#ohmydashboard) | 服务器监控面板 |
| 🌐 Web 应用 | [EnglishLearnHelper](#englishlearnhelper) | 英语学习辅助器 |
| 🌐 Web 应用 | [RaspbotController](#raspbotcontroller) | 亚博智能小车交互控制台 |
| 🌐 Web 应用 | [EasyConfigSingleBoard](#easyconfigsingleboard) | 单板机简易配置工具（开发中） |
| 🌐 Web 应用 | [JsonViewer](#jsonviewer) | 纯前端 JSON 树形预览器 |
| 🔧 工具库与构建工具 | [pptx-html-bridge](#pptx-html-bridge) | PPTX 与 HTML 双向转换的 Python 库 |
| 🔧 工具库与构建工具 | [pptx-html-bridge-next](#pptx-html-bridge-next) | 上者的纯 Rust 重构版，单二进制 |
| 🔧 工具库与构建工具 | [macro-fairy](#macro-fairy) | 按键精灵式自动化框架 |
| 🔧 工具库与构建工具 | [TauriAndroidBuilder](#tauriandroidbuilder) | 把 Tauri 2 打包安卓 APK 的工具链做成 Docker 镜像 |
| 🔧 工具库与构建工具 | [WindowsRegGenerator](#windowsreggenerator) | Windows URL 协议处理器注册表生成与清理工具 |
| 🔧 工具库与构建工具 | [FastOpenCodeConfig](#fastopencodeconfig) | 把 opencode 注册成 systemd 服务的脚本 |
| 🧩 Skills | [cadquery-3d-print-designer](#cadquery-3d-print-designer) | CadQuery 参数化 3D 打印设计流水线 |
| 🧩 Skills | [sculta-3d-print-designer](#sculta-3d-print-designer) | 面向可打印性的 3D 打印零件设计与审查 |
| 🧩 Skills | [recipe-card-generator](#recipe-card-generator) | 生成食谱卡片 |
| 🧩 Skills | [ernie-image-skill-creator](#ernie-image-skill-creator) | 创建图片生成技能 |
| 🧩 Skills | [ai-wallpaper-skill](#ai-wallpaper-skill) | 生成 AI 图片并设为桌面壁纸 |
| 🧩 Skills | [dora-ssr-cli](#dora-ssr-cli) | 在 Linux 上开发调试 Dora SSR 项目 |
| 🧩 Skills | [hangout-plan](#hangout-plan) | 约朋友出门聚会的行程规划 |

---

## 📦 项目详情

### 📁 文件管理

#### **SimpleFileManager**
🔗 [`./SimpleFileManager/`](./SimpleFileManager/)

NASMind 的前身：一个轻量级的智能文件管理助手，面向树莓派 / N100 迷你主机 / NAS 部署，Docker 一键部署。Python 后端 + Web 前端。

**主要功能：**
- 文件浏览与管理，智能索引与向量化搜索
- AI 问答（RAG）与 Agent 执行助手
- 文件整理、知识日报
- 访问安全、多用户与权限、共享链接

---

#### **SimpleFileManager-rs**
🔗 [`./SimpleFileManager-rs/`](./SimpleFileManager-rs/)

SimpleFileManager 的 Rust 重写版：一个单二进制、内嵌前端的 NAS 文件管理器。模型、embedding、OCR 全部外接 HTTP 服务，二进制里不包含任何 Python、ONNX 或向量数据库运行时。支持 Docker 与 systemd 两种部署方式。

**主要功能：**
- 账号、目录权限与 API Token（read / write / admin，可吊销）
- 文件操作、分片上传（断点续传）、Range 下载、缩略图、回收站、版本历史、收藏、共享链接
- 全文索引（FTS5）、文档抽取与预览、重复文件检测
- RAG 检索问答、Agent 对话与工具循环、内置技能与自定义技能
- Bash 沙箱（bubblewrap）、计划审批、知识日报、目录快照

---

### 🤖 LLM 服务与封装

#### **AgentLearn**
🔗 [`./AgentLearn/`](./AgentLearn/)

实验性仓库：用于学习与验证智能体（Agent）、MCP（Model Context Protocol）与 Skill 设计的参考实现与演示。

**子模块：**
- `MiniCoder/` — 代码编辑 / 生成相关示例与 REPL，核心实验目录
- `MiniCoderMCP/` — MCP stdio 服务与 agent 客户端实现（tool-calling 示例）
- `MiniCoderPlus/` — 扩展功能、前端与集成示例
- `MiniRAG/` — 检索增强生成（RAG）小型示例

---

#### **ErnieToolCallsProxy**
🔗 [`./ErnieToolCallsProxy/`](./ErnieToolCallsProxy/)

OpenAI 格式的 LLM 代理服务，把不支持原生 Tool Calls 的模型（如文心一言 4.5）包装成支持 Tool Calls 的接口。做法是在代理过程中修改模型输入（注入工具调用提示）和输出（解析文本里的工具调用）。

**特点：**
- 兼容 OpenAI API 格式
- 自动 Tool Calls 转换
- 附带测试套件

---

#### **OpenAIRerankServer**
🔗 [`./OpenAIRerankServer/`](./OpenAIRerankServer/)

基于 FastAPI 的重排接口，兼容 OpenAI API 格式，使用本地 CrossEncoder 模型做文档重排，便于接入腾讯开源的 RAG 框架 WeKnora。

**特点：**
- `POST /v1/rerank` 与 `GET /health`
- 本地 CrossEncoder 模型
- 支持 Docker 与 Docker Compose 部署

---

#### **OpenAIJsonWrapper**
🔗 [`./OpenAIJsonWrapper/`](./OpenAIJsonWrapper/)

轻量级的 OpenAI 响应解析封装，专注 LLM 工具调用 / 结构化数据提取，提供 Python、Go、Node、Rust 四种实现。

**特性：**
- 自动提示词注入：把 JSON 结构定义、背景信息和需求说明放进 System Prompt
- 健壮解析：提取 JSON 代码块，自动容错并支持回退提取
- DeepSeek 兼容：自动处理 `</think>` 标签，分离思维链内容
- 多模态支持：可直接传入本地图片路径或 URL

---

### 🧠 模型推理与部署

#### **MoEAllocator**
🔗 [`./MoEAllocator/`](./MoEAllocator/)

MoE 算力调度器：面向异构硬件（台式机、NUC、树莓派等）的自动化大模型分布式推理框架，专为混合专家模型设计。README 自述「内容只有概念可信，实际还在开发中」。

**核心特性：**
- 自动化模型切片：扫描 `transformers` 模型架构，自动识别并切分专家权重
- 动态层代理：运行时把本地专家模块替换为 TCP 远程代理
- 异构拓扑感知：按节点内存容量分配专家数量
- 支持 Mixtral、DeepSeek、MiniCPM、Ernie-21B（A3B）等 MoE 架构

---

#### **MixPipeRust**
🔗 [`./MixPipeRust/`](./MixPipeRust/)

受 MediaPipe 启发、用 Rust 编写的可组合多模态推理流水线框架。

**特性：**
- 简洁 API，几行代码即可加载模型并运行推理
- 从 ModelScope 自动下载预训练模型（按需下载）
- 流水线支持：串联检测与姿态模型，端到端推理
- 内置 Visualizer，可绘制边界框、关键点和骨架
- 基于 ONNX Runtime 推理，附带纯 CPU 的图像增强算子

**已覆盖的任务：** 目标检测（RTMDet）、姿态估计（RTMPose、MoveNet）、图像分类、人像分割、手势识别、图像嵌入、文本嵌入、文本分类。

---

#### **PaddleOCR-VL-CPU**
🔗 [`./PaddleOCR-VL-CPU/`](./PaddleOCR-VL-CPU/)

让 PaddleOCR-VL 视觉语言模型在 CPU 和边缘设备上运行的适配与示例（在 RDK X5 上验证过），包含服务端、客户端和摄像头 OCR 演示，支持 OpenAI 格式调用。

> 本项目并非原始贡献，只在既有项目的基础上对代码做了鲁棒性优化。

---

#### **PaddleOCR-VL-GGUF**
🔗 [`./PaddleOCR-VL-GGUF/`](./PaddleOCR-VL-GGUF/)

PaddleOCR-VL 的 llama.cpp 版：把多模态模型拆成「视觉编码器 + 语言模型」两部分，视觉侧保持 PyTorch 原生精度，语言侧导出为 GGUF 量化后交给 llama.cpp 加载，目标是在消费级硬件上以最小的内存占用和延迟运行。提供一键转换脚本以及服务端、客户端。

---

### 📊 评测与测试

#### **SearchBenchmark**
🔗 [`./SearchBenchmark/`](./SearchBenchmark/)

评估自研 Search API（queri）及竞品 Search API 在主流榜单上的效果，评测框架参考了 Perplexity 的 Search API 评测文章。

**覆盖榜单：** SimpleQA、FreshQA、FRAMES、SealQA、FinSearchComp。

---

#### **OpenAIConcurrencyTesting**
🔗 [`./OpenAIConcurrencyTesting/`](./OpenAIConcurrencyTesting/)

测试 OpenAI 格式 API 的并发性能和连接稳定性。`connection_test.py` 用来验证 API 密钥与地址并做压力测试，`convert_json_to_md.py` 把结果整理成 Markdown；README 还说明了如何配合 [lework/llm-benchmark](https://github.com/lework/llm-benchmark) 做多阶段并发压测。

---

#### **MyDeepEval**
🔗 [`./MyDeepEval/`](./MyDeepEval/)

基于 `OpenAIJsonWrapper` 的轻量级评估库，提供面向 LLM 的评分 / 评价输出封装，包含基础评估（DeepEval）和原子评估（DeepEvalQA）两种用法。

---

#### **QAGeneration**
🔗 [`./QAGeneration/`](./QAGeneration/)

QA 对生成脚本：把文本切块后调用 OpenAI 兼容接口生成问答对，可以约束问句和答案的长度区间与分布，结果输出为 JSONL。基于 `openaijsonwrapper`。（暂无 README）

---

#### **DeepEvalTest**
🔗 [`./DeepEvalTest/`](./DeepEvalTest/)

用 DeepEval 做大模型评测的试验脚本：以 GEval 为指标，模型通过环境变量指向任意 OpenAI 兼容接口。（暂无 README）

---

#### **RagasTest**
🔗 [`./RagasTest/`](./RagasTest/)

用 Ragas 做 RAG 评测的试验脚本，涉及 Faithfulness、AnswerRelevancy 和 ContextPrecision。（暂无 README）

---

### 📷 视觉与语音

#### **PhotoAnalyzer**
🔗 [`./PhotoAnalyzer/`](./PhotoAnalyzer/)

旅行相片自动分析工具：用 OpenAI 多模态模型分析照片的质量、风格、内容，支持单张和文件夹批量分析，输出结构化的 JSON / CSV 报告，分析维度和评分标准可自定义。

**组成：**
- `rust/` — Rust 主干（axum HTTP 服务 + CLI，子命令 `serve` / `analyze` / `dedup`）
- `desktop/` + `web/frontend/` — Tauri 桌面壳与 React 前端；一个可执行文件两种用法：双击开图形界面，命令行跑子命令
- `src/`、`app/` — Python 早期原型（FastAPI）

仓库的 GitHub Actions 工作流会为它构建桌面版。

---

#### **VoiceStager**
🔗 [`./VoiceStager/`](./VoiceStager/)

V-Stage：语音录制 → ASR 识别 → 填充输入框。Rust + WebView2 桌面程序负责窗口、热键和录音；WhisperServer（Python，faster-whisper）让模型常驻内存，提供 HTTP 识别接口，识别约 1–2 秒。

**特点：**
- 热键可选 F13–F24 或 Ctrl+Space
- 模型可选 tiny / base / small / medium
- 识别结果可一键填充到当前输入框

---

#### **CameraMentor**
🔗 [`./CameraMentor/`](./CameraMentor/)

摄像头画面实时分析的网页应用（React 18 + Vite 5 的 PWA）：调用摄像头按设定帧率抓帧，发给可配置的分析接口（multipart 或 base64 JSON），再把返回的检测框叠画在画面上，同时显示延迟和返回信息；没有后端时可用 mock 模式。（暂无 README）

---

#### **TTSTools**
🔗 [`./TTSTools/`](./TTSTools/)

把 Rust Book 的 Markdown 源文件转成可收听 MP3 的脚本：去掉 Markdown 噪音、切分成适合 TTS 的片段，代码块先经「代码朗读器」把 Rust 语法和运算符翻成可发音的词，再用 edge-tts 合成并按章节拼接。（暂无 README）

---

### 🖥️ 桌面与移动应用

#### **AIWallpaper**
🔗 [`./AIWallpaper/`](./AIWallpaper/)

AIWallpaper PRO：用 Rust 开发的智能桌面动态壁纸引擎，根据创意提示词实时调用 ERNIE-Image 生成壁纸，并嵌入 Windows 桌面底层。

**核心特性：**
- 内置 10+ 种艺术风格预设，随机灵感骰子一键生成提示词
- 采用类似 Lively Wallpaper 的 `0x052C` 消息钩子技术，把渲染层注入到桌面图标下方

---

#### **WorkerMonitor**
🔗 [`./WorkerMonitor/`](./WorkerMonitor/)

基于 Rust + React 的桌面健康监控应用，包含摄像头姿态识别与久坐提醒，带托盘和紧凑模式。只维护一套运行栈：`wry + tao`。

**技术栈：** React + Vite + TypeScript 前端；Rust + wry + tao 桌面壳；摄像头用 nokhwa。

---

#### **OCodeController**
🔗 [`./OCodeController/`](./OCodeController/)

基于 OpenHarmony / HarmonyOS 的手机应用，把 OpenCode 的 Web 页面封装成原生 App 体验。

**要点：**
- 离线优先：前端静态资源打包进 App 资源包（rawfile），秒级启动、离线访问
- 界面由本地提供，业务数据通过 REST / WebSocket 与远程 OpenCode 后端交互
- 三个 Tab：会话、后端、关于

---

#### **OCodeControllerBackend**
🔗 [`./OCodeControllerBackend/`](./OCodeControllerBackend/)

为 OCodeController（README 中称 OpenCodeHarmony）提供配置和会话同步的 FastAPI 后端，带 JWT 用户认证，可用 Docker 部署。

---

#### **WatchAccMeasurer**
🔗 [`./WatchAccMeasurer/`](./WatchAccMeasurer/)

HarmonyOS 手表上的加速度计测量小工具：订阅加速计传感器，实时显示 X / Y / Z 三轴数值，并按数值大小变色。（暂无 README）

---

### 🌐 Web 应用

#### **TravelSites**
🔗 [`./TravelSites/`](./TravelSites/)

时空驱动的旅游目的地发现平台。

**核心概念：**
- Matrix：预生成矩阵
- Search：运行时检索
- Holidays：节假日洞察

接口分为公开接口、认证接口和管理员接口三组。

---

#### **MBTIProject**
🔗 [`./MBTIProject/`](./MBTIProject/)

测评实验室：一个通用测评平台，从「猫格测评」起步。任何基于问卷的心理 / 性格测评都由同一套「维度 + 题目 + 计分规则」引擎驱动。

**核心能力：**
- 统一测评引擎：支持类型码匹配（如 MBTI 16 型）和维度画像两种报告
- 确定性计分：不依赖 LLM 也能稳定出分出报告
- AI 自动生成测评：给一个主题，LLM 设计维度、题目和结果模板，校验后自动入库
- 测评合理性评价：结构化体检加 LLM 质性评审（LLM-as-a-Judge）

**技术栈：** FastAPI（Python 3.12+）+ Vite / React / TypeScript，JSON 文件存储。

---

#### **LeadersPseudoIMBT**
🔗 [`./LeadersPseudoIMBT/`](./LeadersPseudoIMBT/)

Leader's Pseudo IMBT：类 IMBT 领导特性调研与分析工具。用 Python 和 Gradio 搭建，通过一组调研问题结合 ERNIE-4.5-21B-A3B-Thinking 模型分析领导的工作态度、沟通方式、管理风格等特性倾向，并生成个性化的交互建议。

---

#### **OhMyDashboard**
🔗 [`./OhMyDashboard/`](./OhMyDashboard/)

服务器监控面板。（暂无顶层 README，进度见 `ROADMAP.md`）

**已完成：**
- 系统资源监控（CPU / 内存 / 磁盘）
- Docker 容器管理（启 / 停 / 重启）
- Systemd 自启项管理
- 进程管理（查看 / 搜索 / 排序 / 结束）
- 网络监控（网卡状态 / 实时速度 / TCP-UDP 连接数）
- 网页终端

**待开发：** 日志查看、服务控制、告警阈值、暗色模式、移动端适配、用户认证。

**技术栈：** FastAPI + psutil + docker 后端；React 19 + Vite + TypeScript + Tailwind CSS 4 前端。

---

#### **EnglishLearnHelper**
🔗 [`./EnglishLearnHelper/`](./EnglishLearnHelper/)

英语学习辅助器。

**功能：**
- 单词本：浏览和搜索雅思词汇
- 随机抽取单词学习
- 基于抽取的单词生成英语短文

**技术栈：** React + TypeScript + Vite 前端；FastAPI 后端；OpenAI 兼容 API。

---

#### **RaspbotController**
🔗 [`./RaspbotController/`](./RaspbotController/)

个人封装的亚博智能小车交互控制台，后端跑在树莓派上。

**功能：**
- 移动控制（前进 / 后退 / 左转 / 右转 / 旋转 / 停止）与左右电机手动控制
- 云台舵机控制、摄像头快照
- 键盘控制：WASD 或方向键移动，空格停止

**技术栈：** FastAPI + uvicorn + smbus2 后端；React + TypeScript + Vite 前端。

---

#### **EasyConfigSingleBoard**
🔗 [`./EasyConfigSingleBoard/`](./EasyConfigSingleBoard/)

【开发中】单板计算机（如树莓派）的简易配置工具。

**功能：**
- 混合 Wi-Fi 模式（AP + STA）：主机同时作为热点并连接其他 Wi-Fi
- 设备状态监控：通过网页查看 CPU、内存、网络状态
- 连上热点后即可用网页配置主机的联网信息

**技术栈：** Flask + psutil。

---

#### **JsonViewer**
🔗 [`./JsonViewer/`](./JsonViewer/)

JSON 树形预览器：纯前端的数据可视化工具。

**功能特性：**
- 带语法高亮的 JSON 编辑器，支持上传 `.json` / `.jsonl` / `.txt` 文件（最大 5MB）
- 递归渲染对象和数组的树形展示，可展开 / 折叠
- 非法 JSON 自动检测并提示错误
- 响应式布局，适配移动端和桌面端

无需安装任何本地依赖。

---

### 🔧 工具库与构建工具

#### **pptx-html-bridge**
🔗 [`./pptx-html-bridge/`](./pptx-html-bridge/)

把 PPTX 文件转换成 HTML、并支持把生成的 HTML 反向转换回 PPTX（双向桥接）的 Python 库，可以作为库、演示脚本或命令行使用。

---

#### **pptx-html-bridge-next**
🔗 [`./pptx-html-bridge-next/`](./pptx-html-bridge-next/)

`pptx-html-bridge` 的架构重构版：纯 Rust、零 Python 运行时依赖、单二进制。

**架构要点：**
- manifest.json 是唯一信源：编辑发生在 manifest 上，HTML 只是渲染产物
- 新版没有「解析 HTML」的回写路径
- 旧版保留不动，新版是架构级重构而不是补丁

---

#### **macro-fairy**
🔗 [`./macro-fairy/`](./macro-fairy/)

按键精灵式自动化框架：录制键鼠 + 屏幕特征感知（模板 / 色块 / OCR / 组合识别）+ JSON 任务管线 + 可视化编辑器。目标是把签到、扫荡、日常这类重复操作交给机器。

**组成：**
- 录制器：用 pynput 全局钩子记录事件 JSON，并在点击时刻截屏
- 识别：模板、色块、OCR 及组合识别
- 任务：统一的 JSON 任务格式，带执行语义、动作和条件
- 编辑器：可视化编辑任务，含任务状态条和流程顺序表

---

#### **TauriAndroidBuilder**
🔗 [`./TauriAndroidBuilder/`](./TauriAndroidBuilder/)

把「Tauri 2 + Rust + Vite/React → Android APK」整套工具链烧进 Docker 镜像的本地构建环境：本机零 SDK 依赖，镜像构建一次之后，任何 Tauri 项目一条命令出 APK。

**要点：**
- 镜像内含 JDK 17、Android SDK / NDK、Rust（四个 Android target）、Node、tauri-cli
- 内建国内网络镜像源，海外环境可移除
- 附 Release 签名说明、缓存与磁盘管理、工具链版本更新方法
- README 里有踩坑记录

---

#### **WindowsRegGenerator**
🔗 [`./WindowsRegGenerator/`](./WindowsRegGenerator/)

Windows 自定义 URL 协议处理器的注册表生成与清理工具：把任意 EXE 注册为自定义协议（例如 `myapp://`），网页上的链接就能直接唤起该程序；也能扫描并删除本机已注册的协议项。提供图形界面和命令行两种用法。Rust 编写。

---

#### **FastOpenCodeConfig**
🔗 [`./FastOpenCodeConfig/`](./FastOpenCodeConfig/)

把 `opencode` 注册为 Linux 开机启动服务的脚本集：一键把 `opencode serve --hostname 0.0.0.0 --port 4096` 注册为 systemd 服务。另有通过 ngrok 暴露服务的说明（`README_with_ngrok.md`）。

---

### 🧩 Skills（Agent 技能）

存放 Agent Skill，可按 [skills/README.md](skills/README.md) 的说明用 sparse checkout 单独检出使用。

#### **cadquery-3d-print-designer**
🔗 [`./skills/cadquery-3d-print-designer/`](./skills/cadquery-3d-print-designer/)

参数化 3D 打印设计流水线：CadQuery（CSG）建模、PyVista 预览、Trimesh 处理 3MF。生成水密的 STL 和多视角 PNG / SVG 预览，并能在不丢失切片软件元数据（涂色、打印配置、盘面布局）的前提下往返 Bambu Studio / OrcaSlicer 的 `.3mf` 文件。

---

#### **sculta-3d-print-designer**
🔗 [`./skills/sculta-3d-print-designer/`](./skills/sculta-3d-print-designer/)

设计真正能打印出来的零件：Sculta-Pipe 参数化建模、水密 / 流形校验、可打印性审查（最小壁厚、悬垂角、悬空岛、打印床尺寸、零件间隙、AMS 换色），导出 Bambu / Orca / Prusa 可用的 `.3mf`。

---

#### **recipe-card-generator**
🔗 [`./skills/recipe-card-generator/`](./skills/recipe-card-generator/)

生成漂亮的食谱卡片：带食材清单、烹饪步骤，并留出放置菜品照片的位置。

---

#### **ernie-image-skill-creator**
🔗 [`./skills/ernie-image-skill-creator/`](./skills/ernie-image-skill-creator/)

用 AI 文生图模型创建图片生成技能，专门用来做视觉卡片、模板和构图，支持自定义布局和样式。

---

#### **ai-wallpaper-skill**
🔗 [`./skills/ai-wallpaper-skill/`](./skills/ai-wallpaper-skill/)

根据提示词生成 AI 图片并自动设为桌面壁纸，支持 Windows、macOS 和 Linux。

---

#### **dora-ssr-cli**
🔗 [`./skills/dora-ssr-cli/`](./skills/dora-ssr-cli/)

在 Linux 上开发、构建、运行、测试、调试 Dora SSR 游戏项目：启动引擎、dora-ssr CLI（status / doctor / build / run / buildrun / stop）、Web IDE 连接、Lua / TS 运行时注意事项。`.agents/skills/` 下有一个指向它的符号链接。

---

#### **hangout-plan**
🔗 [`./skills/hangout-plan/`](./skills/hangout-plan/)

约朋友出门聚会的行程规划技能：从小红书笔记和本地最新资讯找灵感，规划过程中主动提问补齐信息并按反馈迭代。

---

## 🗂️ 仓库其他内容

| 路径 | 说明 |
|------|------|
| [`PROXY_SETUP.md`](PROXY_SETUP.md) | 代理配置速查：常见工具与系统级的 HTTP / HTTPS / SOCKS5 代理配置示例 |
| [`clean_pycache.sh`](clean_pycache.sh) | 清理仓库里所有 `__pycache__` 目录 |
| [`utils/generate_icon.py`](utils/generate_icon.py) | 调用 ERNIE-Image 生成应用图标的脚本 |
| [`.github/workflows/photoanalyzer.yml`](.github/workflows/photoanalyzer.yml) | PhotoAnalyzer 桌面版的构建与发布工作流 |

`out/`（生成的 3D 模型和预览图）与 `references/`（参考资料）被 `.gitignore` 忽略，不随仓库分发。

---

## 📝 许可证

本仓库采用 MIT 许可证，详见 [LICENSE](LICENSE) 文件。部分子项目带有自己的 `LICENSE`，以各自目录内的为准。
