# Changelog

本文件记录 MixPipeRust 的所有重要变更。

格式基于 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，
并遵循 [语义化版本](https://semver.org/lang/zh-CN/)。

## [0.1.3] - 2026-12-16

本版本全量对齐 MediaPipe，补齐此前未覆盖的任务，新增 5 个模型 Node 与 4 个图像增强算子。

#### GPU 执行提供者（可选加速，对标多硬件部署）
- 新增按平台拆分的 Cargo feature：`gpu-linux-openvino`（Intel 核显/CPU）、`gpu-linux-cuda`（NVIDIA 独显）、`gpu-macos-coreml`（Apple 芯片）。
- 新增 `ep_select` 模块：按编译期启用的 GPU feature 返回对应 EP 列表，未启用时返回空（CPU 默认）。
- 新增统一 Session 工厂 `onnx_model::create_session`，按编译 feature 自动挂载 EP，全库 24 处 `Session::builder` 调用收敛为该工厂；启用 GPU feature 后若硬件/运行时不可用，依赖 ort `fail_silently()` 自动回退 CPU。
- 默认仍为纯 CPU 零配置，GPU 为可选增强；ort 无 Vulkan 绑定、官方无稳定 Vulkan EP，故未走 Vulkan。

### 新增

#### 图像增强（纯 CPU，无需模型，对标 MediaPipe Image Processor）
- `Blur`（高斯模糊）、`Sharpener`（拉普拉斯锐化）、`Vignetting`（暗角）、`Bloom`（泛光）。

#### 文本检测 / 识别（对标 MediaPipe Text Detector / Recognizer）
- `OcrDet`（PP-OCRv5 mobile det）：BGR + resize_long=960 + ImageNet 归一化，概率图阈值化 + 连通域 + NMS 输出文本框。
- `OcrRec`（PP-OCRV5 mobile rec）：BGR + resize 高 48（双线性）+ ImageNet 归一化，CTC 解码（去 blank + 去连续重复）输出文本；字典 `ppocr_dict.txt` 自动下载。

#### 头发分割（对标 MediaPipe Hair Segmenter）
- `HairSegmenter`（SegFormer 人脸解析 19 类）：ImageNet 归一化，取头发类通道 sigmoid 输出掩码；头发类别索引可配置（默认 14）。

#### 深度估计（对标 MediaPipe Image Depth Estimator）
- `DepthEstimator`（MiDaS small）：ImageNet 归一化，输入 256×256，输出原图尺寸深度图。

#### 语言识别（对标 MediaPipe Language Identifier）
- `LanguageIdentifier`（XLM-RoBERTa，20 类）：分词 → ONNX → softmax → top-1 语言。

#### 人脸 Blendshape（补齐 MediaPipe Holistic 的 blendshapes 部分）
- `FaceBlendshapes`（ARKit blendshape，ResNet-18）：resize 224×224 + ImageNet 归一化，输出 51 个 ARKit 表情系数 + 27 个 Action Unit。模型经外部数据引用修补后可直接加载。

#### 音频模态（对标 MediaPipe Audio Classifier / Embedder）
- `AudioClassifier`（YAMNet，521 类音频事件）：输入 1D 音频波形，逐帧 521 类概率帧间平均取 top-5，类别名来自 `yamnet_class_map.csv`。
- `AudioEmbedder`（YAMNet，1024 维嵌入）：输入 1D 音频波形，逐帧 1024 维嵌入帧间平均。
- 两个 Node 共用 `yamnet.onnx`（平替 MediaPipe 的 .tflite 音频模型），开启音频模态。

#### 文本摘要（对标 MediaPipe Text Summarizer）
- `TextSummarizer`（T5-small booksum，Optimum ONNX）：分词（`summarize:` 前缀）→ 编码器 → 解码器自回归生成（逐 token argmax，遇 EOS 终止）→ 摘要文本。
- 注：`onnx-community/Text-Summarizer-t5-small-ONNX` 导出的 encoder 产生 NaN，改用 `WiseIntelligence/cnicu-t5-small-booksum-Optimum-ONNX` 平替，encoder 输出正常、e2e 验证生成真实摘要。

#### 模型与 Hub
- `PretrainedModel` 新增 5 个变体（OcrDet/OcrRec/HairSegmenter/DepthEstimator/LanguageIdentifier）与对应 `ModelType`。
- `download_if_missing` 补全新模型与辅助文件（`ppocr_dict.txt`、`lang_tokenizer.json`）映射。
- 新增 4 个 e2e 示例（ocr/depth/hair/language）。

### 修复
- OCR 预处理修正 BGR 通道映射（输入 RGB → 模型 BGR）与双线性缩放，Python 对照验证识别准确。

## [0.1.2] - 2025-12-15

本版本完成 ROADMAP 全部四个阶段，对齐 MediaPipe 的视觉与文本任务覆盖，并补齐工程化收尾。

### 新增

#### 阶段一：检测 / 姿态 / 流水线
- **RTMDet 多类检测**：移除 person 限定，支持 COCO 80 类；新增 `COCO_CLASSES`、`class_name(label)`、可配置 `score_thresh`（默认 0.3）。
- **Face 流水线**：改用 `MediaPipeFaceDetection` 检测人脸 → 裁剪 → `RTMPose-Face`(68)，坐标回映。
- **Hand 流水线（两段式）**：新增 `HandPipeline`——RtmDet 检人 → WholeBody(133) 定位手部 → 按手部关键点算 bbox → 裁剪每只手 → `RTMPose-Hand`(21) 精修 → 两级坐标回映。
- `Detector` 枚举统一检测器抽象，`Pipeline` 按姿态变体自动选检测器。

#### 阶段二：分类 / 分割 / 手势
- `Classifier`（MobileNetV3Small，ImageNet 1000 类，top-k + softmax）。
- `Segmenter`（U2Net，前景掩码，`infer` + `foreground_ratio`）。
- `GestureRecognizer`（21 关键点几何规则分类：张开/握拳/点赞/OK/指向/剪刀手）。

#### 阶段三：嵌入 / 风格化 / 动物
- `Embedder`（MobileNetV3，576 维）、`ClipEmbedder`（CLIP ViT-B/32，512 维），均支持原生同步与 WASM 异步推理。
- `Stylizer`（AnimeGANv2 人脸风格化）。
- `AnimalLandmarker`（RTMPose-Animal，17 关键点）。

#### 阶段四：文本模态
- `TextEmbedder`（all-MiniLM-L6-v2，384 维，注意力加权均值池化）。
- `TextClassifier`（BERT 文本分类，top-k）。
- `TextNer`（BERT，CONLL03 BIO，9 类，BIO 解码含字符区间）。

#### 模型获取
- 经 hf-mirror.com 补齐 CLIP / AnimeGAN / BERT 等模型，统一 `model_hub` 自动下载缓存。

### 修复
- 修复 Face / Hand 预置流水线"不好使"问题（根因：裁剪来源错误，改用对应检测器 / 两段式精修）。
- 修复手势握拳判定（原 `!extended.iter().any()` 恒假，改为拇指+食指均收拢）。

### 工程化
- **单元测试**：为手势 / 余弦相似度 / softmax / BIO 解码 / NMS 补充 23 项纯逻辑测试。
- **API 文档**：重写 `docs/API.md`，覆盖全部 Node、Pipeline/HandPipeline、WASM 与节点覆盖表。
- **发布脚本**：`scripts/build-native.sh`（原生 release）、`scripts/build-web.sh`（WASM）。
- **测试条目**：`Cargo.toml` 显式声明 `[[test]]` 集成测试条目 `tests/api.rs`，从 crate 外部覆盖公开 API（手势分类/类别名/余弦相似度/序列化），与各模块内单元测试互补。
- **全模型纯逻辑测试**：为 rtmpose（simcc 解码/peak）、stylizer（预处理/最近邻缩放）、segmenter（预处理/掩码缩放）、movenet（单/多姿态解码）、face_detection（sigmoid/解码）、face_landmark（解码）、pipeline（裁剪/坐标回映/手部 bbox）、text_classifier（softmax）、text_embedder（均值池化）补齐单元测试，单元测试由 23 项增至 56 项。
- **模型 Hub 完善**：ModelScope hub 已含全部 19 个模型（.onnx + labels + tokenizer + u2net 外部数据）；`download_if_missing` 补全辅助文件映射，model_hub 新增 `download_file_by_name`，三个文本模型的 `from_pretrained` 改为自动下载 tokenizer，hub 端到端可用。
- **LICENSE**：补充 MIT LICENSE。

## [0.1.1]

- 基础检测 / 姿态框架，`RtmDet`(person)、`RtmPose`(Body/Face/Hand/WholeBody)、`Pipeline`、`Visualizer`、`model_hub`。

## [0.1.0]

- 初始框架：`Node`/`Frame`/`Pipeline` 抽象，ONNX Runtime 推理骨架。
