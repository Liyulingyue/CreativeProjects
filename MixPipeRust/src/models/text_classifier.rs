#![allow(unused_imports, dead_code)]
use std::any::Any;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::node::{Frame, FrameData, FrameMeta, Node, NodeError, Result};
use crate::models::classifier::Classification;

/// 文本分类器（印尼 BERT 情感分类，3 类）。
///
/// 流程：分词 → Transformer ONNX → logits → softmax → 类别与置信度。
/// 复用 TextEmbedder 的分词与 Transformer 加载思路。
pub struct TextClassifier {
    session: Arc<Mutex<ort::session::Session>>,
    tokenizer: tokenizers::Tokenizer,
    max_len: usize,
    num_labels: usize,
}

impl TextClassifier {
    /// 原生：从本地 ONNX 模型与分词器文件加载。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_file<P: AsRef<Path>>(onnx_path: P, tokenizer_path: P) -> Result<Self> {
        let session = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?
            .commit_from_file(onnx_path.as_ref())
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;

        let tokenizer = tokenizers::Tokenizer::from_file(tokenizer_path.as_ref())
            .map_err(|e| NodeError::Model(format!("load tokenizer: {}", e)))?;

        // 类别数从模型输出推断
        let mut session = session;
        let num_labels = Self::infer_num_labels(&mut session)?;

        Ok(Self {
            session: Arc::new(Mutex::new(session)),
            tokenizer,
            max_len: 64,
            num_labels,
        })
    }

    fn infer_num_labels(session: &mut ort::session::Session) -> Result<usize> {
        // 用 1x1 输入探测输出第二维（类别数）
        let ids = ndarray::Array2::<i64>::zeros((1, 1));
        let mask = ndarray::Array2::<i64>::ones((1, 1));
        let type_ids = ndarray::Array2::<i64>::zeros((1, 1));
        let ids_val = ort::value::Value::from_array(ids.into_dyn())
            .map_err(|e| NodeError::Model(format!("{}", e)))?;
        let mask_val = ort::value::Value::from_array(mask.into_dyn())
            .map_err(|e| NodeError::Model(format!("{}", e)))?;
        let type_val = ort::value::Value::from_array(type_ids.into_dyn())
            .map_err(|e| NodeError::Model(format!("{}", e)))?;
        let out = session
            .run(ort::inputs![ids_val, mask_val, type_val])
            .map_err(|e| NodeError::Model(format!("probe: {}", e)))?;
        let arr = out[0].try_extract_array::<f32>()
            .map_err(|e| NodeError::Model(format!("probe: {}", e)))?;
        Ok(arr.shape()[1] as usize)
    }

    /// 原生：从预训练模型加载。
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
        if !tok_path.exists() {
            return Err(NodeError::Model(format!(
                "tokenizer not found: {}",
                tok_path.display()
            )));
        }

        Self::from_file(&onnx_path, &tok_path)
    }

    /// 原生：对文本分类，返回 top-k 结果（按置信度降序）。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn infer(&self, text: &str, k: usize) -> Result<Vec<Classification>> {
        let encoding = self
            .tokenizer
            .encode(text, true)
            .map_err(|e| NodeError::Model(format!("tokenize: {}", e)))?;
        let input_ids = encoding.get_ids();
        let attention_mask = encoding.get_attention_mask();
        let token_type_ids = encoding.get_type_ids();
        let seq = input_ids.len();
        if seq == 0 || seq > self.max_len {
            return Err(NodeError::Model("empty or over-length text".to_string()));
        }

        let ids_vec: Vec<i64> = input_ids.iter().map(|&v| v as i64).collect();
        let mask_vec: Vec<i64> = attention_mask.iter().map(|&v| v as i64).collect();
        let type_vec: Vec<i64> = token_type_ids.iter().map(|&v| v as i64).collect();

        let ids_arr = ndarray::Array2::<i64>::from_shape_vec((1, seq), ids_vec)
            .map_err(|e| NodeError::Model(format!("build input: {}", e)))?;
        let mask_arr = ndarray::Array2::<i64>::from_shape_vec((1, seq), mask_vec)
            .map_err(|e| NodeError::Model(format!("build input: {}", e)))?;
        let type_arr = ndarray::Array2::<i64>::from_shape_vec((1, seq), type_vec)
            .map_err(|e| NodeError::Model(format!("build input: {}", e)))?;

        let ids_val = ort::value::Value::from_array(ids_arr.into_dyn())
            .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;
        let mask_val = ort::value::Value::from_array(mask_arr.into_dyn())
            .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;
        let type_val = ort::value::Value::from_array(type_arr.into_dyn())
            .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;

        let mut session = self.session.lock().unwrap();
        let outputs = session
            .run(ort::inputs![ids_val, mask_val, type_val])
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
                label: format!("class_{}", i),
                score: s,
            })
            .collect();
        Ok(result)
    }
}

impl Clone for TextClassifier {
    fn clone(&self) -> Self {
        Self {
            session: self.session.clone(),
            tokenizer: self.tokenizer.clone(),
            max_len: self.max_len,
            num_labels: self.num_labels,
        }
    }
}

/// 原生：TextClassifier 作为 Node。
#[cfg(not(target_arch = "wasm32"))]
impl Node for TextClassifier {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let text = match &frame.data {
            FrameData::Text(t) => t.content.clone(),
            _ => return Err(NodeError::UnsupportedMediaType(frame.meta.media_type.clone())),
        };

        let classifications = self.infer(&text, 1)?;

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
        let p = softmax(&[0.0, 10.0]);
        assert!(p[1] > p[0]);
    }

    #[test]
    fn softmax_uniform() {
        let p = softmax(&[1.0, 1.0, 1.0]);
        assert!((p[0] - 1.0 / 3.0).abs() < 1e-5);
    }
}
