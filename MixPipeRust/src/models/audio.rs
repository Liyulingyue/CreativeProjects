#![allow(unused_imports, dead_code)]
use std::any::Any;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::node::{AudioData, Frame, FrameData, FrameMeta, Node, NodeError, Result};
use crate::Classification;

/// 音频分类器（YAMNet，521 类音频事件）。
///
/// 输入 1D 音频波形（`Vec<f32>`，范围 `[-1,1]`，建议 16kHz 单声道），
/// 输出 521 类音频事件的概率，取 top-k。类别名来自 `yamnet_class_map.csv`。
///
/// 对标 MediaPipe 的 Audio Classifier。
pub struct AudioClassifier {
    session: Arc<Mutex<ort::session::Session>>,
    classes: Vec<String>,
}

impl AudioClassifier {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_file<P: AsRef<Path>>(onnx_path: P, class_map_path: P) -> Result<Self> {
        let session = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?
            .commit_from_file(onnx_path.as_ref())
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;
        let classes = load_class_map(class_map_path.as_ref())
            .map_err(|e| NodeError::Model(format!("load class map: {}", e)))?;
        Ok(Self {
            session: Arc::new(Mutex::new(session)),
            classes,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_pretrained(model: crate::model_hub::PretrainedModel) -> Result<Self> {
        let onnx_path = crate::model_hub::get_model_path(model)
            .ok_or_else(|| NodeError::Model("Cannot get model cache path".to_string()))?;
        crate::pipeline::download_if_missing(&onnx_path)?;

        let map_name = "yamnet_class_map.csv";
        let map_path = crate::model_hub::get_cache_dir()
            .ok_or_else(|| NodeError::Model("Cannot get cache dir".to_string()))?
            .join(map_name);
        crate::pipeline::download_if_missing(&map_path)?;

        Self::from_file(&onnx_path, &map_path)
    }

    /// 对音频波形分类，返回 top-k 结果（按概率降序）。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn infer(&self, samples: &[f32]) -> Result<Vec<Classification>> {
        if samples.is_empty() {
            return Err(NodeError::Model("empty audio samples".to_string()));
        }
        let arr = ndarray::Array1::<f32>::from_vec(samples.to_vec());
        let input_value = ort::value::Value::from_array(arr.into_dyn())
            .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;

        let mut session = self.session.lock().unwrap();
        let outputs = session
            .run(ort::inputs![input_value])
            .map_err(|e| NodeError::Model(format!("inference: {}", e)))?;

        // output_0: (T, 521) 逐帧类别概率
        let scores = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| NodeError::Model(format!("extract scores: {}", e)))?;
        let scores_flat = scores.as_slice().unwrap();
        let frames = scores.shape()[0] as usize;
        let num_classes = scores.shape()[1] as usize;

        // 逐帧平均 → 521 个类别概率
        let mut mean_scores = vec![0.0f32; num_classes];
        for t in 0..frames {
            for c in 0..num_classes {
                mean_scores[c] += scores_flat[t * num_classes + c];
            }
        }
        if frames > 0 {
            for v in mean_scores.iter_mut() {
                *v /= frames as f32;
            }
        }

        // top-k
        let mut idx_score: Vec<(usize, f32)> =
            mean_scores.iter().enumerate().map(|(i, &s)| (i, s)).collect();
        idx_score.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());

        Ok(idx_score
            .into_iter()
            .take(5)
            .map(|(i, s)| Classification {
                index: i,
                label: self.classes.get(i).cloned().unwrap_or_else(|| "unknown".into()),
                score: s,
            })
            .collect())
    }
}

impl Clone for AudioClassifier {
    fn clone(&self) -> Self {
        Self {
            session: self.session.clone(),
            classes: self.classes.clone(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Node for AudioClassifier {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let audio = match &frame.data {
            FrameData::Audio(a) => a,
            _ => return Err(NodeError::UnsupportedMediaType(frame.meta.media_type.clone())),
        };
        let classifications = self.infer(&audio.samples)?;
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

/// 音频嵌入器（YAMNet，1024 维嵌入）。
///
/// 输入 1D 音频波形，输出逐帧 1024 维嵌入的帧间平均，作为整段音频的嵌入向量。
///
/// 对标 MediaPipe 的 Audio Embedder。
pub struct AudioEmbedder {
    session: Arc<Mutex<ort::session::Session>>,
}

impl AudioEmbedder {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self> {
        let session = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?
            .commit_from_file(path.as_ref())
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;
        Ok(Self {
            session: Arc::new(Mutex::new(session)),
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_pretrained(model: crate::model_hub::PretrainedModel) -> Result<Self> {
        let path = crate::model_hub::get_model_path(model)
            .ok_or_else(|| NodeError::Model("Cannot get model cache path".to_string()))?;
        crate::pipeline::download_if_missing(&path)?;
        Self::from_file(&path)
    }

    /// 对音频波形嵌入，返回 1024 维向量（帧间平均）。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn infer(&self, samples: &[f32]) -> Result<Vec<f32>> {
        if samples.is_empty() {
            return Err(NodeError::Model("empty audio samples".to_string()));
        }
        let arr = ndarray::Array1::<f32>::from_vec(samples.to_vec());
        let input_value = ort::value::Value::from_array(arr.into_dyn())
            .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;

        let mut session = self.session.lock().unwrap();
        let outputs = session
            .run(ort::inputs![input_value])
            .map_err(|e| NodeError::Model(format!("inference: {}", e)))?;

        // output_1: (T, 1024) 逐帧嵌入
        let emb = outputs[1]
            .try_extract_array::<f32>()
            .map_err(|e| NodeError::Model(format!("extract embedding: {}", e)))?;
        let emb_flat = emb.as_slice().unwrap();
        let frames = emb.shape()[0] as usize;
        let dim = emb.shape()[1] as usize;

        // 帧间平均
        let mut pooled = vec![0.0f32; dim];
        for t in 0..frames {
            for d in 0..dim {
                pooled[d] += emb_flat[t * dim + d];
            }
        }
        if frames > 0 {
            for v in pooled.iter_mut() {
                *v /= frames as f32;
            }
        }
        Ok(pooled)
    }
}

impl Clone for AudioEmbedder {
    fn clone(&self) -> Self {
        Self {
            session: self.session.clone(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Node for AudioEmbedder {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let audio = match &frame.data {
            FrameData::Audio(a) => a,
            _ => return Err(NodeError::UnsupportedMediaType(frame.meta.media_type.clone())),
        };
        let embedding = self.infer(&audio.samples)?;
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

/// 加载 YAMNet 类别映射 CSV（index,mid,display_name），返回 display_name 列表。
fn load_class_map<P: AsRef<Path>>(path: P) -> std::io::Result<Vec<String>> {
    let content = std::fs::read_to_string(path.as_ref())?;
    Ok(parse_class_map(&content))
}

/// 解析类别映射 CSV，跳过表头，返回 display_name 列表。
pub fn parse_class_map(content: &str) -> Vec<String> {
    content
        .lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            // 格式：index,mid,display_name（display_name 可能含逗号且被引号包裹）
            let parts: Vec<&str> = line.splitn(3, ',').collect();
            if parts.len() >= 3 {
                parts[2].trim().trim_matches('"').to_string()
            } else {
                parts.join(",")
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::parse_class_map;

    #[test]
    fn parse_class_map_basic() {
        let csv = "index,mid,display_name\n0,/m/09x0r,Speech\n1,/m/0ytgt,\"Child speech, kid speaking\"\n2,/m/01h8n0,Conversation\n";
        let classes = parse_class_map(csv);
        assert_eq!(classes.len(), 3);
        assert_eq!(classes[0], "Speech");
        assert_eq!(classes[1], "Child speech, kid speaking");
        assert_eq!(classes[2], "Conversation");
    }

    #[test]
    fn parse_class_map_empty_lines() {
        let csv = "index,mid,display_name\n\n0,/m/09x0r,Speech\n\n";
        let classes = parse_class_map(csv);
        assert_eq!(classes.len(), 1);
        assert_eq!(classes[0], "Speech");
    }
}
