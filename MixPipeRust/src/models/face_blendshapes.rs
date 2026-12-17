#![allow(unused_imports, dead_code)]
use std::any::Any;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::node::{Frame, FrameData, FrameMeta, Node, NodeError, Result};

/// ARKit 51 个 blendshape 名称（与模型输出顺序一致）。
const AR_BLENDSHAPES: [&str; 51] = [
    "browDownLeft", "browDownRight", "browInnerUp", "browOuterUpLeft", "browOuterUpRight",
    "cheekPuff", "cheekSquintLeft", "cheekSquintRight", "eyeBlinkLeft", "eyeBlinkRight",
    "eyeLookDownLeft", "eyeLookDownRight", "eyeLookInLeft", "eyeLookInRight",
    "eyeLookOutLeft", "eyeLookOutRight", "eyeLookUpLeft", "eyeLookUpRight",
    "eyeSquintLeft", "eyeSquintRight", "eyeWideLeft", "eyeWideRight", "jawForward", "jawLeft",
    "jawOpen", "jawRight", "mouthClose", "mouthDimpleLeft", "mouthDimpleRight",
    "mouthFrownLeft", "mouthFrownRight", "mouthFunnel", "mouthLeft", "mouthLowerDownLeft",
    "mouthLowerDownRight", "mouthPressLeft", "mouthPressRight", "mouthPucker", "mouthRight",
    "mouthRollLower", "mouthRollUpper", "mouthShrugLower", "mouthShrugUpper",
    "mouthSmileLeft", "mouthSmileRight", "mouthStretchLeft", "mouthStretchRight",
    "mouthUpperUpLeft", "mouthUpperUpRight", "noseSneerLeft", "noseSneerRight",
];

/// 单个 blendshape 项。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct BlendshapeItem {
    pub name: String,
    pub value: f32,
}

/// 人脸 blendshape 识别结果。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FaceBlendshapesResult {
    /// 51 个 ARKit blendshape（表情系数，0~1）
    pub blendshapes: Vec<BlendshapeItem>,
    /// 27 个 Facial Action Units（原始值）
    pub aus: Vec<f32>,
}

/// 人脸 blendshape 识别器（ResNet-18，ARKit 51 blendshape + 27 AU）。
///
/// 输入人脸裁剪图，resize 到 224×224 + ImageNet 归一化，输出 51 个 blendshape
/// 与 27 个 Action Unit。补齐 MediaPipe Holistic Landmarker 的 face blendshapes 部分。
pub struct FaceBlendshapes {
    session: Arc<Mutex<ort::session::Session>>,
    input_size: u32,
}

impl FaceBlendshapes {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self> {
        let session = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?
            .commit_from_file(path.as_ref())
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;
        Ok(Self {
            session: Arc::new(Mutex::new(session)),
            input_size: 224,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_pretrained(model: crate::model_hub::PretrainedModel) -> Result<Self> {
        let path = crate::model_hub::get_model_path(model)
            .ok_or_else(|| NodeError::Model("Cannot get model cache path".to_string()))?;
        crate::pipeline::download_if_missing(&path)?;

        // 外部数据文件（.onnx.data）需与 .onnx 同名同目录
        let data_name = "face_blendshapes.onnx.data";
        let data_path = crate::model_hub::get_cache_dir()
            .ok_or_else(|| NodeError::Model("Cannot get cache dir".to_string()))?
            .join(data_name);
        crate::pipeline::download_if_missing(&data_path)?;

        Self::from_file(&path)
    }

    /// 对人脸裁剪图识别 blendshape，返回 51 个表情系数 + 27 个 AU。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<FaceBlendshapesResult> {
        let sz = self.input_size;
        let blob = preprocess_blendshapes(pixels, width, height, sz);

        let input_value = ort::value::Value::from_array(blob.into_dyn())
            .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;

        let mut session = self.session.lock().unwrap();
        let outputs = session
            .run(ort::inputs![input_value])
            .map_err(|e| NodeError::Model(format!("inference: {}", e)))?;

        // 输出：au (1,27), blendshape (1,51)
        let au = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| NodeError::Model(format!("extract au: {}", e)))?;
        let bs = outputs[1]
            .try_extract_array::<f32>()
            .map_err(|e| NodeError::Model(format!("extract blendshape: {}", e)))?;

        let au_vec: Vec<f32> = au.as_slice().unwrap().to_vec();
        let bs_vec: Vec<f32> = bs.as_slice().unwrap().to_vec();

        let blendshapes: Vec<BlendshapeItem> = AR_BLENDSHAPES
            .iter()
            .enumerate()
            .map(|(i, name)| BlendshapeItem {
                name: name.to_string(),
                value: bs_vec.get(i).copied().unwrap_or(0.0),
            })
            .collect();

        Ok(FaceBlendshapesResult { blendshapes, aus: au_vec })
    }
}

impl Clone for FaceBlendshapes {
    fn clone(&self) -> Self {
        Self {
            session: self.session.clone(),
            input_size: self.input_size,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Node for FaceBlendshapes {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let img = match &frame.data {
            FrameData::Image(img) => img,
            _ => return Err(NodeError::UnsupportedMediaType(frame.meta.media_type.clone())),
        };
        let result = self.infer(&img.pixels, img.width, img.height)?;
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
            "face_blendshapes".to_string(),
            serde_json::to_value(result).unwrap(),
        );
        Ok(out_frame)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// 预处理：resize 到 sz×sz → NCHW → ImageNet mean/std 归一化，RGB 序。
fn preprocess_blendshapes(
    pixels: &[u8],
    width: u32,
    height: u32,
    sz: u32,
) -> ndarray::Array4<f32> {
    let mean: [f32; 3] = [0.485, 0.456, 0.406];
    let std: [f32; 3] = [0.229, 0.224, 0.225];

    let mut blob = ndarray::Array4::<f32>::zeros((1, 3, sz as usize, sz as usize));
    for y in 0..sz {
        let src_y = (y as f32 / sz as f32 * height as f32).min(height as f32 - 1.0) as u32;
        for x in 0..sz {
            let src_x = (x as f32 / sz as f32 * width as f32).min(width as f32 - 1.0) as u32;
            let idx = ((src_y * width + src_x) * 3) as usize;
            let r = pixels[idx] as f32 / 255.0;
            let g = pixels[idx + 1] as f32 / 255.0;
            let b = pixels[idx + 2] as f32 / 255.0;
            blob[[0, 0, y as usize, x as usize]] = (r - mean[0]) / std[0];
            blob[[0, 1, y as usize, x as usize]] = (g - mean[1]) / std[1];
            blob[[0, 2, y as usize, x as usize]] = (b - mean[2]) / std[2];
        }
    }
    blob
}

#[cfg(test)]
mod tests {
    use super::{preprocess_blendshapes, AR_BLENDSHAPES};

    #[test]
    fn ar_blendshapes_count_is_51() {
        assert_eq!(AR_BLENDSHAPES.len(), 51);
    }

    #[test]
    fn ar_blendshapes_unique() {
        // 名称不重复
        let mut names = AR_BLENDSHAPES.to_vec();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 51);
    }

    #[test]
    fn preprocess_blendshapes_shape_and_range() {
        let px = vec![0, 0, 0, 255, 255, 255];
        let blob = preprocess_blendshapes(&px, 1, 1, 2);
        assert_eq!(blob.shape().to_vec(), vec![1usize, 3, 2, 2]);
        for &v in blob.as_slice().unwrap() {
            assert!((-3.0..=4.0).contains(&v));
        }
    }
}
