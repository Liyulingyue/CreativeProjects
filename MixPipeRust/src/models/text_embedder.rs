#![allow(unused_imports, dead_code)]
use std::any::Any;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::node::{Frame, FrameData, FrameMeta, Node, NodeError, Result};

/// 文本嵌入器（sentence-transformers all-MiniLM-L6-v2，384 维）。
///
/// 对标 MediaPipe / USE 的文本嵌入。流程：分词 → Transformer ONNX → 均值池化
/// （按 attention_mask 加权）→ 384 维向量，支持相似度比较。
pub struct TextEmbedder {
    session: Arc<Mutex<ort::session::Session>>,
    tokenizer: tokenizers::Tokenizer,
    max_len: usize,
}

impl TextEmbedder {
    /// 原生：从本地 ONNX 模型与分词器文件加载。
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
            max_len: 64,
        })
    }

    /// 原生：从预训练模型加载（按需下载 ONNX；分词器需已就位）。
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
                "tokenizer not found: {}（请用 tools 生成或放置）",
                tok_path.display()
            )));
        }

        Self::from_file(&onnx_path, &tok_path)
    }

    /// 原生：对文本做嵌入，返回 384 维向量。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn infer(&self, text: &str) -> Result<Vec<f32>> {
        // 分词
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

        // 分词器输出 u32，ONNX 输入为 int64
        let ids_vec: Vec<i64> = input_ids.iter().map(|&v| v as i64).collect();
        let mask_vec: Vec<i64> = attention_mask.iter().map(|&v| v as i64).collect();
        let type_vec: Vec<i64> = token_type_ids.iter().map(|&v| v as i64).collect();

        // 构造 ONNX 输入（int64，(1, seq)）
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

        // last_hidden_state (1, seq, 384)
        let hidden = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| NodeError::Model(format!("extract hidden: {}", e)))?;
        let hidden_flat = hidden.as_slice().unwrap();
        let dim = hidden.shape()[2] as usize;

        // 均值池化（按 attention_mask 加权）
        let pooled = mean_pool(hidden_flat, attention_mask, seq, dim);
        Ok(pooled)
    }

    /// 余弦相似度。
    pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
        crate::models::embedder::cosine_similarity(a, b)
    }
}

impl Clone for TextEmbedder {
    fn clone(&self) -> Self {
        Self {
            session: self.session.clone(),
            tokenizer: self.tokenizer.clone(),
            max_len: self.max_len,
        }
    }
}

/// 原生：TextEmbedder 作为 Node（文本帧 → 嵌入存入 custom）。
#[cfg(not(target_arch = "wasm32"))]
impl Node for TextEmbedder {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let text = match &frame.data {
            FrameData::Text(t) => t.content.clone(),
            _ => return Err(NodeError::UnsupportedMediaType(frame.meta.media_type.clone())),
        };

        let embedding = self.infer(&text)?;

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

/// 均值池化：按 attention_mask 对 hidden states 加权求平均。
fn mean_pool(hidden: &[f32], attention_mask: &[u32], seq: usize, dim: usize) -> Vec<f32> {
    let mut pooled = vec![0.0f32; dim];
    let mut count = 0.0f32;
    for t in 0..seq {
        if attention_mask[t] > 0 {
            for d in 0..dim {
                pooled[d] += hidden[t * dim + d];
            }
            count += 1.0;
        }
    }
    if count > 0.0 {
        for d in 0..dim {
            pooled[d] /= count;
        }
    }
    pooled
}

#[cfg(test)]
mod tests {
    use super::mean_pool;

    #[test]
    fn mean_pool_all_masked() {
        // 全部 mask=0 → count=0 → 全 0
        let hidden = vec![1.0, 2.0, 3.0, 4.0];
        let mask = vec![0u32, 0];
        let out = mean_pool(&hidden, &mask, 2, 2);
        assert_eq!(out, vec![0.0, 0.0]);
    }

    #[test]
    fn mean_pool_weighted_average() {
        // 2 token 均 masked：[1,2] 与 [3,4] → 均值 [2,3]
        let hidden = vec![1.0, 2.0, 3.0, 4.0];
        let mask = vec![1u32, 1];
        let out = mean_pool(&hidden, &mask, 2, 2);
        assert!((out[0] - 2.0).abs() < 1e-6);
        assert!((out[1] - 3.0).abs() < 1e-6);
    }

    #[test]
    fn mean_pool_skips_unmasked() {
        // token0 未 mask，token1 masked → 仅用 token1 = [3,4]
        let hidden = vec![1.0, 2.0, 3.0, 4.0];
        let mask = vec![0u32, 1];
        let out = mean_pool(&hidden, &mask, 2, 2);
        assert!((out[0] - 3.0).abs() < 1e-6);
        assert!((out[1] - 4.0).abs() < 1e-6);
    }
}
