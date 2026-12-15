#![allow(unused_imports, dead_code)]
use std::any::Any;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::node::{Frame, FrameData, FrameMeta, Node, NodeError, Result};

// 两种嵌入模型的预处理归一化参数
const IMAGENET_MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const IMAGENET_STD: [f32; 3] = [0.229, 0.224, 0.225];
const CLIP_MEAN: [f32; 3] = [0.48145466, 0.4578275, 0.40821073];
const CLIP_STD: [f32; 3] = [0.26862954, 0.26130258, 0.27577711];

/// 余弦相似度，用于比较两个嵌入。
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na * nb)
    }
}

/// 预处理：缩放到 input_h×input_w（最近邻）→ NCHW → mean/std 归一化，RGB 序。
fn preprocess(
    pixels: &[u8],
    width: u32,
    height: u32,
    input_h: usize,
    input_w: usize,
    mean: &[f32; 3],
    std: &[f32; 3],
) -> ndarray::Array4<f32> {
    let mut blob = ndarray::Array4::<f32>::zeros((1, 3, input_h, input_w));
    for y in 0..input_h {
        let src_y = (y as f32 / input_h as f32 * height as f32).min(height as f32 - 1.0) as u32;
        for x in 0..input_w {
            let src_x = (x as f32 / input_w as f32 * width as f32).min(width as f32 - 1.0) as u32;
            let idx = ((src_y * width + src_x) * 3) as usize;
            let r = pixels[idx] as f32 / 255.0;
            let g = pixels[idx + 1] as f32 / 255.0;
            let b = pixels[idx + 2] as f32 / 255.0;
            blob[[0, 0, y, x]] = (r - mean[0]) / std[0];
            blob[[0, 1, y, x]] = (g - mean[1]) / std[1];
            blob[[0, 2, y, x]] = (b - mean[2]) / std[2];
        }
    }
    blob
}

#[cfg(not(target_arch = "wasm32"))]
fn run_embedding(session: &mut ort::session::Session, blob: ndarray::Array4<f32>) -> Result<Vec<f32>> {
    let input_value = ort::value::Value::from_array(blob.into_dyn())
        .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;
    let outputs = session
        .run(ort::inputs![input_value])
        .map_err(|e| NodeError::Model(format!("inference: {}", e)))?;
    let emb = outputs[0]
        .try_extract_array::<f32>()
        .map_err(|e| NodeError::Model(format!("extract embedding: {}", e)))?;
    Ok(emb.as_slice().unwrap().to_vec())
}

#[cfg(target_arch = "wasm32")]
async fn run_embedding(session: &mut ort::session::Session, blob: ndarray::Array4<f32>) -> Result<Vec<f32>> {
    let input_value = ort::value::Value::from_array(blob.into_dyn())
        .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;
    let options = ort::session::RunOptions::new()
        .map_err(|e| NodeError::Model(format!("run options: {}", e)))?;
    let outputs = session
        .run_async(ort::inputs![input_value], &options)
        .await
        .map_err(|e| NodeError::Model(format!("inference: {}", e)))?;
    let emb = outputs[0]
        .try_extract_array::<f32>()
        .map_err(|e| NodeError::Model(format!("extract embedding: {}", e)))?;
    Ok(emb.as_slice().unwrap().to_vec())
}

/// 嵌入器基类：持有 session，按给定归一化参数预处理并推理。
#[derive(Clone)]
struct BaseEmbedder {
    session: Arc<Mutex<ort::session::Session>>,
    input_h: usize,
    input_w: usize,
    mean: [f32; 3],
    std: [f32; 3],
}

impl BaseEmbedder {
    /// 原生：同步推理。
    #[cfg(not(target_arch = "wasm32"))]
    fn infer_impl(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>> {
        let blob = preprocess(pixels, width, height, self.input_h, self.input_w, &self.mean, &self.std);
        let mut session = self.session.lock().unwrap();
        run_embedding(&mut session, blob)
    }

    /// Web/WASM：异步推理。
    #[cfg(target_arch = "wasm32")]
    async fn infer_impl_async(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>> {
        let blob = preprocess(pixels, width, height, self.input_h, self.input_w, &self.mean, &self.std);
        let mut session = self.session.lock().unwrap();
        run_embedding(&mut session, blob).await
    }

    fn from_session(session: ort::session::Session, mean: [f32; 3], std: [f32; 3]) -> Self {
        Self {
            session: Arc::new(Mutex::new(session)),
            input_h: 224,
            input_w: 224,
            mean,
            std,
        }
    }
}

/// 图像嵌入器（MobileNetV3Small 倒数第二层特征，576 维，ImageNet 归一化）。
pub struct Embedder {
    base: BaseEmbedder,
}

impl Embedder {
    /// 原生：从本地模型文件加载。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self> {
        let session = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?
            .commit_from_file(path.as_ref())
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;
        Ok(Self { base: BaseEmbedder::from_session(session, IMAGENET_MEAN, IMAGENET_STD) })
    }

    /// Web/WASM：从模型 URL 加载。
    #[cfg(target_arch = "wasm32")]
    pub async fn from_url(url: &str) -> Result<Self> {
        let mut builder = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?;
        let session = builder
            .commit_from_url(url)
            .await
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;
        Ok(Self { base: BaseEmbedder::from_session(session, IMAGENET_MEAN, IMAGENET_STD) })
    }

    /// 原生：从预训练模型加载。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_pretrained(model: crate::model_hub::PretrainedModel) -> Result<Self> {
        let path = crate::model_hub::get_model_path(model)
            .ok_or_else(|| NodeError::Model("Cannot get model cache path".to_string()))?;
        crate::pipeline::download_if_missing(&path)?;
        Self::from_file(&path)
    }

    /// 原生：同步运行嵌入。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>> {
        self.base.infer_impl(pixels, width, height)
    }

    /// Web/WASM：异步运行嵌入。
    #[cfg(target_arch = "wasm32")]
    pub async fn infer_async(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>> {
        self.base.infer_impl_async(pixels, width, height).await
    }

    /// 余弦相似度。
    pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
        cosine_similarity(a, b)
    }
}

impl Clone for Embedder {
    fn clone(&self) -> Self {
        Self { base: self.base.clone() }
    }
}

/// Web/WASM 下推理为异步，不实现同步 Node。
#[cfg(not(target_arch = "wasm32"))]
impl Node for Embedder {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let img = match &frame.data {
            FrameData::Image(img) => img,
            _ => return Err(NodeError::UnsupportedMediaType(frame.meta.media_type.clone())),
        };
        let embedding = self.infer(&img.pixels, img.width, img.height)?;
        let mut out_frame = Frame {
            data: frame.data.clone(),
            meta: FrameMeta {
                timestamp_ms: frame.meta.timestamp_ms,
                source: frame.meta.source.clone(),
                media_type: frame.meta.media_type.clone(),
                custom: frame.meta.custom.clone(),
            },
        };
        out_frame.meta.custom.insert(
            "embedding".to_string(),
            serde_json::to_value(embedding).unwrap(),
        );
        Ok(out_frame)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// CLIP 图像嵌入器（CLIP ViT-B/32 视觉编码器 + 投影，512 维，CLIP 归一化）。
/// 对标 MediaPipe 的 Image Embedder（基于 CLIP）。
pub struct ClipEmbedder {
    base: BaseEmbedder,
}

impl ClipEmbedder {
    /// 原生：从本地模型文件加载。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self> {
        let session = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?
            .commit_from_file(path.as_ref())
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;
        Ok(Self { base: BaseEmbedder::from_session(session, CLIP_MEAN, CLIP_STD) })
    }

    /// Web/WASM：从模型 URL 加载。
    #[cfg(target_arch = "wasm32")]
    pub async fn from_url(url: &str) -> Result<Self> {
        let mut builder = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?;
        let session = builder
            .commit_from_url(url)
            .await
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;
        Ok(Self { base: BaseEmbedder::from_session(session, CLIP_MEAN, CLIP_STD) })
    }

    /// 原生：从预训练模型加载。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_pretrained(model: crate::model_hub::PretrainedModel) -> Result<Self> {
        let path = crate::model_hub::get_model_path(model)
            .ok_or_else(|| NodeError::Model("Cannot get model cache path".to_string()))?;
        crate::pipeline::download_if_missing(&path)?;
        Self::from_file(&path)
    }

    /// 原生：同步运行嵌入。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>> {
        self.base.infer_impl(pixels, width, height)
    }

    /// Web/WASM：异步运行嵌入。
    #[cfg(target_arch = "wasm32")]
    pub async fn infer_async(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>> {
        self.base.infer_impl_async(pixels, width, height).await
    }

    /// 余弦相似度。
    pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
        cosine_similarity(a, b)
    }
}

impl Clone for ClipEmbedder {
    fn clone(&self) -> Self {
        Self { base: self.base.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::cosine_similarity;

    #[test]
    fn cosine_similarity_identical_is_one() {
        let v = vec![1.0f32, 2.0, 3.0];
        assert!((cosine_similarity(&v, &v) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn cosine_similarity_orthogonal_is_zero() {
        let a = vec![1.0f32, 0.0];
        let b = vec![0.0f32, 1.0];
        assert!(cosine_similarity(&a, &b).abs() < 1e-5);
    }

    #[test]
    fn cosine_similarity_opposite_is_minus_one() {
        let a = vec![1.0f32, 2.0];
        let b = vec![-1.0f32, -2.0];
        assert!((cosine_similarity(&a, &b) + 1.0).abs() < 1e-5);
    }

    #[test]
    fn cosine_similarity_mismatched_len_is_zero() {
        assert_eq!(cosine_similarity(&[1.0], &[1.0, 2.0]), 0.0);
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Node for ClipEmbedder {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let img = match &frame.data {
            FrameData::Image(img) => img,
            _ => return Err(NodeError::UnsupportedMediaType(frame.meta.media_type.clone())),
        };
        let embedding = self.infer(&img.pixels, img.width, img.height)?;
        let mut out_frame = Frame {
            data: frame.data.clone(),
            meta: FrameMeta {
                timestamp_ms: frame.meta.timestamp_ms,
                source: frame.meta.source.clone(),
                media_type: frame.meta.media_type.clone(),
                custom: frame.meta.custom.clone(),
            },
        };
        out_frame.meta.custom.insert(
            "embedding".to_string(),
            serde_json::to_value(embedding).unwrap(),
        );
        Ok(out_frame)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
