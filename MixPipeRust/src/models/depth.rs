#![allow(unused_imports, dead_code)]
use std::any::Any;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::node::{Frame, FrameData, FrameMeta, Node, NodeError, Result};

/// 图像深度估计器（MiDaS v2.1 small）。
///
/// 输入 NCHW `(1, 3, 256, 256)`，ImageNet 归一化，输出 `(1, 256, 256)` 深度图，
/// 缩放回原图尺寸。值越大表示越远（MiDaS 约定）。
///
/// 对标 MediaPipe 的 Image Depth Estimator。
pub struct DepthEstimator {
    session: Arc<Mutex<ort::session::Session>>,
    input_size: u32,
}

impl DepthEstimator {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self> {
        let session = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?
            .commit_from_file(path.as_ref())
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;
        Ok(Self {
            session: Arc::new(Mutex::new(session)),
            input_size: 256,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_pretrained(model: crate::model_hub::PretrainedModel) -> Result<Self> {
        let path = crate::model_hub::get_model_path(model)
            .ok_or_else(|| NodeError::Model("Cannot get model cache path".to_string()))?;
        crate::pipeline::download_if_missing(&path)?;
        Self::from_file(&path)
    }

    /// 运行深度估计，返回原图尺寸的深度图（`Vec<f32>`，长度 width*height）。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>> {
        let sz = self.input_size;
        let blob = preprocess_depth(pixels, width, height, sz);

        let input_value = ort::value::Value::from_array(blob.into_dyn())
            .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;

        let mut session = self.session.lock().unwrap();
        let outputs = session
            .run(ort::inputs![input_value])
            .map_err(|e| NodeError::Model(format!("inference: {}", e)))?;

        let depth = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| NodeError::Model(format!("extract depth: {}", e)))?;

        // (1, sz, sz) → 缩放回 (width, height)
        let mask = resize_mask_f32(depth.as_slice().unwrap(), sz, sz, width, height);
        Ok(mask)
    }
}

impl Clone for DepthEstimator {
    fn clone(&self) -> Self {
        Self {
            session: self.session.clone(),
            input_size: self.input_size,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Node for DepthEstimator {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let img = match &frame.data {
            FrameData::Image(img) => img,
            _ => return Err(NodeError::UnsupportedMediaType(frame.meta.media_type.clone())),
        };
        let depth = self.infer(&img.pixels, img.width, img.height)?;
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
            "depth".to_string(),
            serde_json::to_value(depth).unwrap(),
        );
        Ok(out_frame)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// 预处理：拉伸到 sz×sz → NCHW → ImageNet mean/std 归一化，RGB 序。
fn preprocess_depth(pixels: &[u8], width: u32, height: u32, sz: u32) -> ndarray::Array4<f32> {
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
    use super::{preprocess_depth, resize_mask_f32};

    #[test]
    fn preprocess_depth_shape_and_range() {
        let px = vec![0, 0, 0, 255, 255, 255];
        let blob = preprocess_depth(&px, 1, 1, 2);
        assert_eq!(blob.shape().to_vec(), vec![1usize, 3, 2, 2]);
        // ImageNet 归一化，值域约 [-2, 3]
        let flat = blob.as_slice().unwrap();
        for &v in flat {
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
