#![allow(unused_imports, dead_code)]
use std::any::Any;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::node::{Frame, FrameData, FrameMeta, Node, NodeError, Result};

/// 头发分割器（SegFormer 人脸解析，19 类）。
///
/// 输入 NCHW `(1, 3, H, W)`，ImageNet 归一化，输出 `(1, 19, H, W)` 的 logits，
/// 取指定头发类别做 argmax/阈值得到头发掩码，缩放回原图。
///
/// 对标 MediaPipe 的 Hair Segmenter。
pub struct HairSegmenter {
    session: Arc<Mutex<ort::session::Session>>,
    input_size: u32,
    hair_class: usize,
    threshold: f32,
}

impl HairSegmenter {
    pub const DEFAULT_HAIR_CLASS: usize = 14;
    pub const DEFAULT_THRESHOLD: f32 = 0.5;

    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self> {
        let session = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?
            .commit_from_file(path.as_ref())
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;
        Ok(Self {
            session: Arc::new(Mutex::new(session)),
            input_size: 512,
            hair_class: Self::DEFAULT_HAIR_CLASS,
            threshold: Self::DEFAULT_THRESHOLD,
        })
    }

    /// 链式设置头发类别索引与阈值（不同数据集的类别顺序可能不同）。
    pub fn with_hair_class(mut self, class: usize, threshold: f32) -> Self {
        self.hair_class = class;
        self.threshold = threshold;
        self
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_pretrained(model: crate::model_hub::PretrainedModel) -> Result<Self> {
        let path = crate::model_hub::get_model_path(model)
            .ok_or_else(|| NodeError::Model("Cannot get model cache path".to_string()))?;
        crate::pipeline::download_if_missing(&path)?;
        Self::from_file(&path)
    }

    /// 运行头发分割，返回原图尺寸的头发掩码（`Vec<f32>`，长度 width*height，值域 `[0,1]`）。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>> {
        let sz = self.input_size;
        let blob = preprocess_hair(pixels, width, height, sz);

        let input_value = ort::value::Value::from_array(blob.into_dyn())
            .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;

        let mut session = self.session.lock().unwrap();
        let outputs = session
            .run(ort::inputs![input_value])
            .map_err(|e| NodeError::Model(format!("inference: {}", e)))?;

        let logits = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| NodeError::Model(format!("extract logits: {}", e)))?;

        // (1, 19, sz, sz) → 取头发类通道，sigmoid，缩放回原图
        let n_classes = logits.shape()[1] as usize;
        let sz_o = logits.shape()[2] as u32;
        let plane = (sz_o * sz_o) as usize;
        let hair_ch = if self.hair_class < n_classes { self.hair_class } else { 0 };

        let hair_probs: Vec<f32> = (0..plane)
            .map(|i| sigmoid(logits.as_slice().unwrap()[hair_ch * plane + i]))
            .collect();

        let mask = resize_mask_f32(&hair_probs, sz_o, sz_o, width, height);

        // 阈值化为 [0,1]（概率本身已在 [0,1]，阈值仅用于可选二值化，此处保留概率）
        let _ = self.threshold;
        Ok(mask)
    }
}

impl Clone for HairSegmenter {
    fn clone(&self) -> Self {
        Self {
            session: self.session.clone(),
            input_size: self.input_size,
            hair_class: self.hair_class,
            threshold: self.threshold,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Node for HairSegmenter {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let img = match &frame.data {
            FrameData::Image(img) => img,
            _ => return Err(NodeError::UnsupportedMediaType(frame.meta.media_type.clone())),
        };
        let mask = self.infer(&img.pixels, img.width, img.height)?;
        let mut out_frame = Frame {
            data: frame.data.clone(),
            meta: FrameMeta {
                timestamp_ms: frame.meta.timestamp_ms,
                source: frame.meta.source.clone(),
                media_type: frame.meta.media_type.clone(),
                custom: frame.meta.custom.clone(),
            },
        };
        out_frame.meta.custom.insert("hair_mask".to_string(), serde_json::to_value(mask).unwrap());
        Ok(out_frame)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// 预处理：拉伸到 sz×sz → NCHW → ImageNet mean/std 归一化，RGB 序。
fn preprocess_hair(pixels: &[u8], width: u32, height: u32, sz: u32) -> ndarray::Array4<f32> {
    let mean: [f32; 3] = [0.485, 0.456, 0.406];
    let std: [f32; 3] = [0.229, 0.224, 0.225];

    let mut blob = ndarray::Array4::<f32>::zeros((1, 3, sz as usize, sz as usize));
    for y in 0..sz {
        let src_y = (y as f32 / sz as f32 * height as f32).min(height as f32 - 1.0) as u32;
        for x in 0..sz {
            let src_x = (x as f32 / sz as f32 * width as f32).min(width as f32 - 1.0) as u32;
            let idx = ((src_y * width + src_x) * 3) as usize;
            let r = pixels[idx] as f32 / 255.0;
            let g = pixels[idx + 1] as f32 / 255.0;
            let b = pixels[idx + 2] as f32 / 255.0;
            blob[[0, 0, y as usize, x as usize]] = (r - mean[0]) / std[0];
            blob[[0, 1, y as usize, x as usize]] = (g - mean[1]) / std[1];
            blob[[0, 2, y as usize, x as usize]] = (b - mean[2]) / std[2];
        }
    }
    blob
}

/// 将 (sz, sz) 的 f32 图缩放回 (width, height)（最近邻）。
fn resize_mask_f32(mask: &[f32], sz: u32, _sz_o: u32, width: u32, height: u32) -> Vec<f32> {
    let mut out = vec![0.0f32; (width * height) as usize];
    for y in 0..height {
        let src_y = (y as f32 / height as f32 * sz as f32).min(sz as f32 - 1.0) as u32;
        for x in 0..width {
            let src_x = (x as f32 / width as f32 * sz as f32).min(sz as f32 - 1.0) as u32;
            out[(y * width + x) as usize] = mask[(src_y * sz + src_x) as usize];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{preprocess_hair, resize_mask_f32, sigmoid};

    #[test]
    fn sigmoid_known_values() {
        assert!((sigmoid(0.0) - 0.5).abs() < 1e-6);
        assert!(sigmoid(10.0) > 0.999);
        assert!(sigmoid(-10.0) < 0.001);
    }

    #[test]
    fn preprocess_hair_shape_and_range() {
        let px = vec![0, 0, 0, 255, 255, 255];
        let blob = preprocess_hair(&px, 1, 1, 2);
        assert_eq!(blob.shape().to_vec(), vec![1usize, 3, 2, 2]);
        for &v in blob.as_slice().unwrap() {
            assert!((-3.0..=4.0).contains(&v));
        }
    }

    #[test]
    fn resize_mask_f32_identity() {
        let m = vec![0.1, 0.2, 0.3, 0.4];
        let out = resize_mask_f32(&m, 2, 2, 2, 2);
        assert_eq!(out, m);
    }

    #[test]
    fn resize_mask_f32_upscale() {
        let m = vec![0.5f32];
        let out = resize_mask_f32(&m, 1, 1, 2, 2);
        assert_eq!(out.len(), 4);
        for &v in &out {
            assert!((v - 0.5).abs() < 1e-6);
        }
    }
}
