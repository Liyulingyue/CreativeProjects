# MixPipeRust 路线图

> **定位**：受 MediaPipe 启发，用 Rust 编写的可组合多模态推理流水线框架。
> **对标目标**：在视觉推理任务覆盖与流水线体验上对标 [MediaPipe Tasks API](https://ai.google.dev/edge/mediapipe/solutions)，以纯 Rust + ONNX Runtime 的方式提供等价能力，并支持原生 exe 与 Web/WASM 部署。

本路线图基于当前模型覆盖与 MediaPipe 任务清单的差距分析制定，分阶段推进。每个阶段列出**目标、任务、所需模型、完成标准**。

---

## 当前状态（基线）

### 已支持的模型与任务

| 任务 | 模型 | 状态 |
|------|------|------|
| 目标检测 | RTMDet-Tiny | ✅ 多类（COCO 80 类） |
| 人体姿态 | MoveNet-SinglePose-Lightning / Thunder | ✅ |
| 多人姿态 | MoveNet-MultiPose-Lightning | ✅ |
| 全身姿态 | RTMPose-WholeBody (133) | ✅ |
| 人体姿态(备选) | RTMPose-Body (17) | ✅ |
| 人脸检测 | MediaPipe FaceDetection FullRange / ShortRange | ✅ |
| 人脸关键点 | MediaPipe FaceLandmark (468) | ✅ |
| 人脸关键点(备选) | RTMPose-Face (68) | ✅（Face 流水线，配合人脸检测器） |
| 手部关键点 | RTMPose-Hand (21) | ✅（Hand 流水线，两段式） |
| 图像分类 | MobileNetV3-Small | ✅（Classifier Node，ImageNet 1000 类） |
| 图像嵌入 | MobileNetV3-Embed / CLIP-ViT-B/32 | ✅（Embedder/ClipEmbedder Node，CLIP 对齐 MediaPipe） |
| 人像分割 | U2Net | ✅（Segmenter Node，前景掩码） |
| 人脸风格化 | AnimeGANv2 | ✅（Stylizer Node，照片→动漫风格，对齐 MediaPipe） |
| 动物关键点 | RTMPose-Animal | ✅（AnimalLandmarker Node，17 关键点，对齐 MediaPipe Animal Landmarker） |
| 文本嵌入 | all-MiniLM-L6-v2 | ✅（TextEmbedder Node，384 维，对齐 USE） |
| 文本分类 | BERT-Sentiment | ✅（TextClassifier Node，3 类） |
| 命名实体识别 | BERT-NER | ✅（TextNer Node，CONLL03 BIO，9 类） |
| 文本检测 | PP-OCRv5 mobile det | ✅（OcrDet Node，概率图+连通域+NMS，对齐 MediaPipe Text Detector） |
| 文本识别 | PP-OCRV5 mobile rec | ✅（OcrRec Node，CTC 解码，对齐 MediaPipe Text Recognizer） |
| 头发分割 | SegFormer 人脸解析 | ✅（HairSegmenter Node，19 类，对齐 MediaPipe Hair Segmenter） |
| 深度估计 | MiDaS small | ✅（DepthEstimator Node，对齐 MediaPipe Image Depth Estimator） |
| 语言识别 | XLM-RoBERTa | ✅（LanguageIdentifier Node，20 类，对齐 MediaPipe Language Identifier） |
| 人脸 Blendshape | ARKit blendshape（ResNet-18）| ✅（FaceBlendshapes Node，51 表情系数 + 27 AU，补齐 Holistic 的 blendshapes） |
| 音频分类 | YAMNet（521 类）| ✅（AudioClassifier Node，对齐 MediaPipe Audio Classifier） |
| 音频嵌入 | YAMNet（1024 维）| ✅（AudioEmbedder Node，对齐 MediaPipe Audio Embedder） |
| 文本摘要 | T5-small booksum | ✅（TextSummarizer Node，seq2seq 自回归生成，对齐 MediaPipe Text Summarizer） |
| 图像增强 | 纯 CPU 算子 | ✅（Blur/Sharpener/Vignetting/Bloom，对齐 MediaPipe Image Processor） |

### 已具备的框架能力

- 可组合流水线：检测器 → 裁剪 → `RtmPose` → 坐标回映，输出 `Vec<Person>`
- **检测器抽象**：`Detector` 枚举统一 `RtmDet`（检人）/ `MediaPipeFaceDetection`（检人脸），Pipeline 按姿态变体自动选检测器
- **两段式 HandPipeline**：`RtmDet` 检人 → `RtmPose-WholeBody` 定位手部 → 裁剪手 → `RtmPose-Hand` 精修 → 两级坐标回映
- **分类/分割/嵌入/手势 Node**：`Classifier`（MobileNetV3，ImageNet 1000 类）、`Segmenter`（U2Net，前景掩码）、`Embedder`（MobileNetV3 倒数第二层，576 维嵌入 + 余弦相似度）、`GestureRecognizer`（基于手部关键点的几何分类，无模型）
- **OCR 流水线**：`OcrDet` 检文本行 → 裁剪 → `OcrRec` 识别，形成完整 OCR
- **图像增强算子**：`Blur` / `Sharpener` / `Vignetting` / `Bloom`（纯 CPU，无需模型）
- **音频 Node**：`AudioClassifier`（YAMNet，521 类）、`AudioEmbedder`（YAMNet，1024 维），输入为 16kHz 单声道 f32 波形
- 自动下载：从 ModelScope 按需下载、缓存模型
- 图像预处理：resize / resize_to_fit / normalize / color_convert / 图像增强
- 数据源：摄像头（`xcap`）、图片
- 可视化：边界框、关键点、骨架（COCO-17 / WholeBody-133 / Face-68 / Hand-21）
- 部署：原生 exe（`cargo build --release`）
- **GPU EP 支持**：按平台拆 feature（`gpu-linux-openvino`/`gpu-linux-cuda`/`gpu-macos-coreml`）+ `ep_select` 模块 + 统一 Session 工厂挂载执行提供者，默认 CPU 零配置，启用后无运行时自动回退 CPU

### 已知问题

- ~~`RtmPoseFace` / `RtmPoseHand` 流水线"不好使"~~（阶段一已修复：Face 改用人脸检测器，Hand 采用两段式 WholeBody→Hand 精修）
- ~~`RtmDetTiny` 仅检测 person~~（阶段一已修复：支持 COCO 80 类多类检测，阈值可配置）
- **物体关键点（Object Landmarker）**：需按物体类型专用模型，HF/ModelScope 暂无现成 ONNX 版本；框架 Node 抽象已支持（`AnimalLandmarker` 已示范关键点模式），待模型就位即可接入
- Node/Frame 多模态抽象（音频/文本/视频）已搭骨架，但尚未落地实际任务
- Web/WASM 部署尚未适配（见 §5）
- **GPU 执行提供者（EP）**：✅ 已支持。按平台拆 Cargo feature（`gpu-linux-openvino` / `gpu-linux-cuda` / `gpu-macos-coreml`）+ `ep_select` 模块运行时按编译 feature 返回 EP，统一 Session 工厂挂载；默认 CPU 零配置，启用 GPU feature 后无运行时自动回退 CPU。ort 无 Vulkan 绑定、官方无稳定 Vulkan EP，故未走 Vulkan
- WholeBody 手部关键点索引（91-111 / 112-132）采用 mmpose 标准布局，待清晰人像实测复验左右手归属（不影响功能正确性）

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

> **状态：已完成。** 根因定位：Face/Hand "不好使"并非模型或解码问题（已用 onnxruntime 实测四个模型的 I/O 契约，与 Rust 解码逻辑完全匹配），而是 `Pipeline` 用 `RtmDet`（仅检测 person）产出裁剪框，喂给期望紧贴人脸/手部的 `RTMPose-Face`/`RTMPose-Hand`，裁剪区域不对。修复方式见下。

**目标**：让当前所有预置 Pipeline 开箱即用，并解除检测能力的关键瓶颈。

### 任务

1. **修复 Hand Landmarker 流水线** ✅
   - 根因：`RtmDet` 仅检测 person，给出的是人体裁剪框，而 `RTMPose-Hand` 期望紧贴手部的裁剪。
   - 修复：采用**两段式**——`RtmDet` 检人 → 裁剪人体 → `RTMPose-WholeBody(133)` 定位手部（取手部关键点区间算手的 bbox）→ 裁剪每只手 → `RTMPose-Hand(21)` 精修 → 两级坐标回映。不引入新模型，复用 WholeBody 定位手部。
   - 新增 `HandPipeline`，复用 `Visualizer::hand21()`。

2. **修复 Face Landmarker（RTMPose-Face）流水线** ✅
   - 根因：同上，人体裁剪框不适合 `RTMPose-Face`（期望紧贴人脸）。
   - 修复：引入 `Detector` 抽象，Face 变体自动选用 `MediaPipeFaceDetection` 作为检测器，产出人脸裁剪后送入 `RTMPose-Face`。
   - 适用边界：`RTMPose-Face(68)` 用于与检测串联的轻量人脸流水线；`MediaPipe FaceLandmark(468)` 用于独立高精度人脸关键点。

3. **Object Detector 泛化到多类** ✅
   - 将 RTMDet 从"仅 person"扩展为 COCO 80 类多类检测：移除 `label == 0` 过滤，新增类别名查询，阈值可配置（默认 0.3）。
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

> **状态：已完成。**

**目标**：补齐 MediaPipe 最具辨识度、使用频率最高的视觉任务。

### 任务

1. **Gesture Recognizer（手势识别）** ✅
   - 在阶段一修好的 Hand 流水线之上构建手势分类层，复用手部 21 关键点。
   - 采用**基于手部关键点的几何分类器**（无模型）：以各指尖到手腕的距离（归一化）判断手指伸直，结合拇指-食指间距识别 OK，分类张开/握拳/点赞/OK/指向/剪刀手等常见手势。类别集可通过扩展匹配分支自定义。

2. **Image Classifier（图像分类）** ✅
   - 接入 MobileNetV3Small（ImageNet 1000 类），由 torchvision 预训练权重导出 ONNX（避开 keras 3.x 权重兼容问题）。
   - 提供 `Classifier` Node，输出类别与置信度（top-k）。

3. **Background Remover / Image Segmenter（人像分割）** ✅
   - 接入 U2Net（显著目标分割，适用于人像），由 DAMO 版 `pytorch_model.pt` 导出 ONNX。
   - 提供 `Segmenter` Node 输出前景掩码，示例生成透明背景 PNG。

### 所需模型

- 手势：无模型（几何规则分类）
- 图像分类：MobileNetV3Small ONNX（torchvision 预训练导出）+ ImageNet 1000 类名
- 人像分割：U2Net ONNX（DAMO `pytorch_model.pt` 导出）

### 完成标准

- 手势识别、图像分类、人像分割各有一个可运行的 example，输出符合预期 ✅
- 三类任务均以 Node 形式接入，可与其他 Node 组合进流水线 ✅
- 模型可从 ModelScope 自动下载（沿用 `model_hub` 机制）✅（分类/分割模型经 `download_if_missing` 缓存优先加载）

---

## 阶段三：视觉进阶与嵌入能力（完善覆盖）

> **状态：已完成（MediaPipe 对齐部分）。** 图像嵌入（CLIP，对齐 MediaPipe Image Embedder）与人脸风格化（AnimeGANv2，对齐 MediaPipe Face Stylizer）均已完成，经 hf-mirror 获取模型。3D 手部 / 检测细化并非 MediaPipe 标准视觉任务，为路线图自设进阶项，待模型资源。

**目标**：补齐 MediaPipe 的进阶视觉任务与嵌入能力，完成视觉任务的完整对标。

### 任务

1. **Image Embedder（图像嵌入）** ✅
   - 接入图像嵌入模型，输出向量，支持相似度比较等下游用途。
   - 实现：经 hf-mirror 获取 CLIP ViT-B/32，导出视觉编码器 + 投影为 ONNX（512 维），提供 `ClipEmbedder` Node 与 `cosine_similarity`，对齐 MediaPipe Image Embedder（基于 CLIP）；另保留 MobileNetV3 `Embedder`（576 维）作为备选。

2. **Face Stylizer（人脸风格化）** ✅
   - MediaPipe 提供人脸风格化任务。经 hf-mirror 获取 AnimeGANv2 `face_paint_512_v2_0.onnx`（已是 ONNX），提供 `Stylizer` Node，照片 → 动漫风格，输出原图尺寸的风格化图像。

3. **Animal Landmarker（动物关键点）** ✅
   - MediaPipe 提供动物关键点任务。经 hf-mirror 获取 RTMPose-Animal-AP10K `rtm_animal_fp16.onnx`，提供 `AnimalLandmarker` Node（复用 RTMPose 预处理/解码），输出 17 个动物关键点。

4. **Hand Poser（3D 手部姿态）** ⏳ 待模型（非 MediaPipe 标准任务）
   - 路线图自设进阶项，需 3D 手部姿态模型。经 hf-mirror 搜索未找到可用的 3D 手部 ONNX 模型，暂未落地。

5. **Object Refiner（检测后细化）** ⏳ 待模型（非 MediaPipe 标准任务）
   - 路线图自设进阶项，需检测细化模型。经 hf-mirror 搜索仅有 Deformable DETR 等完整检测器，非轻量细化器，暂未落地。

### 所需模型

- 图像嵌入：CLIP ViT-B/32（已完成，对齐 MediaPipe）✅；MobileNetV3 嵌入（备选）✅
- 人脸风格化：AnimeGANv2 ONNX（已完成，对齐 MediaPipe）✅
- 动物关键点：RTMPose-Animal ONNX（已完成，对齐 MediaPipe）✅
- 3D 手部姿态模型（待获取，非 MediaPipe 任务，hf-mirror 无可用模型）
- 检测细化模型（待获取，非 MediaPipe 任务，hf-mirror 无合适轻量模型）

### 完成标准

- 嵌入任务输出向量，并提供相似度计算示例 ✅
- 视觉任务清单与 MediaPipe Vision 任务对齐：9/9 已覆盖（含人脸风格化）✅

---

## 阶段四：跨模态（决策项，按需立项）

> **状态：大部分完成。** 文本（嵌入、分类、NER，另有摘要与语言识别）和音频（分类、嵌入）均已落地；语音识别（ASR）未做，模态定位仍待明确。

**目标**：在视觉对标完成的基础上，决定是否向音频、文本模态扩展。

> **这是决策点，不是默认承诺。** 音频与文本是两个全新的模态分支，工作量远超当前所有视觉模型之和，需基于项目定位单独评估。

### 待决策

- 项目定位是**"视觉推理框架对标 MediaPipe"**，还是**"全模态推理引擎"**？

### 若定位为全模态，则需立项：

1. **音频（Audio）**
   - **Audio Classifier（音频分类）✅**
     - YAMNet（521 类），提供 `AudioClassifier` Node，示例见 `examples/audio.rs`。
   - Speech Recognizer / ASR（语音识别）：未做
   - **Audio Embedder（音频嵌入）✅**
     - YAMNet（1024 维），提供 `AudioEmbedder` Node。
   - 需新增音频数据源、音频预处理（mel / fbank）、音频模型与音频 Node。
     音频模型与 Node 已就位，输入为 16kHz 单声道的 f32 波形；目前没有专门的音频数据源，
     示例里是手工读取原始 PCM 文件。

2. **文本（Text）**
   - **Text Classifier（文本分类）✅**
     - 经 hf-mirror 获取印尼 BERT 情感分类器，导出 ONNX（含分类头，动态序列长度），
       提供 `TextClassifier` Node（分词 → Transformer → softmax → 类别），输出 top-k。
   - **Text Embedder（文本嵌入，对标 USE）✅**
     - 经 hf-mirror 获取 sentence-transformers all-MiniLM-L6-v2 的 ONNX，配合 Bert 分词器，
       提供 `TextEmbedder` Node（分词 → Transformer → 均值池化 → 384 维），含余弦相似度。
   - **NER / 实体抽取 ✅**
     - 经 hf-mirror 获取 BERT NER（SubegSingh/bert-finetuned-ner），导出 ONNX（逐 token 输出），
       提供 `TextNer` Node（分词 → Transformer → 逐 token argmax → BIO 解码 → 实体），
       输出实体列表（含字符区间）。
   - 需新增文本分词、文本模型与文本 Node。✅（文本分词/模型/Node 均已就位）

### 完成标准（若立项）

- 选定模态的各任务有可运行 example。✅（文本与音频均有示例）
- 音频/文本 Node 可接入 Node/Frame 框架，与视觉任务在同一框架内组合。✅（`TextEmbedder`、`AudioClassifier`、`AudioEmbedder` 均实现 Node）

---

## 阶段五：部署形态扩展（工程项，可并行）

> **状态：部分完成。** `wasm32-unknown-unknown` 目标可成功构建、wasm 包与 demo 脚手架就绪；浏览器内实际推理受 `ort` 的 wasm 运行时后端限制（见下）。

**目标**：在原生 exe 之外，提供 Web/WASM 运行能力。

> 该阶段与模型任务无强依赖，可在任意阶段并行推进。

### 任务

1. **Web/WASM 适配** ✅（构建层）/ ⏳（运行时）
   - ✅ `model_hub` 增加 `wasm32` 分支：原生用 reqwest 下载到缓存，Web 占位（由 `onnxruntime-web` fetch）。
   - ✅ `xcap`（摄像头）feature 门控；Web 暂仅支持图片输入。
   - ✅ `Cargo.toml` 按目标拆分依赖（原生 tokio/reqwest，Web wasm-bindgen/wasm-bindgen-futures）；`ort` 在 wasm32 禁用 `download-binaries`、启用 `alternative-backend`。
   - ✅ 模型结构 cfg 门控：原生同步 API（`from_file`/`infer`），`Embedder` 额外提供 Web 异步 API（`from_url`/`infer_async`）。
   - ✅ `wasm-pack` 打包，`src/wasm.rs` 暴露 wasm-bindgen 绑定，`web/demo.html` 脚手架就绪。
   - ⏳ 浏览器内实际推理：当前 `ort 2.0.0-rc.13` 的 `wasm32` 运行时后端为 stub（`Unimplemented`），需 `ort` 提供可用的 `onnxruntime-web` 后端（或升级版本）后即可跑通。

2. **部署产物规范化** ✅
   - ✅ `scripts/build-web.sh` 构建脚本（wasm-pack + 模型拷贝）。
   - ✅ README 补充 Web 部署说明，明确原生/Web 的模型托管与加载方式差异。

### 完成标准

- `wasm32-unknown-unknown` 目标可成功构建 ✅
- 最小 Web demo 脚手架就绪（HTML+JS+wasm 包）✅；浏览器内实际推理 ⏳ 待 `ort` wasm 后端可用
- README 补充 Web 部署说明 ✅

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
| 阶段一 | ✅ 已完成 | Face 改用人脸检测器；Hand 采用两段式 WholeBody→Hand 精修；RTMDet 多类化（COCO 80 类、阈值可配置）；新增 `Detector` 抽象与 `HandPipeline`；新增 face_pipeline / hand_pipeline 示例 |
| 阶段二 | ✅ 已完成 | 新增 `Classifier`(MobileNetV3)、`Segmenter`(U2Net)、`GestureRecognizer`(关键点几何分类) 三类 Node 及示例；模型经 torchvision/DAMO 预训练权重导出 ONNX |
| 阶段三 | ✅ 完成（MediaPipe 对齐部分） | 图像嵌入（CLIP）、人脸风格化（AnimeGANv2）、动物关键点（RTMPose-Animal）均已完成，对齐 MediaPipe；3D 手部/检测细化为非 MediaPipe 进阶项，hf-mirror 无可用模型待资源 |
| 阶段四 | ✅ 大部分完成 | 文本模态齐备（嵌入、分类、NER，另有摘要与语言识别）；音频分类与音频嵌入（YAMNet）已完成；语音识别（ASR）未做，模态定位待明确 |
| 阶段五 | ⚠️ 部分完成 | wasm32 目标可成功构建、wasm 包与 demo 脚手架就绪；浏览器内实际推理受 `ort` wasm 运行时后端（stub/Unimplemented）限制待后端可用 |

> 本文件随项目推进持续更新。每个阶段完成后，更新"当前状态"与"进度跟踪"两节。
