mod pipeline;
mod node;
mod sources;
mod processors;
pub mod models;
pub mod model_hub;
pub mod visualizer;

/// 执行提供者（EP）选择：按编译期 GPU feature 返回对应 EP，原生 + onnx 专用。
#[cfg(all(not(target_arch = "wasm32"), feature = "onnx"))]
pub mod ep_select;

/// Web/WASM 入口（仅 wasm32 目标编译），暴露 wasm-bindgen 绑定供浏览器调用。
#[cfg(target_arch = "wasm32")]
pub mod wasm;

pub use pipeline::{Pipeline, PipelineBuilder, HandPipeline, HandPipelineBuilder, Detector, PoseModel};
pub use processors::{Resize, Normalize, ColorConvert, Blur, Sharpener, Vignetting, Bloom};
pub use models::{AnimalLandmarker, AudioClassifier, AudioEmbedder, BlendshapeItem, Classifier, Classification, ClipEmbedder, DepthEstimator, Embedder, FaceBlendshapes, FaceBlendshapesResult, Gesture, GestureRecognizer, GestureResult, HairSegmenter, MediaPipeFaceDetection, MediaPipeFaceLandmark, MoveNet, MoveNetVariant, OcrDet, OcrRec, RtmDet, RtmPose, Segmenter, Stylizer, Detection, Keypoint};

/// 文本嵌入器/分类器/NER/语言识别依赖 tokenizers（原生专用），Web/WASM 不提供。
#[cfg(not(target_arch = "wasm32"))]
pub use models::{Entity, LanguageIdentifier, LanguageResult, TextEmbedder, TextClassifier, TextNer, TextSummarizer};
pub use node::{Node, Frame, FrameMeta, FrameData, ImageData, AudioData, TextData, VideoData, MediaType, PixelFormat, NodeError, Result, Person};
pub use model_hub::{PretrainedModel, download_model, download_model_blocking, get_model_path, get_cache_dir};
pub use visualizer::Visualizer;

/// EP 选择（原生 + onnx 专用）。
#[cfg(all(not(target_arch = "wasm32"), feature = "onnx"))]
pub use ep_select::resolve_ep;

pub mod prelude {
    pub use crate::node::{Node, Frame, FrameMeta, FrameData, MediaType};
    pub use crate::processors::*;
    pub use crate::models::*;
    pub use crate::model_hub::PretrainedModel;
    #[cfg(all(not(target_arch = "wasm32"), feature = "onnx"))]
    pub use crate::ep_select::resolve_ep;
    pub use crate::Person;
}
