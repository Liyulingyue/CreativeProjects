#![allow(unused_imports, dead_code)]
use std::any::Any;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::node::{Frame, FrameData, FrameMeta, Node, NodeError, Result};

/// 文本识别器（PP-OCRv5 mobile rec，CTC 解码）。
///
/// 输入 NCHW `(1, 3, 48, 320)`，BGR + resize 高 48 + ImageNet 归一化，
/// 输出 `(1, T, vocab)` 的逐时间步字符 logits，CTC 解码为文本。
///
/// 对标 MediaPipe 的 Text Recognizer。
pub struct OcrRec {
    session: Arc<Mutex<ort::session::Session>>,
    dict: Vec<String>,
    input_h: u32,
    input_w: u32,
    max_len: usize,
}

impl OcrRec {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_file<P: AsRef<Path>>(onnx_path: P, dict_path: P) -> Result<Self> {
        let session = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?
            .commit_from_file(onnx_path.as_ref())
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;
        let dict = load_dict(dict_path.as_ref())
            .map_err(|e| NodeError::Model(format!("load dict: {}", e)))?;
        Ok(Self {
            session: Arc::new(Mutex::new(session)),
            dict,
            input_h: 48,
            input_w: 320,
            max_len: 256,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_pretrained(model: crate::model_hub::PretrainedModel) -> Result<Self> {
        let onnx_path = crate::model_hub::get_model_path(model)
            .ok_or_else(|| NodeError::Model("Cannot get model cache path".to_string()))?;
        crate::pipeline::download_if_missing(&onnx_path)?;

        // 字典作为辅助文件，按固定名从 hub 下载
        let dict_path = crate::model_hub::get_cache_dir()
            .ok_or_else(|| NodeError::Model("Cannot get cache dir".to_string()))?
            .join("ppocr_dict.txt");
        crate::pipeline::download_if_missing(&dict_path)?;

        Self::from_file(&onnx_path, &dict_path)
    }

    /// 识别裁剪文本行图像，返回文本。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<String> {
        let blob = preprocess_ocr_rec(pixels, width, height, self.input_h, self.input_w);

        let input_value = ort::value::Value::from_array(blob.into_dyn())
            .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;

        let mut session = self.session.lock().unwrap();
        let outputs = session
            .run(ort::inputs![input_value])
            .map_err(|e| NodeError::Model(format!("inference: {}", e)))?;

        let logits = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| NodeError::Model(format!("extract logits: {}", e)))?;

        let text = ctc_decode(
            logits.as_slice().unwrap(),
            logits.shape()[1] as usize,
            logits.shape()[2] as usize,
            &self.dict,
        );
        Ok(text)
    }
}

impl Clone for OcrRec {
    fn clone(&self) -> Self {
        Self {
            session: self.session.clone(),
            dict: self.dict.clone(),
            input_h: self.input_h,
            input_w: self.input_w,
            max_len: self.max_len,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Node for OcrRec {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let img = match &frame.data {
            FrameData::Image(img) => img,
            _ => return Err(NodeError::UnsupportedMediaType(frame.meta.media_type.clone())),
        };
        let text = self.infer(&img.pixels, img.width, img.height)?;
        let mut out_frame = Frame {
            data: frame.data.clone(),
            meta: FrameMeta {
                timestamp_ms: frame.meta.timestamp_ms,
                source: frame.meta.source.clone(),
                media_type: frame.meta.media_type.clone(),
                custom: frame.meta.custom.clone(),
            },
        };
        out_frame.meta.custom.insert("text".to_string(), serde_json::Value::String(text));
        Ok(out_frame)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// 加载字符字典：每行一个字符。首行索引 0 视为 CTC blank。
fn load_dict<P: AsRef<Path>>(path: P) -> std::io::Result<Vec<String>> {
    let content = std::fs::read_to_string(path.as_ref())?;
    Ok(content.lines().map(|s| s.to_string()).collect())
}

/// 预处理：resize 高到 input_h（宽按比例，双线性）→ 宽度填充到 input_w → BGR + ImageNet 归一化。
fn preprocess_ocr_rec(
    pixels: &[u8],
    width: u32,
    height: u32,
    input_h: u32,
    input_w: u32,
) -> ndarray::Array4<f32> {
    let scale = input_h as f32 / height as f32;
    let new_w = ((width as f32 * scale) as u32).min(input_w);
    let new_h = input_h;

    // 双线性缩放到 (new_h, new_w)
    let mut resized = vec![0u8; (new_w * new_h * 3) as usize];
    for y in 0..new_h {
        let src_y_f = (y as f32 + 0.5) / new_h as f32 * height as f32 - 0.5;
        let src_y = src_y_f.clamp(0.0, height as f32 - 1.0);
        let y0 = src_y.floor() as u32;
        let y1 = (y0 + 1).min(height - 1);
        let wy = src_y - y0 as f32;
        for x in 0..new_w {
            let src_x_f = (x as f32 + 0.5) / new_w as f32 * width as f32 - 0.5;
            let src_x = src_x_f.clamp(0.0, width as f32 - 1.0);
            let x0 = src_x.floor() as u32;
            let x1 = (x0 + 1).min(width - 1);
            let wx = src_x - x0 as f32;

            let idx00 = ((y0 * width + x0) * 3) as usize;
            let idx01 = ((y0 * width + x1) * 3) as usize;
            let idx10 = ((y1 * width + x0) * 3) as usize;
            let idx11 = ((y1 * width + x1) * 3) as usize;
            let dst = ((y * new_w + x) * 3) as usize;
            for c in 0..3 {
                let top = pixels[idx00 + c] as f32 * (1.0 - wx) + pixels[idx01 + c] as f32 * wx;
                let bot = pixels[idx10 + c] as f32 * (1.0 - wx) + pixels[idx11 + c] as f32 * wx;
                resized[dst + c] = (top * (1.0 - wy) + bot * wy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    let left = (input_w - new_w) / 2;
    let mut padded = vec![114u8; (input_w * new_h * 3) as usize];
    for y in 0..new_h {
        for x in 0..new_w {
            let dst_idx = ((y * input_w + left + x) * 3) as usize;
            let src_idx = ((y * new_w + x) * 3) as usize;
            padded[dst_idx] = resized[src_idx];
            padded[dst_idx + 1] = resized[src_idx + 1];
            padded[dst_idx + 2] = resized[src_idx + 2];
        }
    }

    let mean: [f32; 3] = [0.485, 0.456, 0.406];
    let std: [f32; 3] = [0.229, 0.224, 0.225];

    let mut blob = ndarray::Array4::<f32>::zeros((1, 3, new_h as usize, input_w as usize));
    for y in 0..new_h {
        for x in 0..input_w {
            let idx = ((y * input_w + x) as usize) * 3;
            // 输入为 RGB，模型需 BGR：channel0=B(来自 R+2), channel1=G, channel2=R(来自 R)
            blob[[0, 0, y as usize, x as usize]] =
                (padded[idx + 2] as f32 / 255.0 - mean[2]) / std[2];
            blob[[0, 1, y as usize, x as usize]] =
                (padded[idx + 1] as f32 / 255.0 - mean[1]) / std[1];
            blob[[0, 2, y as usize, x as usize]] =
                (padded[idx] as f32 / 255.0 - mean[0]) / std[0];
        }
    }
    blob
}

/// CTC 解码：逐时间步 argmax → 去 blank(0) → 去连续重复 → 映射字典 → 拼接。
/// `vocab` 为模型输出的词表大小（可能与 `dict` 长度不同，多出的特殊位映射为 blank）。
pub fn ctc_decode(logits: &[f32], seq: usize, vocab: usize, dict: &[String]) -> String {
    let mut raw: Vec<usize> = Vec::with_capacity(seq);
    for t in 0..seq {
        let row = &logits[t * vocab.max(1)..(t + 1) * vocab.max(1)];
        let mut best = 0usize;
        let mut best_v = f32::MIN;
        for (i, &v) in row.iter().enumerate() {
            if v > best_v {
                best_v = v;
                best = i;
            }
        }
        raw.push(best);
    }

    // 去 blank(0) 与连续重复
    let mut result = String::new();
    let mut prev = None;
    for &idx in &raw {
        if idx == 0 {
            prev = None;
            continue;
        }
        if prev == Some(idx) {
            continue;
        }
        // 字典索引：0 为 blank，字符从 1 开始
        if idx >= 1 && idx - 1 < dict.len() {
            result.push_str(&dict[idx - 1]);
        }
        prev = Some(idx);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{ctc_decode, preprocess_ocr_rec};

    #[test]
    fn ctc_decode_basic() {
        // dict = ["A","B","C"]，blank 在 0
        // 时间步: 0→blank, 1→A, 2→A(重复去), 3→B, 4→blank, 5→C
        // CTC 解码: A, B, C（blank 分隔后 C 仍保留）
        let dict = vec!["A".to_string(), "B".to_string(), "C".to_string()];
        let vocab = 4; // 0=blank, 1=A, 2=B, 3=C
        let mut logits = vec![0.0f32; 6 * vocab];
        let seq = [0, 1, 1, 2, 0, 3];
        for (t, &idx) in seq.iter().enumerate() {
            logits[t * vocab + idx] = 10.0;
        }
        let out = ctc_decode(&logits, 6, 4, &dict);
        assert_eq!(out, "ABC");
    }

    #[test]
    fn ctc_decode_all_blank() {
        let dict = vec!["A".to_string()];
        let mut logits = vec![0.0f32; 3 * 2];
        // 全 blank
        for t in 0..3 {
            logits[t * 2 + 0] = 10.0;
        }
        assert_eq!(ctc_decode(&logits, 3, 2, &dict), "");
    }

    #[test]
    fn preprocess_ocr_rec_shape() {
        let px = vec![0, 0, 0, 255, 255, 255];
        let blob = preprocess_ocr_rec(&px, 1, 1, 48, 320);
        assert_eq!(blob.shape().to_vec(), vec![1usize, 3, 48, 320]);
    }
}
