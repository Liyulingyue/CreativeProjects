#![allow(unused_imports, dead_code)]
use std::any::Any;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::node::{Frame, FrameData, FrameMeta, Keypoint, Node, NodeError, Result};
use crate::models::rtmpose::{decode_simcc, preprocess_rtmpose};

/// 动物关键点检测器（RTMPose-Animal-AP10K，17 关键点）。
///
/// 对标 MediaPipe 的 Animal Landmarker。输入 256×256，输出 17 个动物关键点，
/// 复用 RTMPose 的预处理与 simcc 解码。
pub struct AnimalLandmarker {
    session: Arc<Mutex<ort::session::Session>>,
}

impl AnimalLandmarker {
    /// 原生：从本地模型文件加载。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self> {
        let session = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?
            .commit_from_file(path.as_ref())
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;
        Ok(Self { session: Arc::new(Mutex::new(session)) })
    }

    /// 原生：从预训练模型加载。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_pretrained(model: crate::model_hub::PretrainedModel) -> Result<Self> {
        let path = crate::model_hub::get_model_path(model)
            .ok_or_else(|| NodeError::Model("Cannot get model cache path".to_string()))?;
        crate::pipeline::download_if_missing(&path)?;
        Self::from_file(&path)
    }

    /// 原生：运行动物关键点检测，返回 17 个关键点（原图坐标）。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<Keypoint>> {
        let (blob, scale, left, top, new_w, new_h) =
            preprocess_rtmpose(pixels, width, height, 256, 256);

        let input_value = ort::value::Value::from_array(blob.into_dyn())
            .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;

        let mut session = self.session.lock().unwrap();
        let outputs = session
            .run(ort::inputs![input_value])
            .map_err(|e| NodeError::Model(format!("inference: {}", e)))?;

        let simcc_x = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| NodeError::Model(format!("extract simcc_x: {}", e)))?;
        let simcc_y = outputs[1]
            .try_extract_array::<f32>()
            .map_err(|e| NodeError::Model(format!("extract simcc_y: {}", e)))?;

        let keypoints = decode_simcc(
            &simcc_x,
            &simcc_y,
            height as f32,
            width as f32,
            256.0,
            256.0,
            left,
            top,
            new_w,
            new_h,
            scale,
        );

        Ok(keypoints)
    }
}

impl Clone for AnimalLandmarker {
    fn clone(&self) -> Self {
        Self { session: self.session.clone() }
    }
}

/// 原生：AnimalLandmarker 作为 Node。
#[cfg(not(target_arch = "wasm32"))]
impl Node for AnimalLandmarker {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let img = match &frame.data {
            FrameData::Image(img) => img,
            _ => return Err(NodeError::UnsupportedMediaType(frame.meta.media_type.clone())),
        };

        let keypoints = self.infer(&img.pixels, img.width, img.height)?;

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
            "animal_keypoints".to_string(),
            serde_json::to_value(keypoints).unwrap(),
        );
        Ok(out_frame)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
