#![allow(unused_imports, dead_code)]
use std::any::Any;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::node::{Frame, FrameData, FrameMeta, Node, NodeError, Result};

/// 图像嵌入器（MobileNetV3Small 倒数第二层特征，576 维）。
///
/// 输入 NCHW `(1, 3, 224, 224)`，预处理同分类器（resize 224 → ImageNet mean/std），
/// 输出 576 维特征向量，可用于相似度比较等下游任务。
///
/// 原生目标用同步 API（`from_file` / `infer`）；Web/WASM 用异步 API
/// （`from_url` / `infer_async`，因 `ort` 在 wasm32 下为异步后端）。
pub struct Embedder {
    session: Arc<Mutex<ort::session::Session>>,
    input_h: usize,
    input_w: usize,
}

impl Embedder {
    /// 原生：从本地模型文件加载。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self> {
        let session = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?
            .commit_from_file(path.as_ref())
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;
        Ok(Self {
            session: Arc::new(Mutex::new(session)),
            input_h: 224,
            input_w: 224,
        })
    }

    /// Web/WASM：从模型 URL 加载（由 onnxruntime-web 通过 fetch 拉取）。
    #[cfg(target_arch = "wasm32")]
    pub async fn from_url(url: &str) -> Result<Self> {
        let mut builder = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?;
        let session = builder
            .commit_from_url(url)
            .await
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;
        Ok(Self {
            session: Arc::new(Mutex::new(session)),
            input_h: 224,
            input_w: 224,
        })
    }

    /// 原生：从预训练模型加载（按需下载到本地缓存）。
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
        let blob = preprocess_embedder(pixels, width, height, self.input_h, self.input_w);
        let input_value = ort::value::Value::from_array(blob.into_dyn())
            .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;
        let mut session = self.session.lock().unwrap();
        let outputs = session
            .run(ort::inputs![input_value])
            .map_err(|e| NodeError::Model(format!("inference: {}", e)))?;
        let emb = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| NodeError::Model(format!("extract embedding: {}", e)))?;
        Ok(emb.as_slice().unwrap().to_vec())
    }

    /// Web/WASM：异步运行嵌入。
    #[cfg(target_arch = "wasm32")]
    pub async fn infer_async(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>> {
        let blob = preprocess_embedder(pixels, width, height, self.input_h, self.input_w);
        let input_value = ort::value::Value::from_array(blob.into_dyn())
            .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;
        let mut session = self.session.lock().unwrap();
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
}

impl Clone for Embedder {
    fn clone(&self) -> Self {
        Self {
            session: self.session.clone(),
            input_h: self.input_h,
            input_w: self.input_w,
        }
    }
}

/// 原生：Embedder 作为 Node。Web/WASM 下推理为异步，不实现同步 Node。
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

/// 预处理：缩放到 input_h×input_w（最近邻）→ NCHW → ImageNet mean/std 归一化，RGB 序。
const EMBED_MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const EMBED_STD: [f32; 3] = [0.229, 0.224, 0.225];

fn preprocess_embedder(
    pixels: &[u8],
    width: u32,
    height: u32,
    input_h: usize,
    input_w: usize,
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
            blob[[0, 0, y, x]] = (r - EMBED_MEAN[0]) / EMBED_STD[0];
            blob[[0, 1, y, x]] = (g - EMBED_MEAN[1]) / EMBED_STD[1];
            blob[[0, 2, y, x]] = (b - EMBED_MEAN[2]) / EMBED_STD[2];
        }
    }
    blob
}
