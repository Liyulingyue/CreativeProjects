#![allow(unused_imports, dead_code)]
use std::any::Any;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::node::{Frame, FrameData, FrameMeta, Node, NodeError, Result};

/// 单条分类结果。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Classification {
    pub index: usize,
    pub label: String,
    pub score: f32,
}

/// 图像分类器（MobileNetV3Small, ImageNet 1000 类）。
///
/// 输入 NHWC `(1, 224, 224, 3)`，预处理为 `x / 127.5 - 1`，输出 1000 维 logits，
/// 经 softmax 得到各类别概率，取 top-k。
pub struct Classifier {
    session: Arc<Mutex<ort::session::Session>>,
    labels: Vec<String>,
    input_h: usize,
    input_w: usize,
}

impl Classifier {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_file<P: AsRef<Path>>(path: P, labels_path: P) -> Result<Self> {
        let session = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?
            .commit_from_file(path.as_ref())
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;

        let labels = std::fs::read_to_string(labels_path.as_ref())
            .map_err(|e| NodeError::Model(format!("load labels: {}", e)))?
            .lines()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        Ok(Self {
            session: Arc::new(Mutex::new(session)),
            labels,
            input_h: 224,
            input_w: 224,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_pretrained(model: crate::model_hub::PretrainedModel) -> Result<Self> {
        let path = crate::model_hub::get_model_path(model)
            .ok_or_else(|| NodeError::Model("Cannot get model cache path".to_string()))?;
        crate::pipeline::download_if_missing(&path)?;

        let labels_path = model
            .labels_filename()
            .ok_or_else(|| NodeError::Model("model has no labels file".to_string()))?;
        let labels_full = crate::model_hub::get_cache_dir()
            .ok_or_else(|| NodeError::Model("Cannot get cache dir".to_string()))?
            .join(labels_path);
        crate::pipeline::download_if_missing(&labels_full)?;

        Self::from_file(&path, &labels_full)
    }

    /// 运行分类，返回 top-1 结果。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Classification> {
        self.infer_top_k(pixels, width, height, 1)
            .map(|v| v.into_iter().next().unwrap())
    }

    /// 运行分类，返回 top-k 结果（按置信度降序）。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn infer_top_k(
        &self,
        pixels: &[u8],
        width: u32,
        height: u32,
        k: usize,
    ) -> Result<Vec<Classification>> {
        let blob = preprocess_classifier(pixels, width, height, self.input_h, self.input_w);

        let input_value = ort::value::Value::from_array(blob.into_dyn())
            .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;

        let mut session = self.session.lock().unwrap();
        let outputs = session
            .run(ort::inputs![input_value])
            .map_err(|e| NodeError::Model(format!("inference: {}", e)))?;

        let logits = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| NodeError::Model(format!("extract logits: {}", e)))?;

        let probs = softmax(logits.as_slice().unwrap());

        let mut idx_score: Vec<(usize, f32)> =
            probs.iter().enumerate().map(|(i, &s)| (i, s)).collect();
        idx_score.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());

        let k = k.min(idx_score.len());
        let result = idx_score
            .into_iter()
            .take(k)
            .map(|(i, s)| Classification {
                index: i,
                label: self.labels.get(i).cloned().unwrap_or_else(|| "unknown".into()),
                score: s,
            })
            .collect();

        Ok(result)
    }
}

impl Clone for Classifier {
    fn clone(&self) -> Self {
        Self {
            session: self.session.clone(),
            labels: self.labels.clone(),
            input_h: self.input_h,
            input_w: self.input_w,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Node for Classifier {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let img = match &frame.data {
            FrameData::Image(img) => img,
            _ => return Err(NodeError::UnsupportedMediaType(frame.meta.media_type.clone())),
        };

        let classifications = self.infer_top_k(&img.pixels, img.width, img.height, 1)?;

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
            "classifications".to_string(),
            serde_json::to_value(classifications).unwrap(),
        );
        Ok(out_frame)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// 预处理：缩放到 input_h×input_w（最近邻）→ NCHW → ImageNet mean/std 归一化，RGB 序。
const CLASSIFIER_MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const CLASSIFIER_STD: [f32; 3] = [0.229, 0.224, 0.225];

fn preprocess_classifier(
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
            blob[[0, 0, y, x]] = (r - CLASSIFIER_MEAN[0]) / CLASSIFIER_STD[0];
            blob[[0, 1, y, x]] = (g - CLASSIFIER_MEAN[1]) / CLASSIFIER_STD[1];
            blob[[0, 2, y, x]] = (b - CLASSIFIER_MEAN[2]) / CLASSIFIER_STD[2];
        }
    }
    blob
}

/// 数值稳定的 softmax。
fn softmax(logits: &[f32]) -> Vec<f32> {
    let max = logits.iter().cloned().fold(f32::MIN, f32::max);
    let exps: Vec<f32> = logits.iter().map(|&v| (v - max).exp()).collect();
    let sum: f32 = exps.iter().sum();
    exps.iter().map(|&e| e / sum).collect()
}

#[cfg(test)]
mod tests {
    use super::softmax;

    #[test]
    fn softmax_sums_to_one() {
        let p = softmax(&[1.0, 2.0, 3.0]);
        assert!((p.iter().sum::<f32>() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn softmax_monotonic() {
        // 较大 logit 对应较大概率
        let p = softmax(&[0.0, 10.0]);
        assert!(p[1] > p[0]);
    }

    #[test]
    fn softmax_uniform() {
        let p = softmax(&[1.0, 1.0, 1.0]);
        assert!((p[0] - 1.0 / 3.0).abs() < 1e-5);
    }
}
