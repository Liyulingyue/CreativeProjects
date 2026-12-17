#![allow(unused_imports, dead_code)]
use std::any::Any;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::node::{Frame, FrameData, FrameMeta, Node, NodeError, Result};

/// 人像/显著目标分割器（U2Net）。
///
/// 输入 NCHW `(1, 3, 320, 320)`，预处理 `x / 255`，输出 `(1, 1, 320, 320)` 的
/// sigmoid 显著性图（`[0,1]`，前景越亮），再缩放回原图尺寸，得到前景掩码。
pub struct Segmenter {
    session: Arc<Mutex<ort::session::Session>>,
    input_size: u32,
}

impl Segmenter {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self> {
        let session = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?
            .commit_from_file(path.as_ref())
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;
        Ok(Self {
            session: Arc::new(Mutex::new(session)),
            input_size: 320,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_pretrained(model: crate::model_hub::PretrainedModel) -> Result<Self> {
        let path = crate::model_hub::get_model_path(model)
            .ok_or_else(|| NodeError::Model("Cannot get model cache path".to_string()))?;
        crate::pipeline::download_if_missing(&path)?;
        Self::from_file(&path)
    }

    /// 运行分割，返回原图尺寸的前景掩码（`Vec<f32>`，长度 width*height，值域 `[0,1]`）。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>> {
        let sz = self.input_size;
        let blob = preprocess_segmenter(pixels, width, height, sz);

        let input_value = ort::value::Value::from_array(blob.into_dyn())
            .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;

        let mut session = self.session.lock().unwrap();
        let outputs = session
            .run(ort::inputs![input_value])
            .map_err(|e| NodeError::Model(format!("inference: {}", e)))?;

        let mask = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| NodeError::Model(format!("extract mask: {}", e)))?;

        // mask 形状 (1, 1, sz, sz)，缩放回原图 (width, height)
        let mask_2d = resize_mask(mask.as_slice().unwrap(), sz, sz, width, height);
        Ok(mask_2d)
    }

    /// 前景占比（掩码均值），便于在流水线中做条件判断。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn foreground_ratio(&self, pixels: &[u8], width: u32, height: u32) -> Result<f32> {
        let mask = self.infer(pixels, width, height)?;
        let sum: f32 = mask.iter().sum();
        Ok(sum / mask.len() as f32)
    }
}

impl Clone for Segmenter {
    fn clone(&self) -> Self {
        Self {
            session: self.session.clone(),
            input_size: self.input_size,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Node for Segmenter {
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
        out_frame.meta.custom.insert(
            "mask".to_string(),
            serde_json::to_value(mask).unwrap(),
        );
        Ok(out_frame)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// 预处理：拉伸到 input_size×input_size（最近邻）→ NCHW → `x / 255`，RGB 序。
fn preprocess_segmenter(
    pixels: &[u8],
    width: u32,
    height: u32,
    input_size: u32,
) -> ndarray::Array4<f32> {
    let mut blob = ndarray::Array4::<f32>::zeros((1, 3, input_size as usize, input_size as usize));
    for y in 0..input_size {
        let src_y = (y as f32 / input_size as f32 * height as f32).min(height as f32 - 1.0) as u32;
        for x in 0..input_size {
            let src_x = (x as f32 / input_size as f32 * width as f32).min(width as f32 - 1.0) as u32;
            let idx = ((src_y * width + src_x) * 3) as usize;
            blob[[0, 0, y as usize, x as usize]] = pixels[idx] as f32 / 255.0;
            blob[[0, 1, y as usize, x as usize]] = pixels[idx + 1] as f32 / 255.0;
            blob[[0, 2, y as usize, x as usize]] = pixels[idx + 2] as f32 / 255.0;
        }
    }
    blob
}

/// 将 (sz, sz) 的掩码缩放回 (width, height)（最近邻）。
fn resize_mask(mask: &[f32], sz: u32, _sz_o: u32, width: u32, height: u32) -> Vec<f32> {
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
    use super::{preprocess_segmenter, resize_mask};

    #[test]
    fn resize_mask_identity() {
        let m = vec![0.1, 0.2, 0.3, 0.4];
        let out = resize_mask(&m, 2, 2, 2, 2);
        assert_eq!(out, m);
    }

    #[test]
    fn resize_mask_upscale() {
        // 1×1 → 2×2，全部映射到唯一掩码值
        let m = vec![0.5f32];
        let out = resize_mask(&m, 1, 1, 2, 2);
        assert_eq!(out.len(), 4);
        for &v in &out {
            assert!((v - 0.5).abs() < 1e-6);
        }
    }

    #[test]
    fn preprocess_segmenter_shape_and_range() {
        let px = vec![0, 0, 0, 255, 255, 255];
        let blob = preprocess_segmenter(&px, 1, 1, 2);
        assert_eq!(blob.shape().to_vec(), vec![1usize, 3, 2, 2]);
        for &v in blob.as_slice().unwrap() {
            assert!((0.0..=1.0).contains(&v));
        }
    }
}
