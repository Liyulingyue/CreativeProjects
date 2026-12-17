#![allow(unused_imports, dead_code)]
use std::any::Any;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::node::{Frame, FrameData, FrameMeta, ImageData, Node, NodeError, PixelFormat, Result};

/// 人脸风格化器（AnimeGANv2 face_paint_512_v2，照片 → 动漫风格）。
///
/// 输入 NCHW `(1, 3, 512, 512)`，预处理 `x / 255`，输出 `(1, 3, 512, 512)`（值域 [-1,1]），
/// 经 `(out + 1) / 2` 映射到 `[0,1]` 后缩放回原图尺寸，得到风格化结果。
/// 对标 MediaPipe 的 Face Stylizer。
pub struct Stylizer {
    session: Arc<Mutex<ort::session::Session>>,
    input_size: u32,
}

impl Stylizer {
    /// 原生：从本地模型文件加载。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self> {
        let session = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?
            .commit_from_file(path.as_ref())
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;
        Ok(Self {
            session: Arc::new(Mutex::new(session)),
            input_size: 512,
        })
    }

    /// 原生：从预训练模型加载。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_pretrained(model: crate::model_hub::PretrainedModel) -> Result<Self> {
        let path = crate::model_hub::get_model_path(model)
            .ok_or_else(|| NodeError::Model("Cannot get model cache path".to_string()))?;
        crate::pipeline::download_if_missing(&path)?;
        Self::from_file(&path)
    }

    /// 原生：对输入图像做风格化，返回风格化后的 RGB 图像（原图尺寸）。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<(Vec<u8>, u32, u32)> {
        let sz = self.input_size;
        let blob = preprocess_stylizer(pixels, width, height, sz);

        let input_value = ort::value::Value::from_array(blob.into_dyn())
            .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;

        let mut session = self.session.lock().unwrap();
        let outputs = session
            .run(ort::inputs![input_value])
            .map_err(|e| NodeError::Model(format!("inference: {}", e)))?;

        let out = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| NodeError::Model(format!("extract output: {}", e)))?;

        // out 形状 (1, 3, sz, sz)，值域 [-1,1]，映射到 [0,1] 并转 RGB
        let out_flat = out.as_slice().unwrap();
        let mut rgb = vec![0u8; (sz * sz * 3) as usize];
        let plane = (sz * sz) as usize;
        for y in 0..sz {
            for x in 0..sz {
                let idx = (y * sz + x) as usize;
                for c in 0..3 {
                    let val = out_flat[c * plane + idx];
                    let v = (((val + 1.0) / 2.0) * 255.0).clamp(0.0, 255.0) as u8;
                    rgb[idx * 3 + c] = v;
                }
            }
        }

        // 缩放回原图尺寸
        let resized = resize_nearest(&rgb, sz, sz, width, height);
        Ok((resized, width, height))
    }
}

impl Clone for Stylizer {
    fn clone(&self) -> Self {
        Self {
            session: self.session.clone(),
            input_size: self.input_size,
        }
    }
}

/// 原生：Stylizer 作为 Node，将帧中的图像替换为风格化结果。
#[cfg(not(target_arch = "wasm32"))]
impl Node for Stylizer {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let img = match &frame.data {
            FrameData::Image(img) => img,
            _ => return Err(NodeError::UnsupportedMediaType(frame.meta.media_type.clone())),
        };

        let (pixels, w, h) = self.infer(&img.pixels, img.width, img.height)?;

        Ok(Frame {
            data: FrameData::Image(ImageData {
                width: w,
                height: h,
                format: PixelFormat::Rgb,
                pixels,
            }),
            meta: FrameMeta {
                timestamp_ms: frame.meta.timestamp_ms,
                source: frame.meta.source.clone(),
                media_type: frame.meta.media_type.clone(),
                custom: frame.meta.custom.clone(),
            },
        })
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// 预处理：缩放到 sz×sz（最近邻）→ NCHW → `x / 255`，RGB 序。
fn preprocess_stylizer(pixels: &[u8], width: u32, height: u32, sz: u32) -> ndarray::Array4<f32> {
    let mut blob = ndarray::Array4::<f32>::zeros((1, 3, sz as usize, sz as usize));
    for y in 0..sz {
        let src_y = (y as f32 / sz as f32 * height as f32).min(height as f32 - 1.0) as u32;
        for x in 0..sz {
            let src_x = (x as f32 / sz as f32 * width as f32).min(width as f32 - 1.0) as u32;
            let idx = ((src_y * width + src_x) * 3) as usize;
            blob[[0, 0, y as usize, x as usize]] = pixels[idx] as f32 / 255.0;
            blob[[0, 1, y as usize, x as usize]] = pixels[idx + 1] as f32 / 255.0;
            blob[[0, 2, y as usize, x as usize]] = pixels[idx + 2] as f32 / 255.0;
        }
    }
    blob
}

/// 最近邻缩放 RGB 图像。
fn resize_nearest(pixels: &[u8], src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> Vec<u8> {
    let mut out = vec![0u8; (dst_w * dst_h * 3) as usize];
    for y in 0..dst_h {
        let src_y = (y as f32 / dst_h as f32 * src_h as f32).min(src_h as f32 - 1.0) as u32;
        for x in 0..dst_w {
            let src_x = (x as f32 / dst_w as f32 * src_w as f32).min(src_w as f32 - 1.0) as u32;
            let src_idx = ((src_y * src_w + src_x) * 3) as usize;
            let dst_idx = ((y * dst_w + x) * 3) as usize;
            out[dst_idx] = pixels[src_idx];
            out[dst_idx + 1] = pixels[src_idx + 1];
            out[dst_idx + 2] = pixels[src_idx + 2];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{preprocess_stylizer, resize_nearest};

    #[test]
    fn resize_nearest_identity() {
        let px = vec![10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120];
        let out = resize_nearest(&px, 2, 2, 2, 2);
        assert_eq!(out, px);
    }

    #[test]
    fn resize_nearest_upscale() {
        // 1×1 → 2×2，全部映射到唯一源像素
        let px = vec![10, 20, 30];
        let out = resize_nearest(&px, 1, 1, 2, 2);
        assert_eq!(out.len(), 12);
        assert_eq!(&out[0..3], &[10, 20, 30]);
    }

    #[test]
    fn resize_nearest_downscale() {
        // 2×2 → 1×1，取左上角
        let px = vec![10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120];
        let out = resize_nearest(&px, 2, 2, 1, 1);
        assert_eq!(out, vec![10, 20, 30]);
    }

    #[test]
    fn preprocess_stylizer_shape_and_range() {
        let px = vec![0, 0, 0, 255, 255, 255, 128, 128, 128, 64, 64, 64];
        let blob = preprocess_stylizer(&px, 2, 2, 4);
        assert_eq!(blob.shape().to_vec(), vec![1usize, 3, 4, 4]);
        // 值域 x/255 → [0,1]
        for &v in blob.as_slice().unwrap() {
            assert!((0.0..=1.0).contains(&v));
        }
        // 左上 (0,0) → 源 (0,0) = [0,0,0]
        assert_eq!(blob[[0, 0, 0, 0]], 0.0);
        assert_eq!(blob[[0, 1, 0, 0]], 0.0);
        assert_eq!(blob[[0, 2, 0, 0]], 0.0);
        // 右下 (3,3) → 源 (1,1) = [64,64,64]
        let expected = 64.0 / 255.0;
        assert!((blob[[0, 0, 3, 3]] - expected).abs() < 1e-6);
    }
}
