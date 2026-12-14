# MixPipeRust 路线图

> **定位**：受 MediaPipe 启发，用 Rust 编写的可组合多模态推理流水线框架。
> **对标目标**：在视觉推理任务覆盖与流水线体验上对标 [MediaPipe Tasks API](https://ai.google.dev/edge/mediapipe/solutions)，以纯 Rust + ONNX Runtime 的方式提供等价能力，并支持原生 exe 与 Web/WASM 部署。

本路线图基于当前模型覆盖与 MediaPipe 任务清单的差距分析制定，分阶段推进。每个阶段列出**目标、任务、所需模型、完成标准**。

---

## 当前状态（基线）

### 已支持的模型与任务

| 任务 | 模型 | 状态 |
|------|------|------|
| 目标检测 | RTMDet-Tiny | ⚠️ 仅支持 person |
| 人体姿态 | MoveNet-SinglePose-Lightning / Thunder | ✅ |
| 多人姿态 | MoveNet-MultiPose-Lightning | ✅ |
| 全身姿态 | RTMPose-WholeBody (133) | ✅ |
| 人体姿态(备选) | RTMPose-Body (17) | ✅ |
| 人脸检测 | MediaPipe FaceDetection FullRange / ShortRange | ✅ |
| 人脸关键点 | MediaPipe FaceLandmark (468) | ✅ |
| 人脸关键点(备选) | RTMPose-Face (68) | ⚠️ 流水线不好使 |
| 手部关键点 | RTMPose-Hand (21) | ⚠️ 模型有，流水线不好使 |

### 已具备的框架能力

- 可组合流水线：`RtmDet` → 裁剪 → `RtmPose` → 坐标回映，输出 `Vec<Person>`
- 自动下载：从 ModelScope 按需下载、缓存模型
- 图像预处理：resize / resize_to_fit / normalize / color_convert
- 数据源：摄像头（`xcap`）、图片
- 可视化：边界框、关键点、骨架（COCO-17 / WholeBody-133 / Face-68 / Hand-21）
- 部署：原生 exe（`cargo build --release`）

### 已知问题

- `RtmPoseFace` / `RtmPoseHand` 流水线标注"不好使"，可靠性低于 Body / WholeBody
- `RtmDetTiny` 仅检测 person，无法支撑"检测任意物体 → 对其做关键点"的通用流水线
- Node/Frame 多模态抽象（音频/文本/视频）已搭骨架，但尚未落地实际任务
- Web/WASM 部署尚未适配（见 §5）

---

## 目标

1. **视觉任务覆盖对齐 MediaPipe**：补齐检测、关键点、分类、分割、手势、嵌入等核心视觉任务。
2. **流水线体验对齐**：修复不可靠的流水线，使每条预置 Pipeline 开箱即用。
3. **部署形态扩展**：在原生 exe 基础上，提供 Web/WASM 运行能力。
4. **保持框架的可组合性**：新任务以 Node/Pipeline 形式接入，而非各自孤立。

---

## 指导原则

1. **先修后补**：优先修复已有但"不好使"的流水线，再扩展新任务——存量价值的回报高于增量。
2. **复用优先**：新任务优先复用已有模型、预处理、可视化与 Node 抽象，降低边际成本（如手势识别复用手部关键点）。
3. **对标 MediaPipe 的核心体验**：优先覆盖使用频率高、辨识度强的任务，而非追求任务数量。
4. **每阶段可交付**：每个阶段结束都应产出可运行的示例与可用的流水线，不堆积半成品。

---

## 阶段一：修复存量，夯实主链路（高优先级）

**目标**：让当前所有预置 Pipeline 开箱即用，并解除检测能力的关键瓶颈。

### 任务

1. **修复 Hand Landmarker 流水线**
   - 排查 `RtmPoseHand` 在 `RtmDet + RtmPose` 流水线中"不好使"的根因（裁剪尺寸、输入预处理、关键点坐标回映、模型输入布局）。
   - 修复后使 `Hand` pipeline 达到与 `Body`/`WholeBody` 同等的可靠性。

2. **修复 Face Landmarker（RTMPose-Face）流水线**
   - 同样排查并修复 `RtmPoseFace` 流水线。
   - 明确 `RTMPose-Face(68)` 与 `MediaPipe FaceLandmark(468)` 的适用边界：前者用于与 RTMDet 串联的轻量人脸流水线，后者用于独立高精度人脸关键点。

3. **Object Detector 泛化到多类**
   - 将 RTMDet 从"仅 person"扩展为多类别检测（或引入多类 RTMDet 变体）。
   - 解除"检测→姿态"流水线只能作用于人的约束，支持对任意检测目标做关键点。

### 所需模型

- 多类 RTMDet 检测模型（替换或扩展现有 `rtmdet-tiny-mmdeploy.onnx`）
- （沿用现有）`rtmpose-hand-mmdeploy.onnx`、`rtmpose-face-mmdeploy.onnx`

### 完成标准

- README 预置 Pipeline 表中的 Face / Hand 不再标注"不好使"。
- 检测模型支持多类别，且有对应示例验证非人目标的检测+关键点流水线。
- 所有预置 Pipeline 均有可运行的 example 与预期输出。

---

## 阶段二：补全视觉招牌任务（对标核心体验）

**目标**：补齐 MediaPipe 最具辨识度、使用频率最高的视觉任务。

### 任务

1. **Gesture Recognizer（手势识别）**
   - 在 Hand Landmarker 之上构建手势分类层，复用阶段一修好的手部关键点流水线。
   - 支持常见手势类别（如 OK、点赞、握拳、张开等），可配置自定义类别。

2. **Image Classifier（图像分类）**
   - 接入轻量分类模型（MobileNet / EfficientNet 系）。
   - 提供 `Classifier` Node，输出类别与置信度。

3. **Background Remover / Image Segmenter（人像分割）**
   - 接入人像分割模型，输出前景掩码。
   - 提供 `Segmenter` Node 与可视化（透明背景输出）。

### 所需模型

- 手势分类模型（基于手部关键点的轻量分类器，或端到端手势模型）
- 图像分类模型（MobileNetV3 / EfficientNet-Lite 的 ONNX 导出）
- 人像分割模型（如 RMBG / BiRefNet 系的人像分割导出，或轻量专用分割模型）

### 完成标准

- 手势识别、图像分类、人像分割各有一个可运行的 example，输出符合预期。
- 三类任务均以 Node 形式接入，可与其他 Node 组合进流水线。
- 模型可从 ModelScope 自动下载（沿用 `model_hub` 机制）。

---

## 阶段三：视觉进阶与嵌入能力（完善覆盖）

**目标**：补齐 MediaPipe 的进阶视觉任务与嵌入能力，完成视觉任务的完整对标。

### 任务

1. **Image Embedder（图像嵌入）**
   - 接入图像嵌入模型，输出向量，支持相似度比较等下游用途。

2. **Face Stylizer（人脸风格化）**
   - 接入人脸风格化模型，基于人脸关键点生成风格化结果。

3. **Hand Poser（3D 手部姿态）**
   - 在 2D 手部关键点之上，提供 3D 手部姿态估计（进阶能力，可视资源决定优先级）。

4. **Object Refiner（检测后细化）**
   - 提供检测框细化/精修能力，提升检测精度（进阶能力）。

### 所需模型

- 图像嵌入模型（如 CLIP 图像端 / MobileNet 嵌入导出）
- 人脸风格化模型
- 3D 手部姿态模型
- （可选）检测细化模型

### 完成标准

- 上述任务各自有可运行 example 与可视化/输出验证。
- 嵌入任务输出向量，并提供相似度计算示例。
- 视觉任务清单与 MediaPipe Vision 任务基本对齐。

---

## 阶段四：跨模态（决策项，按需立项）

**目标**：在视觉对标完成的基础上，决定是否向音频、文本模态扩展。

> **这是决策点，不是默认承诺。** 音频与文本是两个全新的模态分支，工作量远超当前所有视觉模型之和，需基于项目定位单独评估。

### 待决策

- 项目定位是**"视觉推理框架对标 MediaPipe"**，还是**"全模态推理引擎"**？

### 若定位为全模态，则需立项：

1. **音频（Audio）**
   - Audio Classifier（音频分类）
   - Speech Recognizer / ASR（语音识别）
   - Audio Embedder（音频嵌入）
   - 需新增音频数据源、音频预处理（mel / fbank）、音频模型与音频 Node。

2. **文本（Text）**
   - Text Classifier（文本分类）
   - Text Embedder（文本嵌入，对标 USE）
   - Natural Language Processor（NER / 实体抽取）
   - 需新增文本分词、文本模型与文本 Node。

### 完成标准（若立项）

- 选定模态的各任务有可运行 example。
- 音频/文本 Node 可接入 Node/Frame 框架，与视觉任务在同一框架内组合。

---

## 阶段五：部署形态扩展（工程项，可并行）

**目标**：在原生 exe 之外，提供 Web/WASM 运行能力。

> 该阶段与模型任务无强依赖，可在任意阶段并行推进。

### 任务

1. **Web/WASM 适配**
   - 为 `model_hub` 增加 `wasm32` 分支：下载逻辑切换为 JS `fetch`（wasm-bindgen），原生分支保持不变。
   - 将 `xcap`（摄像头）用 feature 门控；Web 上改用 `getUserMedia` + Canvas 重写摄像头源，或先仅支持图片输入。
   - 用 `wasm-pack` 打包，JS 壳负责加载 `onnxruntime-web` 并初始化 `ort`。
   - 模型托管为 HTTP 资源，由 `onnxruntime-web` 拉取。

2. **部署产物规范化**
   - 提供原生 exe 与 Web 产物的构建脚本与说明。
   - 明确两类部署的模型托管与加载方式差异。

### 完成标准

- `wasm32-unknown-unknown` 目标可成功构建。
- 提供最小 Web demo，能在浏览器中加载模型并完成至少一个视觉任务推理。
- README 补充 Web 部署说明。

---

## 优先级总览

| 阶段 | 内容 | 优先级 | 性质 |
|------|------|--------|------|
| 一 | 修复 Hand/Face 流水线 + 检测多类化 | **最高** | 存量修复 |
| 二 | 手势 / 分类 / 分割 | 高 | 视觉补全 |
| 三 | 嵌入 / 风格化 / 3D 手部 / 细化 | 中 | 视觉进阶 |
| 四 | 音频 / 文本 | 决策项 | 跨模态 |
| 五 | Web/WASM 部署 | 中（可并行） | 工程扩展 |

---

## 风险与注意事项

- **ONNX Runtime 的 Web 路径成熟度低于原生**：`ort` 在 `wasm32` 上依赖 `onnxruntime-web` + wasm-bindgen，RC 版本的 Web 支持需提前验证，避免后期踩坑。
- **模型托管**：Web 部署需要模型以 HTTP 资源形式托管，与原生的本地文件加载不同，需在设计上区分。
- **精度对齐**：不同模型、不同预处理会带来数值差异，新增任务时应明确精度预期与验证方式。
- **框架抽象与落地的匹配**：Node/Frame 的多模态抽象已预留音频/文本/视频，新模态任务应尽量复用该抽象，避免另起炉灶导致框架割裂。

---

## 进度跟踪

| 阶段 | 状态 | 备注 |
|------|------|------|
| 阶段一 | 待开始 | |
| 阶段二 | 待开始 | |
| 阶段三 | 待开始 | |
| 阶段四 | 待决策 | 需明确项目定位 |
| 阶段五 | 待开始 | 可与任意阶段并行 |

> 本文件随项目推进持续更新。每个阶段完成后，更新"当前状态"与"进度跟踪"两节。
