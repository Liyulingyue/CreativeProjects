#![allow(unused_imports, dead_code)]
use std::any::Any;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::node::{Frame, FrameData, FrameMeta, Node, NodeError, Result};

/// CONLL03 BIO 标签（与 SubegSingh/bert-finetuned-ner 一致）。
const NER_LABELS: [&str; 9] = [
    "O", "B-PER", "I-PER", "B-ORG", "I-ORG", "B-LOC", "I-LOC", "B-MISC", "I-MISC",
];

/// 识别到的命名实体。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Entity {
    pub text: String,
    pub label: String,
    pub start: usize,
    pub end: usize,
}

/// 文本命名实体识别器（BERT NER，CONLL03 BIO，9 类）。
///
/// 流程：分词 → Transformer ONNX → 逐 token argmax → BIO 解码 → 实体（含字符区间）。
pub struct TextNer {
    session: Arc<Mutex<ort::session::Session>>,
    tokenizer: tokenizers::Tokenizer,
    max_len: usize,
}

impl TextNer {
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
            max_len: 128,
        })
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

    /// 原生：对文本做命名实体识别，返回实体列表。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn infer(&self, text: &str) -> Result<Vec<Entity>> {
        let encoding = self
            .tokenizer
            .encode(text, true)
            .map_err(|e| NodeError::Model(format!("tokenize: {}", e)))?;
        let input_ids = encoding.get_ids();
        let attention_mask = encoding.get_attention_mask();
        let token_type_ids = encoding.get_type_ids();
        let offsets = encoding.get_offsets();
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

        // logits (1, seq, num_labels) → 逐 token argmax
        let logits = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| NodeError::Model(format!("extract logits: {}", e)))?;
        let logits_flat = logits.as_slice().unwrap();
        let num_labels = logits.shape()[2] as usize;
        let mut token_labels = Vec::with_capacity(seq);
        for t in 0..seq {
            let row = &logits_flat[t * num_labels..(t + 1) * num_labels];
            let mut best = 0usize;
            let mut best_v = f32::MIN;
            for (i, &v) in row.iter().enumerate() {
                if v > best_v {
                    best_v = v;
                    best = i;
                }
            }
            token_labels.push(best);
        }

        // BIO 解码 → 实体
        let entities = decode_bio(&token_labels, offsets, text);
        Ok(entities)
    }
}

impl Clone for TextNer {
    fn clone(&self) -> Self {
        Self {
            session: self.session.clone(),
            tokenizer: self.tokenizer.clone(),
            max_len: self.max_len,
        }
    }
}

/// 原生：TextNer 作为 Node。
#[cfg(not(target_arch = "wasm32"))]
impl Node for TextNer {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let text = match &frame.data {
            FrameData::Text(t) => t.content.clone(),
            _ => return Err(NodeError::UnsupportedMediaType(frame.meta.media_type.clone())),
        };

        let entities = self.infer(&text)?;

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
            "entities".to_string(),
            serde_json::to_value(entities).unwrap(),
        );
        Ok(out_frame)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// BIO 标签解码为实体。
fn decode_bio(
    token_labels: &[usize],
    offsets: &[tokenizers::Offsets],
    text: &str,
) -> Vec<Entity> {
    let mut entities = Vec::new();
    let mut current: Option<(String, usize, usize)> = None; // (label, start_token, end_token)

    for (i, &lab) in token_labels.iter().enumerate() {
        let label = if lab < NER_LABELS.len() { NER_LABELS[lab] } else { "O" };
        if label.starts_with("B-") {
            if let Some((l, s, e)) = current.take() {
                push_entity(&mut entities, l, s, e, offsets, text);
            }
            current = Some((label[2..].to_string(), i, i));
        } else if label.starts_with("I-") {
            let type_ = &label[2..];
            match &current {
                Some((l, _, _)) if l == type_ => {
                    current.as_mut().unwrap().2 = i;
                }
                _ => {
                    if let Some((l, s, e)) = current.take() {
                        push_entity(&mut entities, l, s, e, offsets, text);
                    }
                    current = Some((type_.to_string(), i, i));
                }
            }
        } else {
            if let Some((l, s, e)) = current.take() {
                push_entity(&mut entities, l, s, e, offsets, text);
            }
        }
    }
    if let Some((l, s, e)) = current {
        push_entity(&mut entities, l, s, e, offsets, text);
    }
    entities
}

fn push_entity(
    entities: &mut Vec<Entity>,
    label: String,
    s: usize,
    e: usize,
    offsets: &[tokenizers::Offsets],
    text: &str,
) {
    if s > e || s >= offsets.len() {
        return;
    }
    let start = offsets[s].0;
    let end = offsets[e].1;
    if end <= start {
        return;
    }
    let entity_text = text.get(start..end).unwrap_or("").to_string();
    entities.push(Entity { text: entity_text, label, start, end });
}
