/// 统一 Session 工厂（含 EP 挂载），原生专用；wasm 用 alternative-backend 无 EP 概念。
#[cfg(not(target_arch = "wasm32"))]
pub mod onnx_model;
pub mod animal_landmark;
pub mod audio;
pub mod classifier;
pub mod depth;
pub mod embedder;
pub mod face_detection;
pub mod face_landmark;
pub mod face_blendshapes;
pub mod gesture;
pub mod hair_segmenter;
pub mod movenet;
pub mod ocr_det;
pub mod ocr_rec;
pub mod rtmdet;
pub mod rtmpose;
pub mod segmenter;
pub mod stylizer;
#[cfg(not(target_arch = "wasm32"))]
pub mod text_embedder;
#[cfg(not(target_arch = "wasm32"))]
pub mod text_classifier;
#[cfg(not(target_arch = "wasm32"))]
pub mod text_ner;
#[cfg(not(target_arch = "wasm32"))]
pub mod text_summarizer;
#[cfg(not(target_arch = "wasm32"))]
pub mod language;

pub use animal_landmark::AnimalLandmarker;
pub use audio::{AudioClassifier, AudioEmbedder};
pub use classifier::{Classifier, Classification};
pub use depth::DepthEstimator;
pub use embedder::{ClipEmbedder, Embedder};
pub use face_detection::MediaPipeFaceDetection;
pub use face_landmark::MediaPipeFaceLandmark;
pub use face_blendshapes::{BlendshapeItem, FaceBlendshapes, FaceBlendshapesResult};
pub use gesture::{Gesture, GestureRecognizer, GestureResult};
pub use hair_segmenter::HairSegmenter;
pub use movenet::{MoveNet, MoveNetVariant};
pub use ocr_det::OcrDet;
pub use ocr_rec::OcrRec;
pub use rtmdet::RtmDet;
pub use rtmpose::RtmPose;
pub use segmenter::Segmenter;
pub use stylizer::Stylizer;
#[cfg(not(target_arch = "wasm32"))]
pub use text_embedder::TextEmbedder;
#[cfg(not(target_arch = "wasm32"))]
pub use text_classifier::TextClassifier;
#[cfg(not(target_arch = "wasm32"))]
pub use text_ner::{Entity, TextNer};
#[cfg(not(target_arch = "wasm32"))]
pub use text_summarizer::TextSummarizer;
#[cfg(not(target_arch = "wasm32"))]
pub use language::{LanguageIdentifier, LanguageResult};
pub use crate::node::{Detection, Keypoint, Node};
