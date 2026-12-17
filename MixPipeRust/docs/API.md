# MixPipeRust API 文档

> 本文档覆盖 MixPipeRust 全部可导出 Node、流水线与核心类型。
> MixPipeRust 是 Rust + ONNX Runtime 的推理框架，对标 MediaPipe 的视觉 / 文本任务。

## 目录

- [快速开始](#快速开始)
- [核心概念](#核心概念)
- [模型管理 (model_hub)](#模型管理-model_hub)
- [节点 (Node)](#节点-node)
- [检测模型 (RtmDet)](#检测模型-rtmdet)
- [人脸检测 / 人脸关键点 (MediaPipeFace)](#人脸检测--人脸关键点-mediapipeface)
- [姿态模型 (RtmPose)](#姿态模型-rtmpose)
- [MoveNet](#movenet)
- [分类器 (Classifier)](#分类器-classifier)
- [分割器 (Segmenter)](#分割器-segmenter)
- [嵌入器 (Embedder / ClipEmbedder)](#嵌入器-embedder--clipembedder)
- [手势识别 (GestureRecognizer)](#手势识别-gesturerecognizer)
- [风格化 (Stylizer)](#风格化-stylizer)
- [动物关键点 (AnimalLandmarker)](#动物关键点-animallandmarker)
- [文本模态 (TextEmbedder / TextClassifier / TextNer)](#文本模态-textembedder--textclassifier--textner)
- [文本检测 / 识别 (OcrDet / OcrRec)](#文本检测--识别-ocrdet--ocrrec)
- [头发分割 (HairSegmenter)](#头发分割-hairsegmenter)
- [深度估计 (DepthEstimator)](#深度估计-depthestimator)
- [语言识别 (LanguageIdentifier)](#语言识别-languageidentifier)
- [人脸 Blendshape (FaceBlendshapes)](#人脸-blendshape-faceblendshapes)
- [音频模态 (AudioClassifier / AudioEmbedder)](#音频模态-audioclassifier--audioembedder)
- [文本摘要 (TextSummarizer)](#文本摘要-textsummarizer)
- [流水线 (Pipeline / HandPipeline)](#流水线-pipeline--handpipeline)
- [数据类型](#数据类型)
- [图像处理 (Processors)](#图像处理-processors)
- [可视化 (Visualizer)](#可视化-visualizer)
- [Web / WASM](#web--wasm)
- [导入参考](#导入参考)

---

## 快速开始

### 方式一：使用预训练模型（推荐）

```rust
use mixpipe::{RtmDet, RtmPose, PretrainedModel, Frame};

let detector = RtmDet::from_pretrained(PretrainedModel::RtmDetTiny)?;
let pose = RtmPose::from_pretrained(PretrainedModel::RtmPoseWholeBody)?;

// 输入 RGB 图像
let frame = Frame::from_rgb(pixels, width, height);
let frame = detector.process(frame)?;
// frame.meta.custom["detections"] 包含检测结果
```

### 方式二：使用 Pipeline（检测+姿态一体化）

```rust
use mixpipe::{Pipeline, PretrainedModel};

let pipeline = Pipeline::builder()
    .detector_model(PretrainedModel::RtmDetTiny)
    .pose_model(PretrainedModel::RtmPoseWholeBody)
    .build()?;

let persons = pipeline.run(&pixels, width, height)?;
for person in persons {
    println!("bbox: {:?}", person.bbox);
    println!("keypoints: {:?}", person.keypoints);
}
```

---

## 核心概念

### Frame

`Frame` 是数据流的基本单位，包含图像 / 音频 / 文本数据和元数据。

```rust
pub struct Frame {
    pub data: FrameData,      // 实际数据
    pub meta: FrameMeta,       // 元数据
}
```

### Node

`Node` 是处理单元的抽象 trait，任何模型或处理器都实现它：

```rust
pub trait Node: Send + Sync {
    fn process(&self, frame: Frame) -> Result<Frame>;
    fn as_any(&self) -> &dyn Any;
}
```

### Pipeline

`Pipeline` 将多个 Node 串联起来，形成完整的推理流水线（如 检测→crop→姿态）。

---

## 模型管理 (model_hub)

### PretrainedModel 预训练模型枚举

```rust
pub enum PretrainedModel {
    // 检测 / 姿态
    RtmDetTiny,                 // RTMDet 多类目标检测（COCO 80 类）
    RtmPoseBody,                // 人体 17 关键点
    RtmPoseFace,                // 人脸 68 关键点
    RtmPoseHand,                // 手部 21 关键点
    RtmPoseWholeBody,           // 全身 133 关键点
    // MoveNet
    MoveNetSinglePoseLightning,
    MoveNetSinglePoseThunder,
    MoveNetMultiPoseLightning,
    // MediaPipe 人脸
    MediaPipeFaceDetectionFullRange,
    MediaPipeFaceDetectionShortRange,
    MediaPipeFaceLandmark,      // 468 关键点
    // 阶段二：分类 / 分割
    MobileNetV3Small,           // ImageNet 1000 图像分类
    U2Net,                      // 通用显著性分割
    // 阶段三：嵌入 / 风格化 / 动物
    MobileNetV3Embed,           // 576 维图像嵌入
    ClipViTB32Embed,            // 512 维 CLIP 图像嵌入
    FaceStylizer,               // AnimeGANv2 人脸风格化
    AnimalLandmarker,           // 动物 17 关键点
    // 阶段四：文本模态
    TextEmbedderModel,          // 384 维文本嵌入（all-MiniLM-L6-v2）
    TextClassifierModel,        // 文本分类
    TextNerModel,               // 命名实体识别（CONLL03 BIO）
    // 阶段五：全量对齐 MediaPipe
    OcrDet,                     // PP-OCRv5 mobile 文本检测
    OcrRec,                     // PP-OCRv5 mobile 文本识别
    HairSegmenter,              // SegFormer 人脸解析（含头发）
    DepthEstimator,             // MiDaS 小模型 深度估计
    LanguageIdentifier,         // XLM-RoBERTa 语言识别
    FaceBlendshapesModel,       // ARKit 人脸 blendshape（ResNet-18，51 表情系数）
    // 阶段六：音频模态
    AudioClassifierModel,       // YAMNet 音频分类（521 类）
    AudioEmbedderModel,         // YAMNet 音频嵌入（1024 维）
    TextSummarizerModel,        // T5-small 文本摘要（seq2seq 生成）
}
```

**模型类型分类**（`PretrainedModel::model_type() -> ModelType`）：
`RtmDet / RtmPose / MoveNet / MediaPipeFace / Classifier / Segmenter / Embedder / Stylizer / Animal / TextEmbedder / Ner / Ocr / Hair / Depth / Language / Blendshape / Audio / Summarizer`。

### 获取模型路径

```rust
// 获取缓存目录
pub fn get_cache_dir() -> Option<PathBuf>
// Windows: %LOCALAPPDATA%\mixpipe\models；Linux/macOS: ~/.cache/mixpipe/models

// 获取特定模型的缓存路径
pub fn get_model_path(model: PretrainedModel) -> Option<PathBuf>
```

### 下载模型

```rust
// 异步下载
pub async fn download_model(model: PretrainedModel) -> anyhow::Result<PathBuf>

// 同步下载（阻塞）
pub fn download_model_blocking(model: PretrainedModel) -> anyhow::Result<PathBuf>
```

模型默认从 ModelScope 下载；部分模型（CLIP / AnimeGAN / BERT）经 hf-mirror.com 获取后转换。

**示例：**

```rust
use mixpipe::{download_model_blocking, get_model_path, PretrainedModel};

if let Some(path) = get_model_path(PretrainedModel::RtmDetTiny) {
    if !path.exists() {
        let path = download_model_blocking(PretrainedModel::RtmDetTiny)?;
        println!("已下载: {:?}", path);
    }
}
```

---

## 节点 (Node)

### FrameData

```rust
pub enum FrameData {
    Image(ImageData),   // 图像数据
    Audio(AudioData),   // 音频数据
    Text(TextData),     // 文本数据
    Video(VideoData),   // 视频数据
    Unknown,
}

pub struct ImageData {
    pub width: u32,           // 宽度
    pub height: u32,          // 高度
    pub format: PixelFormat,  // 像素格式
    pub pixels: Vec<u8>,      // 像素数据（RGB）
}

pub struct FrameMeta {
    pub timestamp_ms: u64,     // 时间戳（毫秒）
    pub source: String,        // 数据来源标识
    pub media_type: MediaType, // 媒体类型
    pub custom: HashMap<String, serde_json::Value>, // 自定义数据
}

pub enum PixelFormat {
    Rgb, Rgba, Bgr, Bgra, Gray, Yuv420, Unknown,
}

pub enum MediaType {
    Image, Audio, Text, Video, Unknown,
}
```

### Frame 辅助方法

```rust
impl Frame {
    pub fn from_rgb(pixels: Vec<u8>, width: u32, height: u32) -> Self
    pub fn detections(&self) -> Option<Vec<Detection>>
    pub fn keypoints(&self) -> Option<Vec<Keypoint>>
    pub fn set_detections(&mut self, detections: Vec<Detection>)
    pub fn set_keypoints(&mut self, keypoints: Vec<Keypoint>)
}
```

### 数据类型

```rust
// 检测结果
pub struct Detection {
    pub bbox: [f32; 4],   // [x1, y1, x2, y2] 边界框
    pub score: f32,        // 置信度
    pub label: i32,        // 类别标签（RtmDet 为 COCO 类别索引）
}

// 关键点
pub struct Keypoint {
    pub x: f32,            // X 坐标
    pub y: f32,           // Y 坐标
    pub confidence: f32,  // 置信度
}

// 人物（检测 + 关键点）
pub struct Person {
    pub bbox: [f32; 4],           // 边界框
    pub keypoints: Vec<Keypoint>, // 关键点列表
}
```

### 错误类型

```rust
pub enum NodeError {
    Process(String),                  // 处理错误
    UnsupportedFormat(String),        // 不支持的格式
    UnsupportedMediaType(MediaType),  // 不支持的媒体类型
    Model(String),                    // 模型错误
    Source(String),                   // 源错误
}

pub type Result<T> = std::result::Result<T, NodeError>;
```

### crop_frame 裁剪函数

```rust
pub fn crop_frame(frame: &Frame, bbox: &[f32; 4]) -> Result<Frame>
```

按指定边界框裁剪图像帧。

---

## 检测模型 (RtmDet)

RTMDet 多类目标检测（COCO 80 类）。输出每张图的所有过阈值检测框，NMS 去重。

### 创建实例

```rust
impl RtmDet {
    pub const DEFAULT_SCORE_THRESH: f32 = 0.3;

    // 原生：从本地 ONNX 文件加载
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self>

    // 原生：从预训练模型加载（自动下载）
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>

    // 链式设置分数阈值
    pub fn with_score_threshold(mut self, thresh: f32) -> Self

    // 返回 label 对应的 COCO 类别名，越界返回 "unknown"
    pub fn class_name(label: i32) -> &'static str
}
```

### 推理

```rust
pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<Detection>>
```

- **输入**: RGB 像素数据
- **输出**: 全部过阈值检测框（多类，不再限定 person）
- **NMS**: IoU threshold = 0.65
- **类别名**: `COCO_CLASSES`（80 类）

### Node 实现

```rust
impl Node for RtmDet {
    fn process(&self, frame: Frame) -> Result<Frame>
}
```

将检测结果存入 `frame.meta.custom["detections"]`。

### 示例

```rust
use mixpipe::{RtmDet, PretrainedModel, Frame};

let detector = RtmDet::from_pretrained(PretrainedModel::RtmDetTiny)?
    .with_score_threshold(0.35);
let frame = Frame::from_rgb(pixels, width, height);
let frame = detector.process(frame)?;

if let Some(dets) = frame.detections() {
    for det in dets {
        println!("{}: bbox={:?}, score={}", RtmDet::class_name(det.label), det.bbox, det.score);
    }
}
```

---

## 人脸检测 / 人脸关键点 (MediaPipeFace)

### MediaPipeFaceDetection

轻量人脸检测器（全范围 / 短范围两个变体），输出人脸框。

```rust
impl MediaPipeFaceDetection {
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: MediaPipeFaceDetectionFullRange | MediaPipeFaceDetectionShortRange
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<Detection>>
}
```

Node 实现将结果存入 `frame.meta.custom["detections"]`。

### MediaPipeFaceLandmark

独立高精度人脸关键点（468 点），对标 MediaPipe Face Landmarker。

```rust
impl MediaPipeFaceLandmark {
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<Keypoint>>
    pub fn draw(&self, image: &mut RgbImage, keypoints: &[Keypoint])
}
```

Node 实现将关键点存入 `frame.meta.custom["keypoints"]`。

**适用边界**：`RtmPoseFace`(68 点) 是与检测串联的轻量人脸姿态；`MediaPipeFaceLandmark`(468 点) 是独立高精度人脸网格，按需选用。

---

## 姿态模型 (RtmPose)

### 创建实例

```rust
impl RtmPose {
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: RtmPoseBody | RtmPoseFace | RtmPoseHand | RtmPoseWholeBody
}
```

**输入尺寸**：
- Body / WholeBody: 256×192
- Face / Hand: 256×256

### 推理

```rust
pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<Keypoint>>
```

- **输入**: RGB 格式的裁剪区域图像（Face 紧贴人脸、Hand 紧贴手部、Body/WholeBody 紧贴人体）
- **输出**: 关键点列表

**关键点数量**：

| 模型 | 数量 |
|------|------|
| Body | 17 |
| Face | 68 |
| Hand | 21 |
| WholeBody | 133 |

### Node 实现

```rust
impl Node for RtmPose {
    fn process(&self, frame: Frame) -> Result<Frame>
}
```

将关键点存入 `frame.meta.custom["keypoints"]`。

---

## MoveNet

MoveNet 姿态估计（TensorFlow Hub 模型，ONNX 导出）。

```rust
pub enum MoveNetVariant {
    SinglePoseLightning,
    SinglePoseThunder,
    MultiPoseLightning,
}

impl MoveNet {
    pub fn from_file<P: AsRef<Path>>(path: P, variant: MoveNetVariant) -> Result<Self>
    pub fn from_onnx_path<P: AsRef<Path>>(path: P) -> Result<Self>
    // 多姿态时返回多人关键点列表
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<Vec<Keypoint>>>
    pub fn draw(&self, image: &mut RgbImage, keypoints: &[Vec<Keypoint>])
}
```

Node 实现将关键点存入 `frame.meta.custom["keypoints"]`。

---

## 分类器 (Classifier)

图像分类器（MobileNetV3Small, ImageNet 1000 类）。

```rust
pub struct Classification {
    pub index: usize,   // 类别索引
    pub label: String,  // 类别名
    pub score: f32,     // softmax 概率
}

impl Classifier {
    pub fn from_file<P: AsRef<Path>>(path: P, labels_path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: MobileNetV3Small

    // 返回 top-1
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Classification>
    // 返回 top-k（按置信度降序）
    pub fn infer_top_k(&self, pixels: &[u8], width: u32, height: u32, k: usize) -> Result<Vec<Classification>>
}
```

- **预处理**: 最近邻缩放到 224×224 → NCHW → ImageNet mean/std 归一化（RGB）
- **Node**: 结果存入 `frame.meta.custom["classifications"]`

---

## 分割器 (Segmenter)

通用显著性分割（U2Net）。

```rust
impl Segmenter {
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: U2Net

    // 返回逐像素前景概率（长度 width*height，0~1）
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>>
    // 返回前景像素占比（0~1）
    pub fn foreground_ratio(&self, pixels: &[u8], width: u32, height: u32) -> Result<f32>
}
```

Node 实现将分割图存入 `frame.meta.custom["segmentation"]`。

---

## 嵌入器 (Embedder / ClipEmbedder)

图像嵌入器，输出稠密向量，配合 `cosine_similarity` 做检索 / 匹配。

### Embedder（MobileNetV3Small，576 维，ImageNet 归一化）

```rust
impl Embedder {
    // 原生：从本地文件加载
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self>
    // 原生：从预训练模型加载
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: MobileNetV3Embed

    // 原生：同步推理
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>>
    // Web/WASM：异步推理
    pub async fn infer_async(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>>

    pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32
}
```

### ClipEmbedder（CLIP ViT-B/32，512 维，CLIP 归一化）

对标 MediaPipe Image Embedder（基于 CLIP）。接口与 `Embedder` 一致，但归一化参数为 CLIP 标准。

```rust
impl ClipEmbedder {
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: ClipViTB32Embed
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>>
    pub async fn infer_async(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>>
    pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32
}
```

### 余弦相似度

```rust
// 模块级自由函数（Embedder / ClipEmbedder / TextEmbedder 均可复用）
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32
// 长度不一致或为空返回 0.0
```

Node 实现将嵌入存入 `frame.meta.custom["embedding"]`。

---

## 手势识别 (GestureRecognizer)

基于 21 个手部关键点的几何规则分类器（无模型）。

```rust
pub enum Gesture {
    OpenPalm, Fist, ThumbsUp, Ok, Pointing, VSign, Unknown,
}

impl Gesture {
    pub fn name(&self) -> &'static str  // "open_palm" / "fist" / ...
}

pub struct GestureResult {
    pub gesture: Gesture,
    pub name: String,
    pub confidence: f32,
}

impl GestureRecognizer {
    pub fn new() -> Self                              // 默认阈值 ext=0.55, ok=0.30
    pub fn with_thresholds(mut self, ext: f32, ok: f32) -> Self
    pub fn classify(&self, keypoints: &[Keypoint]) -> GestureResult
}
```

- **输入**: 21 个手部关键点（mmpose 布局：0=手腕，指尖在 4/8/12/16/20）
- **逻辑**: 指尖到手腕距离归一化判定手指是否伸直；拇指-食指距离判定 OK；按规则分类
- **Node**: 结果存入 `frame.meta.custom["gesture"]`

---

## 风格化 (Stylizer)

人脸风格化（AnimeGANv2）。

```rust
impl Stylizer {
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: FaceStylizer

    // 返回风格化后的 RGB 像素与宽高
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<(Vec<u8>, u32, u32)>
}
```

- **预处理**: 输入 /255；**后处理**: 输出 (out+1)/2 映射回 0~255
- **Node**: 风格化图像存入 `frame.meta.custom["stylized"]`

---

## 动物关键点 (AnimalLandmarker)

动物 17 关键点姿态（复用 RtmPose 的预处理与 simcc 解码）。

```rust
impl AnimalLandmarker {
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: AnimalLandmarker

    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<Keypoint>>
}
```

Node 实现将关键点存入 `frame.meta.custom["keypoints"]`。

---

## 文本模态 (TextEmbedder / TextClassifier / TextNer)

> 文本模态依赖 `tokenizers` crate，**仅在原生目标（非 wasm32）可用**。

### TextEmbedder

文本嵌入器（all-MiniLM-L6-v2，384 维）。分词 → ONNX → attention mask 加权均值池化。

```rust
impl TextEmbedder {
    pub fn from_file<P: AsRef<Path>>(onnx_path: P, tokenizer_path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: TextEmbedderModel

    pub fn infer(&self, text: &str) -> Result<Vec<f32>>
    pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32
}
```

Node 实现：输入 `FrameData::Text`，嵌入存入 `frame.meta.custom["embedding"]`。

### TextClassifier

文本分类器（BERT）。`infer_num_labels` 用 1×1 输入探测类别数。

```rust
impl TextClassifier {
    pub fn from_file<P: AsRef<Path>>(onnx_path: P, tokenizer_path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: TextClassifierModel

    // 返回 top-k 分类结果（复用 Classification 结构）
    pub fn infer(&self, text: &str, k: usize) -> Result<Vec<Classification>>
}
```

Node 实现：结果存入 `frame.meta.custom["classifications"]`。

### TextNer

命名实体识别（BERT，CONLL03 BIO，9 类）。

```rust
pub struct Entity {
    pub text: String,   // 实体文本
    pub label: String,  // 实体类型（PER / ORG / LOC / MISC）
    pub start: usize,   // 起始字符偏移
    pub end: usize,     // 结束字符偏移
}

impl TextNer {
    pub fn from_file<P: AsRef<Path>>(onnx_path: P, tokenizer_path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: TextNerModel

    pub fn infer(&self, text: &str) -> Result<Vec<Entity>>
}
```

- **流程**: 分词 → Transformer ONNX → 逐 token argmax → BIO 解码 → 实体（含字符区间）
- **Node**: 结果存入 `frame.meta.custom["entities"]`

**示例：**

```rust
use mixpipe::{TextNer, PretrainedModel};

let ner = TextNer::from_pretrained(PretrainedModel::TextNerModel)?;
let entities = ner.infer("Barack Obama was born in Hawaii")?;
for e in entities {
    println!("{}: '{}' ({}..{})", e.label, e.text, e.start, e.end);
}
```

---

## 文本检测 / 识别 (OcrDet / OcrRec)

### OcrDet（文本检测，PP-OCRv5 mobile det）

```rust
impl OcrDet {
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: PretrainedModel::OcrDet
    pub fn with_thresholds(mut self, score: f32, nms: f32) -> Self
    // 默认 score=0.3, nms=0.6
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<Detection>>
}
```

- **预处理**：BGR + resize_long=960（长边缩放并填充为方图）+ ImageNet 归一化
- **输出**：概率图 → 阈值化 + 连通域 + NMS → 文本框（原图坐标）
- **Node**：结果存入 `frame.meta.custom["detections"]`

### OcrRec（文本识别，PP-OCRV5 mobile rec，CTC）

```rust
impl OcrRec {
    pub fn from_file<P: AsRef<Path>>(onnx_path: P, dict_path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: PretrainedModel::OcrRec；字典 ppocr_dict.txt 自动下载
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<String>
}
```

- **预处理**：BGR + resize 高 48（双线性）+ ImageNet 归一化
- **输出**：逐时间步字符 logits → CTC 解码（去 blank + 去连续重复）→ 文本
- **Node**：结果存入 `frame.meta.custom["text"]`

**组合**：`OcrDet` 检文本行 → 裁剪每行 → `OcrRec` 识别，形成完整 OCR 流水线。

---

## 头发分割 (HairSegmenter)

```rust
impl HairSegmenter {
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: PretrainedModel::HairSegmenter
    pub fn with_hair_class(mut self, class: usize, threshold: f32) -> Self
    // 默认头发类别索引 14、阈值 0.5（不同数据集类别顺序可能不同）
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>>
}
```

- **预处理**：ImageNet 归一化，输入 512×512
- **输出**：头发掩码（原图尺寸，`Vec<f32>`，值域 `[0,1]`）
- **Node**：结果存入 `frame.meta.custom["hair_mask"]`

---

## 深度估计 (DepthEstimator)

```rust
impl DepthEstimator {
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: PretrainedModel::DepthEstimator
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>>
}
```

- **预处理**：ImageNet 归一化，输入 256×256
- **输出**：深度图（原图尺寸，`Vec<f32>`；值越大越远）
- **Node**：结果存入 `frame.meta.custom["depth"]`

---

## 语言识别 (LanguageIdentifier)

```rust
pub struct LanguageResult {
    pub label: String,   // 语言代码（en / zh / fr ...）
    pub index: usize,
    pub score: f32,
}

impl LanguageIdentifier {
    pub fn from_file<P: AsRef<Path>>(onnx_path: P, tokenizer_path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: PretrainedModel::LanguageIdentifier
    pub fn infer(&self, text: &str) -> Result<LanguageResult>
}
```

- **流程**：分词 → ONNX（input_ids + attention_mask）→ softmax → top-1 语言（20 类）
- **Node**：结果存入 `frame.meta.custom["language"]`

---

## 人脸 Blendshape (FaceBlendshapes)

```rust
pub struct BlendshapeItem {
    pub name: String,   // ARKit blendshape 名称
    pub value: f32,     // 表情系数 0~1
}

pub struct FaceBlendshapesResult {
    pub blendshapes: Vec<BlendshapeItem>,  // 51 个 ARKit blendshape
    pub aus: Vec<f32>,                      // 27 个 Facial Action Unit
}

impl FaceBlendshapes {
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: PretrainedModel::FaceBlendshapesModel
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<FaceBlendshapesResult>
}
```

- **预处理**：resize 224×224 + ImageNet 归一化，输入人脸裁剪图
- **输出**：51 个 ARKit blendshape（表情系数）+ 27 个 Action Unit
- **Node**：结果存入 `frame.meta.custom["face_blendshapes"]`
- **补齐**：MediaPipe Holistic Landmarker 的 face blendshapes 部分

---

## 音频模态 (AudioClassifier / AudioEmbedder)

> 音频模态依赖 YAMNet ONNX，原生专用。输入 1D 音频波形（`Vec<f32>`，`[-1,1]`，16kHz 单声道）。

### AudioClassifier（YAMNet，521 类音频事件）

```rust
impl AudioClassifier {
    pub fn from_file<P: AsRef<Path>>(onnx_path: P, class_map_path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: PretrainedModel::AudioClassifierModel；类别映射 yamnet_class_map.csv 自动下载
    pub fn infer(&self, samples: &[f32]) -> Result<Vec<Classification>>
}
```

- **流程**：1D 波形 → ONNX → 逐帧 521 类概率 → 帧间平均 → top-5
- **Node**：输入 `FrameData::Audio`，结果存入 `frame.meta.custom["classifications"]`

### AudioEmbedder（YAMNet，1024 维嵌入）

```rust
impl AudioEmbedder {
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: PretrainedModel::AudioEmbedderModel
    pub fn infer(&self, samples: &[f32]) -> Result<Vec<f32>>
}
```

- **流程**：1D 波形 → ONNX → 逐帧 1024 维嵌入 → 帧间平均
- **Node**：输入 `FrameData::Audio`，结果存入 `frame.meta.custom["embedding"]`

**注**：分类器与嵌入器共用同一 YAMNet 模型（`yamnet.onnx`），分别取不同输出。

---

## 文本摘要 (TextSummarizer)

```rust
impl TextSummarizer {
    pub fn from_file<P: AsRef<Path>>(enc_path: P, dec_path: P, tokenizer_path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
    // model: PretrainedModel::TextSummarizerModel；编码器/解码器/分词器自动下载
    pub fn with_max_new_tokens(mut self, n: usize) -> Self
    pub fn infer(&self, text: &str) -> Result<String>
}
```

- **流程**：分词（`summarize:` 前缀）→ 编码器 ONNX → 解码器自回归生成（逐 token argmax，遇 EOS 终止）→ 解码为摘要
- **Node**：输入 `FrameData::Text`，结果存入 `frame.meta.custom["summary"]`
- **对标**：MediaPipe Text Summarizer

---

## 流水线 (Pipeline / HandPipeline)

### Detector 枚举

统一检测器抽象，`Pipeline` 按姿态变体自动选择。

```rust
pub enum Detector {
    RtmDet(RtmDet),
    Face(MediaPipeFaceDetection),
}

impl Detector {
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<Detection>>
    pub fn from_path<P: AsRef<Path>>(path: P) -> Result<Self>
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self>
}
```

### PoseModel 枚举

```rust
pub enum PoseModel {
    RtmPose(RtmPose),
    MoveNet(MoveNet),
}
```

### Pipeline

检测 → 裁剪 → 姿态 → 坐标回映。

```rust
pub struct Pipeline { /* 私有 */ }

impl Pipeline {
    pub fn builder() -> PipelineBuilder
    pub fn from_files(detector_path: &Path, pose_path: &Path) -> Result<Self>
    pub fn from_detector(detector: Detector, pose_path: &Path) -> Result<Self>
    pub fn run(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<Person>>
}
```

`PipelineBuilder` 按 pose 变体自动选检测器：`RtmPoseFace` → `MediaPipeFaceDetectionFullRange`；Body/WholeBody → `RtmDet`。

```rust
impl PipelineBuilder {
    pub fn new() -> Self
    // 设置检测器（本地路径或 PretrainedModel）
    pub fn detector<P: AsRef<Path>>(mut self, path: P) -> Self
    pub fn detector_model(mut self, model: PretrainedModel) -> Self
    // 设置姿态模型（本地路径或 PretrainedModel）
    pub fn pose<P: AsRef<Path>>(mut self, path: P) -> Self
    pub fn pose_model(mut self, model: PretrainedModel) -> Self
    // pose 路径别名
    pub fn body_pose<P: AsRef<Path>>(self, pose_path: P) -> Self
    pub fn wholebody_pose<P: AsRef<Path>>(self, pose_path: P) -> Self
    pub fn face_pose<P: AsRef<Path>>(self, pose_path: P) -> Self
    pub fn hand_pose<P: AsRef<Path>>(self, pose_path: P) -> Self
    pub fn build(self) -> Result<Pipeline>
}
```

### HandPipeline（两段式手部）

RtmDet 检人 → 裁剪人体 → WholeBody(133) 定位手部 → 按手部关键点算手的 bbox → 裁剪每只手 → RtmPose-Hand(21) 精修 → 两级坐标回映。

```rust
pub struct HandPipeline { /* 私有 */ }

impl HandPipeline {
    pub fn builder() -> HandPipelineBuilder
    pub fn from_files(
        detector_path: &Path,
        wholebody_path: &Path,
        hand_path: &Path,
    ) -> Result<Self>
    pub fn run(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<Person>>
    // 每项为一只手，bbox + 21 关键点（已回映到原图坐标）
}

impl HandPipelineBuilder {
    pub fn new() -> Self
    pub fn detector<P: AsRef<Path>>(mut self, path: P) -> Self
    pub fn detector_model(mut self, model: PretrainedModel) -> Self
    pub fn wholebody<P: AsRef<Path>>(mut self, path: P) -> Self
    pub fn wholebody_model(mut self, model: PretrainedModel) -> Self
    pub fn hand<P: AsRef<Path>>(mut self, path: P) -> Self
    pub fn hand_model(mut self, model: PretrainedModel) -> Self
    pub fn build(self) -> Result<HandPipeline>
}
```

**示例：**

```rust
use mixpipe::{HandPipeline, PretrainedModel};

let hand = HandPipeline::builder()
    .detector_model(PretrainedModel::RtmDetTiny)
    .wholebody_model(PretrainedModel::RtmPoseWholeBody)
    .hand_model(PretrainedModel::RtmPoseHand)
    .build()?;

let hands = hand.run(&pixels, width, height)?;
for h in hands {
    println!("hand bbox: {:?}, {} keypoints", h.bbox, h.keypoints.len());
}
```

---

## 图像处理 (Processors)

处理器模块 `mixpipe::processors` 包含图像预处理节点。

### Resize 调整尺寸

```rust
use mixpipe::processors::Resize;

let resize = Resize::new(640, 480);
let resized_frame = resize.process(frame)?;
```

### Normalize 归一化

```rust
use mixpipe::processors::Normalize;

let normalize = Normalize::new([123.675, 116.28, 103.53], [58.395, 57.12, 57.375]);
// 或使用 ImageNet 标准
let normalize = Normalize::imagenet();
```

### ColorConvert 颜色转换

```rust
use mixpipe::processors::ColorConvert;
use mixpipe::node::PixelFormat;

let converter = ColorConvert::new(PixelFormat::Rgba);
let rgba_frame = converter.process(rgb_frame)?;
```

### 图像增强（Blur / Sharpener / Vignetting / Bloom）

纯 CPU、无需模型的图像增强算子，对标 MediaPipe Image Processor。均处理 RGB 图像，输出同尺寸。

```rust
use mixpipe::processors::{Blur, Sharpener, Vignetting, Bloom};

// 高斯模糊（radius 为模糊半径）
let blur = Blur::new(2.0);
let blurred = blur.process(frame)?;

// 拉普拉斯锐化（amount 为锐化强度，1.0 为标准）
let sharp = Sharpener::new(1.0);
let sharpened = sharp.process(frame)?;

// 暗角（intensity 为暗角强度，0~1）
let vig = Vignetting::new(0.5);
let vig_frame = vig.process(frame)?;

// 泛光（threshold 亮度阈值, radius 模糊半径, intensity 叠加强度）
let bloom = Bloom::new(200.0, 3.0, 0.5);
let bloom_frame = bloom.process(frame)?;
```

---

## 可视化 (Visualizer)

`Visualizer` 提供绘制姿态估计结果的功能。

### 创建 Visualizer

```rust
use mixpipe::Visualizer;

let viz = Visualizer::coco17();       // COCO 17 点（人体）
let viz = Visualizer::wholebody133(); // 全身 133 点
let viz = Visualizer::face68();       // 人脸 68 点
let viz = Visualizer::hand21();       // 手部 21 点
```

### 绘制方法

```rust
pub fn draw_person(&self, image: &mut RgbImage, person: &Person)
pub fn draw_bbox(&self, image: &mut RgbImage, bbox: &[f32; 4])
pub fn draw_keypoints(&self, image: &mut RgbImage, keypoints: &[Keypoint], radius: u32)
pub fn draw_skeleton(&self, image: &mut RgbImage, keypoints: &[Keypoint])
```

### 骨架连接定义

| 模型 | 关键点数 | 骨架定义 |
|------|---------|---------|
| Body (COCO) | 17 | 鼻子、眼睛、耳朵、肩膀、手肘、手腕、髋关节、膝盖、脚踝 |
| WholeBody | 133 | 包含 Body + 面部 + 手部 + 脚部更多细节 |
| Face | 68 | 面部轮廓和特征点 |
| Hand | 21 | 手部手指关节点 |

---

## Web / WASM

框架支持 `wasm32-unknown-unknown` 目标，通过 `ort` 的异步 wasm API 在浏览器内推理。

- **嵌入器** 提供 `from_url` / `infer_async`（`Embedder`、`ClipEmbedder`）。
- **wasm 绑定**（`src/wasm.rs`）：`load_embedder`、`embed_rgba`、`cosine_similarity`。
- **文本模态**与依赖 `tokio`/`reqwest` 的原生下载在 wasm32 下不编译。

> **注意**：`ort` 在 wasm32 下使用 `alternative-backend`，运行时推理为异步，部分原生同步 API 在 wasm 下不可用。

---

## 导入参考

```rust
// 完整导入
use mixpipe::{
    // 核心类型
    Node, Frame, FrameMeta, FrameData, ImageData, AudioData, TextData, VideoData,
    MediaType, PixelFormat, NodeError, Result,
    // 数据结构
    Detection, Keypoint, Person, Classification, Gesture, GestureResult, Entity,
    // 检测 / 姿态
    RtmDet, RtmPose, Detector, PoseModel,
    // 人脸
    MediaPipeFaceDetection, MediaPipeFaceLandmark,
    // 姿态（其他）
    MoveNet, MoveNetVariant,
    // 分类 / 分割 / 嵌入 / 风格化 / 动物 / 手势
    Classifier, Segmenter, Embedder, ClipEmbedder, Stylizer, AnimalLandmarker,
    GestureRecognizer,
    // 文本检测 / 识别 / 头发 / 深度
    OcrDet, OcrRec, HairSegmenter, DepthEstimator,
    // 文本模态（原生）
    TextEmbedder, TextClassifier, TextNer, LanguageIdentifier,
    // 人脸 blendshape
    FaceBlendshapes, FaceBlendshapesResult, BlendshapeItem,
    // 音频模态
    AudioClassifier, AudioEmbedder,
    // 文本摘要
    TextSummarizer,
    // 流水线
    Pipeline, PipelineBuilder, HandPipeline, HandPipelineBuilder,
    // 模型管理
    PretrainedModel, download_model, download_model_blocking, get_model_path, get_cache_dir,
    // 可视化
    Visualizer,
    // 预处理器
    processors::{Resize, Normalize, ColorConvert, Blur, Sharpener, Vignetting, Bloom},
};

// prelude（常用导入）
use mixpipe::prelude::*;
```

### 节点覆盖一览

| Node | 模型 | 输出键 | 目标 |
|------|------|--------|------|
| `RtmDet` | RTMDet | `detections` | 原生 |
| `RtmPose` | RTMPose | `keypoints` | 原生 |
| `MediaPipeFaceDetection` | MediaPipe Face Detector | `detections` | 原生 |
| `MediaPipeFaceLandmark` | MediaPipe Face Landmark | `keypoints` | 原生 |
| `MoveNet` | MoveNet | `keypoints` | 原生 |
| `Classifier` | MobileNetV3Small | `classifications` | 原生 |
| `Segmenter` | U2Net | `segmentation` | 原生 |
| `Embedder` | MobileNetV3 | `embedding` | 原生 / 原生+wasm |
| `ClipEmbedder` | CLIP ViT-B/32 | `embedding` | 原生 + wasm |
| `GestureRecognizer` | 几何规则 | `gesture` | 全目标 |
| `Stylizer` | AnimeGANv2 | `stylized` | 原生 |
| `AnimalLandmarker` | RTMPose-Animal | `keypoints` | 原生 |
| `TextEmbedder` | all-MiniLM-L6-v2 | `embedding` | 原生 |
| `TextClassifier` | BERT | `classifications` | 原生 |
| `TextNer` | BERT NER | `entities` | 原生 |
| `OcrDet` | PP-OCRv5 mobile det | `detections` | 原生 |
| `OcrRec` | PP-OCRv5 mobile rec | `text` | 原生 |
| `HairSegmenter` | SegFormer 人脸解析 | `hair_mask` | 原生 |
| `DepthEstimator` | MiDaS small | `depth` | 原生 |
| `LanguageIdentifier` | XLM-RoBERTa | `language` | 原生 |
| `FaceBlendshapes` | ARKit blendshape（ResNet-18）| `face_blendshapes` | 原生 |
| `AudioClassifier` | YAMNet（521 类）| `classifications` | 原生 |
| `AudioEmbedder` | YAMNet（1024 维）| `embedding` | 原生 |
| `TextSummarizer` | T5-small（seq2seq 生成）| `summary` | 原生 |
| `Blur` | 高斯模糊（无模型） | 同帧 | 全目标 |
| `Sharpener` | 拉普拉斯锐化（无模型） | 同帧 | 全目标 |
| `Vignetting` | 暗角（无模型） | 同帧 | 全目标 |
| `Bloom` | 泛光（无模型） | 同帧 | 全目标 |
| `Pipeline` | 检测+姿态 | `Vec<Person>` | 原生 |
| `HandPipeline` | 两段式手部 | `Vec<Person>` | 原生 |
