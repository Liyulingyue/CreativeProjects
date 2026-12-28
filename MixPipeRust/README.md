# MixPipeRust

受 MediaPipe 启发，用 Rust 编写的可组合多模态推理流水线框架。

## 特性

- **简洁 API**：仅需几行代码即可加载模型并运行推理
- **自动下载**：从 ModelScope 自动下载预训练模型（按需下载，只下载你需要的）
- **流水线支持**：串联检测 + 姿态模型，实现端到端推理
- **可视化支持**：内置 Visualizer，支持绘制边界框、关键点、骨架
- **ONNX Runtime**：通过 ONNX Runtime 实现高性能推理
- **图像增强算子**：Blur / Sharpener / Vignetting / Bloom，纯 CPU 无需模型

## 对标 MediaPipe 任务覆盖

MixPipeRust 对标 [MediaPipe Tasks](https://ai.google.dev/edge/mediapipe/solutions) 的视觉与文本任务，当前覆盖情况：

| MediaPipe 任务 | MixPipeRust 实现 | 状态 |
|----------------|------------------|------|
| Face Detector | MediaPipeFaceDetection | ✅ |
| Face Landmarker | MediaPipeFaceLandmark(468) / RTMPose-Face(68) | ✅ |
| Hand Landmarker | 两段式 HandPipeline（RTMPose-Hand 21） | ✅ |
| Pose Landmarker | MoveNet / RTMPose-Body / RTMPose-WholeBody | ✅ |
| Image Classifier | Classifier（MobileNetV3，ImageNet 1000） | ✅ |
| Image Embedder | ClipEmbedder（CLIP ViT-B/32，512 维 + 余弦相似度） | ✅ |
| Object Detector | RTMDet（COCO 80 类多类） | ✅ |
| Image Segmenter | Segmenter（U2Net 前景掩码） | ✅ |
| Gesture Recognizer | GestureRecognizer（手部关键点几何分类） | ✅ |
| Face Stylizer | Stylizer（AnimeGANv2，照片→动漫风格） | ✅ |
| Animal Landmarker | AnimalLandmarker（RTMPose-Animal-AP10K，17 关键点） | ✅ |
| Text Detector | OcrDet（PP-OCRv5 mobile det） | ✅ |
| Text Recognizer | OcrRec（PP-OCRv5 mobile rec，CTC） | ✅ |
| Hair Segmenter | HairSegmenter（SegFormer 人脸解析） | ✅ |
| Image Depth Estimator | DepthEstimator（MiDaS small） | ✅ |
| Language Identifier | LanguageIdentifier（XLM-RoBERTa，20 类） | ✅ |
| Face Blendshapes | FaceBlendshapes（ARKit，51 表情系数） | ✅ |
| Audio Classifier | AudioClassifier（YAMNet，521 类） | ✅ |
| Audio Embedder | AudioEmbedder（YAMNet，1024 维） | ✅ |
| Text Summarizer | TextSummarizer（T5-small，seq2seq） | ✅ |
| Image Processor | Blur / Sharpener / Vignetting / Bloom | ✅ |

> 3D 手部姿态、检测细化为路线图自设进阶项，非 MediaPipe 标准任务。

## 支持的模型

| 模型 | 描述 | 输出 |
|------|------|------|
| RTMDet-Tiny | 目标检测（COCO 80 类，多类） | 边界框 + 类别 |
| RTMPose-Body | 人体关键点检测 | 17 关键点 |
| RTMPose-Face | 人脸关键点检测 | 68 关键点 |
| RTMPose-Hand | 手部关键点检测 | 21 关键点 |
| RTMPose-WholeBody | 全身关键点检测 | 133 关键点 |
| MoveNet-SinglePose-Lightning | 轻量级单人姿态估计 | 17 关键点 |
| MoveNet-SinglePose-Thunder | 高精度单人姿态估计 | 17 关键点 |
| MoveNet-MultiPose-Lightning | 多人姿态估计 | 最多 6 人 × 17 关键点 |
| MediaPipe-FaceDetection-FullRange | 人脸检测（远距离） | 边界框 |
| MediaPipe-FaceDetection-ShortRange | 人脸检测（近距离） | 边界框 |
| MediaPipe-FaceLandmark | 468点人脸关键点 | 468 关键点 |
| MobileNetV3-Small | 图像分类（ImageNet 1000 类） | 类别 + 置信度 |
| MobileNetV3-Embed | 图像嵌入（576 维特征向量） | 嵌入向量 |
| CLIP-ViT-B/32-Embed | 图像嵌入（CLIP 512 维，对齐 MediaPipe） | 嵌入向量 |
| U2Net | 人像/显著目标分割 | 前景掩码 |
| AnimeGANv2 | 人脸风格化（照片→动漫） | 风格化图像 |
| RTMPose-Animal | 动物关键点检测（17 关键点，对齐 MediaPipe Animal Landmarker） | 17 关键点 |
| Text-Embedder | 文本嵌入（all-MiniLM-L6-v2，384 维，对齐 USE） | 嵌入向量 |
| Text-Classifier | 文本分类（BERT 情感分类，3 类） | 类别 + 置信度 |
| Text-NER | 命名实体识别（BERT NER，CONLL03 BIO，9 类） | 实体列表 |

## 预置 Pipeline

> 单独使用MoveNet时无需使用Pipeline，直接使用MoveNet即可。

| Pipeline | 检测模型 | 姿态模型 | 适用场景 | 备注 |
|----------|----------|----------|----------|----------|
| Body | RTMDet-Tiny | RTMPose-Body | 人体全身关键点 | - |
| WholeBody | RTMDet-Tiny | RTMPose-WholeBody | 全身133关键点 | - |
| Face | MediaPipeFaceDetection | RTMPose-Face | 人脸68关键点 | 自动选用人脸检测器 |
| Hand | RTMDet-Tiny + RTMPose-WholeBody | RTMPose-Hand | 手部21关键点 | 两段式：WholeBody 定位手部 → Hand 精修 |

> **Face 流水线**：`RTMPose-Face` 期望紧贴人脸的裁剪，因此自动使用 `MediaPipeFaceDetection`
> 作为检测器（而非人体检测器）。适用于与检测串联的轻量人脸关键点；如需独立高精度
> 468 点人脸关键点，请直接使用 `MediaPipeFaceLandmark`。
>
> **Hand 流水线（两段式）**：`RTMPose-Hand` 期望紧贴手部的裁剪。先用 `RTMDet` 检测人、
> `RTMPose-WholeBody` 在人体裁剪内定位手部（133 关键点中的手部区间），按手部关键点
> 算出手的 bbox，再裁剪每只手送入 `RTMPose-Hand` 精修 21 点，最后做两级坐标回映
> （手裁剪 → 人体裁剪 → 原图）。

```rust
use mixpipe::{Pipeline, PretrainedModel};

let pipeline = Pipeline::builder()
    .detector_model(PretrainedModel::RtmDetTiny)
    .pose_model(PretrainedModel::RtmPoseWholeBody)  // 或 Body, Face, Hand
    .build()?;
```

**手部流水线**使用独立的 `HandPipeline`（两段式）：

```rust
use mixpipe::{HandPipeline, PretrainedModel};

let pipeline = HandPipeline::builder()
    .detector_model(PretrainedModel::RtmDetTiny)
    .wholebody_model(PretrainedModel::RtmPoseWholeBody)
    .hand_model(PretrainedModel::RtmPoseHand)
    .build()?;

let hands = pipeline.run(&pixels, width, height)?;  // Vec<Person>，每项为一只手（bbox + 21 关键点）
```

## 快速开始

### RTMDet + RTMPose 流水线

```rust
use mixpipe::{RtmDet, RtmPose, PretrainedModel, Pipeline};

// 方式一：自动下载（推荐，首次使用时自动从 ModelScope 下载）
let model = RtmDet::from_pretrained(PretrainedModel::RtmDetTiny)?;
// 方式二：使用本地模型
// let model = RtmDet::from_file("path/to/your/rtmdet.onnx")?;

let detections = model.infer(&pixels, width, height)?;

// 姿态估计流水线（自动下载模型）
let pipeline = Pipeline::builder()
    .detector_model(PretrainedModel::RtmDetTiny)
    .pose_model(PretrainedModel::RtmPoseWholeBody)
    .build()?;

// 或使用本地模型：
// let pipeline = Pipeline::builder()
//     .detector("path/to/rtmdet.onnx")
//     .pose("path/to/rtmpose.onnx")
//     .build()?;

let persons = pipeline.run(&pixels, width, height)?;
for person in persons {
    println!("bbox={:?}", person.bbox);
    for kp in person.keypoints {
        println!("  ({:.1}, {:.1}) conf={:.3}", kp.x, kp.y, kp.confidence);
    }
}
```

### MoveNet 单独使用

```rust
use mixpipe::{MoveNet, MoveNetVariant, PretrainedModel, download_model_blocking};

let model_path = download_model_blocking(PretrainedModel::MoveNetSinglePoseThunder)?;
let model = MoveNet::from_file(&model_path, MoveNetVariant::SinglePoseThunder)?;

let keypoints = model.infer(&pixels, width, height)?;
for (i, person) in keypoints.iter().enumerate() {
    println!("Person {}:", i);
    for (j, kp) in person.iter().enumerate() {
        println!("  kp{}: ({:.1}, {:.1}) conf={:.3}", j, kp.x, kp.y, kp.confidence);
    }
}
```

## 分类 / 分割 / 手势（阶段二 Node）

### 图像分类

```rust
use mixpipe::{Classifier, PretrainedModel};

let classifier = Classifier::from_pretrained(PretrainedModel::MobileNetV3Small)?;
let results = classifier.infer_top_k(&pixels, width, height, 5)?;
for c in results {
    println!("{} ({}) 置信度={:.3}", c.label, c.index, c.score);
}
```

### 人像分割（背景移除）

```rust
use mixpipe::{Segmenter, PretrainedModel};

let segmenter = Segmenter::from_pretrained(PretrainedModel::U2Net)?;
let mask = segmenter.infer(&pixels, width, height)?;  // Vec<f32>，[0,1] 前景掩码
// 用 mask 作 alpha 即可生成透明背景
```

### 手势识别（复用手部关键点）

```rust
use mixpipe::{GestureRecognizer, HandPipeline, PretrainedModel};

let pipeline = HandPipeline::builder()
    .detector_model(PretrainedModel::RtmDetTiny)
    .wholebody_model(PretrainedModel::RtmPoseWholeBody)
    .hand_model(PretrainedModel::RtmPoseHand)
    .build()?;
let hands = pipeline.run(&pixels, width, height)?;

let gesture = GestureRecognizer::new();
for hand in hands {
    let g = gesture.classify(&hand.keypoints);
    println!("{} ({:.3})", g.name, g.confidence);
}
```

### 图像嵌入

```rust
use mixpipe::{ClipEmbedder, PretrainedModel};

let embedder = ClipEmbedder::from_pretrained(PretrainedModel::ClipViTB32Embed)?;  // CLIP，对齐 MediaPipe
let e1 = embedder.infer(&pixels1, w1, h1)?;   // 512 维向量
let e2 = embedder.infer(&pixels2, w2, h2)?;
let sim = ClipEmbedder::cosine_similarity(&e1, &e2);  // 余弦相似度
```

### 文本嵌入

```rust
use mixpipe::{TextEmbedder, PretrainedModel};

let embedder = TextEmbedder::from_pretrained(PretrainedModel::TextEmbedderModel)?;  // 384 维
let e1 = embedder.infer("一只猫在沙发上睡觉")?;
let e2 = embedder.infer("猫正睡在沙发上");
let sim = TextEmbedder::cosine_similarity(&e1, &e2);  // 余弦相似度
```

### 文本分类

```rust
use mixpipe::{TextClassifier, PretrainedModel};

let classifier = TextClassifier::from_pretrained(PretrainedModel::TextClassifierModel)?;
let results = classifier.infer("文本内容", 3)?;  // top-3
for c in results {
    println!("{} ({}) 置信度={:.3}", c.label, c.index, c.score);
}
```

### 命名实体识别（NER）

```rust
use mixpipe::{TextNer, PretrainedModel};

let ner = TextNer::from_pretrained(PretrainedModel::TextNerModel)?;
let entities = ner.infer("Barack Obama was born in Hawaii")?;
for e in entities {
    println!("[{}] \"{}\" 区间=[{},{})", e.label, e.text, e.start, e.end);
}
```

## 文档

- [API 文档](docs/API.md)：全部 Node / 流水线 / 核心类型的用法。
- [性能 Benchmark](docs/BENCHMARK.md)：各模型 CPU 推理耗时实测。

## 安装

```toml
[dependencies]
mixpipe = "0.1"
image = "0.25"  # 用于图片加载
```

## GPU 加速（可选）

默认纯 CPU 推理，零配置开箱即用。如需 GPU 加速，按硬件平台启用对应 feature，**单一构建产物可适配多硬件**，无需运行时配置——启用后若硬件/运行时不可用，自动回退 CPU：

| 硬件 | feature | 说明 |
|------|---------|------|
| Intel 核显 / CPU | `gpu-linux-openvino` | OpenVINO EP，Intel 核显/CPU 友好 |
| NVIDIA 独显 | `gpu-linux-cuda` | CUDA EP |
| Apple 芯片 | `gpu-macos-coreml` | CoreML EP，Apple 神经引擎 |

```bash
# Intel 核显
cargo build --features gpu-linux-openvino
# NVIDIA 独显
cargo build --features gpu-linux-cuda
# Apple 芯片
cargo build --features gpu-macos-coreml
```

> **原理**：按平台拆 feature（编译期链接对应 EP 后端）+ `ep_select` 模块运行时按编译 feature 返回 EP 列表，由统一 Session 工厂挂载。未启用任何 GPU feature 时等价于默认 CPU 后端。ort 无 Vulkan 绑定、官方无稳定 Vulkan EP，故不走 Vulkan。

## 示例

```bash
# 检测示例
cargo run --example detection

# 姿态估计示例
cargo run --example pose_estimation

# Pipeline 完整流程示例
cargo run --example pipeline

# 可视化示例
cargo run --example visualization

# MoveNet 单人姿态估计示例
cargo run --example movenet_test -- /path/to/image.png

# MediaPipe FaceDetection 示例（自动下载模型）
cargo run --example face_detection_test -- /path/to/image.jpg

# MediaPipe FaceLandmark 示例（自动下载模型）
cargo run --example face_landmark_test -- /path/to/image.jpg

# Face 流水线示例（人脸检测 + RTMPose-Face，自动下载模型）
cargo run --example face_pipeline -- /path/to/image.jpg

# Hand 流水线示例（两段式 WholeBody→Hand，自动下载模型）
cargo run --example hand_pipeline -- /path/to/image.jpg

# 图像分类示例（MobileNetV3，自动下载模型）
cargo run --example classifier_test -- /path/to/image.jpg

# 人像分割示例（U2Net，输出透明背景，自动下载模型）
cargo run --example segmenter_test -- /path/to/image.jpg

# 手势识别示例（两段式 Hand + 几何分类，自动下载模型）
cargo run --example gesture_test -- /path/to/image.jpg

# 图像嵌入示例（CLIP，自动下载模型；可选 mobilenet 用 MobileNetV3）
cargo run --example embedder_test -- /path/to/image1.jpg /path/to/image2.jpg [clip|mobilenet]

# 人脸风格化示例（AnimeGANv2，自动下载模型）
cargo run --example stylizer_test -- /path/to/face.jpg

# 动物关键点示例（RTMPose-Animal，自动下载模型）
cargo run --example animal_landmarker_test -- /path/to/animal.jpg

# 文本嵌入示例（all-MiniLM-L6-v2，自动下载模型）
cargo run --example text_embedder_test -- "文本1" "文本2"

# 文本分类示例（BERT 情感分类，自动下载模型）
cargo run --example text_classifier_test -- "文本"

# 命名实体识别示例（BERT NER，自动下载模型）
cargo run --example text_ner_test -- "文本"
```

## 可视化

### RTMPose 可视化

```rust
use mixpipe::{Pipeline, PretrainedModel, Visualizer};

let pipeline = Pipeline::builder()
    .detector_model(PretrainedModel::RtmDetTiny)
    .pose_model(PretrainedModel::RtmPoseBody)
    .build()?;

let persons = pipeline.run(&pixels, w, h)?;

let mut img = image::open("input.jpg")?.to_rgb8();
let viz = Visualizer::coco17();  // 或 wholebody133(), face68(), hand21()

for person in &persons {
    viz.draw_person(&mut img, person);
}

img.save("output.png")?;
```

### MoveNet 可视化

```rust
use mixpipe::{MoveNet, MoveNetVariant, PretrainedModel, download_model_blocking};

let model_path = download_model_blocking(PretrainedModel::MoveNetSinglePoseThunder)?;
let model = MoveNet::from_file(&model_path, MoveNetVariant::SinglePoseThunder)?;

let keypoints = model.infer(&pixels, width, height)?;

let mut img = image::open("input.jpg")?.to_rgb8();
model.draw(&mut img, &keypoints);  // 内置绘制方法

img.save("output.png")?;
```

### MediaPipe FaceDetection 可视化

```rust
use mixpipe::{MediaPipeFaceDetection, PretrainedModel, download_model_blocking};

let model_path = download_model_blocking(PretrainedModel::MediaPipeFaceDetectionFullRange)?;
let model = MediaPipeFaceDetection::from_file(&model_path)?;

let detections = model.infer(&pixels, width, height)?;

let mut img = image::open("input.jpg")?.to_rgb8();
for det in &detections {
    // 绘制边界框
    let [x1, y1, x2, y2] = det.bbox;
    // ... 绘制代码
}

img.save("output.png")?;
```

### MediaPipe FaceLandmark 可视化

```rust
use mixpipe::{MediaPipeFaceLandmark, PretrainedModel, download_model_blocking};

let model_path = download_model_blocking(PretrainedModel::MediaPipeFaceLandmark)?;
let model = MediaPipeFaceLandmark::from_file(&model_path)?;

let keypoints = model.infer(&pixels, width, height)?;

let mut img = image::open("input.jpg")?.to_rgb8();
model.draw(&mut img, &keypoints);  // 内置绘制方法

img.save("output.png")?;
```

## Web/WASM 部署

MixPipeRust 支持编译为 WebAssembly，在浏览器中运行视觉推理。当前以**图像嵌入（Embedder）**作为 Web 入口。

### 构建

```bash
bash scripts/build-web.sh
```

脚本会：
1. 用 `wasm-pack` 构建 wasm 包到 `web/pkg/`；
2. 把嵌入模型拷贝到 `web/models/`（供浏览器 fetch）。

### 运行 demo

```bash
cd web && python3 -m http.server 8080
# 浏览器打开 http://localhost:8080/demo.html
```

demo 页面可选择两张图片，加载模型后计算嵌入与余弦相似度。

### 架构说明

- **原生 vs Web 的模型加载差异**：原生从 ModelScope 下载到本地缓存、按文件加载（`commit_from_file`）；Web 无文件系统，由 `onnxruntime-web` 通过 `fetch` 直接从 URL 加载（`Embedder::from_url` + `commit_from_url`）。
- **同步 vs 异步**：`ort` 在 `wasm32` 下为异步后端（`commit_from_url`/`run_async`），故 `Embedder` 在 Web 下提供 `from_url`/`infer_async`；原生保持同步 `from_file`/`infer`。其余模型结构（RtmDet/RtmPose/Classifier/Segmenter 等）当前为原生专用，Web 入口以 Embedder 为最小可用示例。
- **摄像头**：原生用 `xcap`（`camera` feature 门控）；Web 暂仅支持图片输入。

> **运行时限制**：当前 `ort 2.0.0-rc.13` 的 `wasm32` 运行时后端为 stub（`Unimplemented`），wasm 包可成功构建、demo 脚手架就绪，但浏览器内实际推理需等待 `ort` 提供可用的 `onnxruntime-web` 后端（或升级 `ort` 版本）。构建与产物结构已验证，运行时待后端就绪后即可跑通。

## 许可证

MIT
