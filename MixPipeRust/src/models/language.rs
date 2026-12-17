#![allow(unused_imports, dead_code)]
use std::any::Any;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::node::{Frame, FrameData, FrameMeta, Node, NodeError, Result};

/// XLM-RoBERTa 语言识别模型的 20 类标签（与 protectai/xlm-roberta-base-language-detection 一致）。
const LANGUAGE_LABELS: [&str; 20] = [
    "ja", "nl", "ar", "pl", "de", "it", "pt", "tr", "es", "hi",
    "el", "ur", "bg", "en", "fr", "zh", "ru", "th", "sw", "vi",
];

/// 单条语言识别结果。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LanguageResult {
    pub label: String,
    pub index: usize,
    pub score: f32,
}

/// 语言识别器（XLM-RoBERTa，20 类）。
///
/// 流程：分词 → ONNX（input_ids + attention_mask）→ logits → softmax → 取 top-1 语言。
/// 对标 MediaPipe 的 Language Identifier。
pub struct LanguageIdentifier {
    session: Arc<Mutex<ort::session::Session>>,
    tokenizer: tokenizers::Tokenizer,
    max_len: usize,
}

impl LanguageIdentifier {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_file<P: AsRef<Path>>(onnx_path: P, tokenizer_path: P) -> Result<Self> {
        let session = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?
            .commit_from_file(onnx_path.as_ref())
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;
        let tokenizer = tokenizers::Tokenizer::from_file(tokenizer_path.as_ref())
            .map_err(|e| NodeError::Model(format!("load tokenizer: {}", e)))?;
        Ok(Self {
            session: Arc::new(Mutex::new(session)),
            tokenizer,
            max_len: 128,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_pretrained(model: crate::model_hub::PretrainedModel) -> Result<Self> {
        let onnx_path = crate::model_hub::get_model_path(model)
            .ok_or_else(|| NodeError::Model("Cannot get model cache path".to_string()))?;
        crate::pipeline::download_if_missing(&onnx_path)?;

        let tok_name = model
            .tokenizer_filename()
            .ok_or_else(|| NodeError::Model("model has no tokenizer file".to_string()))?;
        let tok_path = crate::model_hub::get_cache_dir()
            .ok_or_else(|| NodeError::Model("Cannot get cache dir".to_string()))?
            .join(tok_name);
        crate::pipeline::download_if_missing(&tok_path)?;

        Self::from_file(&onnx_path, &tok_path)
    }

    /// 识别文本语言，返回 top-1 结果。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn infer(&self, text: &str) -> Result<LanguageResult> {
        let encoding = self
            .tokenizer
            .encode(text, true)
            .map_err(|e| NodeError::Model(format!("tokenize: {}", e)))?;
        let input_ids = encoding.get_ids();
        let attention_mask = encoding.get_attention_mask();
        let seq = input_ids.len();
        if seq == 0 || seq > self.max_len {
            return Err(NodeError::Model("empty or over-length text".to_string()));
        }

        let ids_vec: Vec<i64> = input_ids.iter().map(|&v| v as i64).collect();
        let mask_vec: Vec<i64> = attention_mask.iter().map(|&v| v as i64).collect();

        let ids_arr = ndarray::Array2::<i64>::from_shape_vec((1, seq), ids_vec)
            .map_err(|e| NodeError::Model(format!("build input: {}", e)))?;
        let mask_arr = ndarray::Array2::<i64>::from_shape_vec((1, seq), mask_vec)
            .map_err(|e| NodeError::Model(format!("build input: {}", e)))?;

        let ids_val = ort::value::Value::from_array(ids_arr.into_dyn())
            .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;
        let mask_val = ort::value::Value::from_array(mask_arr.into_dyn())
            .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;

        let mut session = self.session.lock().unwrap();
        let outputs = session
            .run(ort::inputs![ids_val, mask_val])
            .map_err(|e| NodeError::Model(format!("inference: {}", e)))?;

        let logits = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| NodeError::Model(format!("extract logits: {}", e)))?;
        let probs = softmax(logits.as_slice().unwrap());

        let mut best = 0usize;
        let mut best_v = f32::MIN;
        for (i, &p) in probs.iter().enumerate() {
            if p > best_v {
                best_v = p;
                best = i;
            }
        }

        Ok(LanguageResult {
            label: LANGUAGE_LABELS.get(best).copied().unwrap_or("unknown").to_string(),
            index: best,
            score: best_v,
        })
    }
}

impl Clone for LanguageIdentifier {
    fn clone(&self) -> Self {
        Self {
            session: self.session.clone(),
            tokenizer: self.tokenizer.clone(),
            max_len: self.max_len,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Node for LanguageIdentifier {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let text = match &frame.data {
            FrameData::Text(t) => t.content.clone(),
            _ => return Err(NodeError::UnsupportedMediaType(frame.meta.media_type.clone())),
        };
        let result = self.infer(&text)?;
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
            "language".to_string(),
            serde_json::to_value(result).unwrap(),
        );
        Ok(out_frame)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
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
    use super::{softmax, LANGUAGE_LABELS};

    #[test]
    fn labels_count_is_20() {
        assert_eq!(LANGUAGE_LABELS.len(), 20);
    }

    #[test]
    fn softmax_sums_to_one() {
        let p = softmax(&[1.0, 2.0, 3.0]);
        assert!((p.iter().sum::<f32>() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn softmax_monotonic() {
        let p = softmax(&[0.0, 10.0]);
        assert!(p[1] > p[0]);
    }
}
