#![allow(unused_imports, dead_code)]
use crate::node::{Detection, ImageData, Keypoint, NodeError, Person, Result};
use crate::models::{MediaPipeFaceDetection, RtmDet, RtmPose};
use crate::model_hub::PretrainedModel;
use std::ops::Range;
use std::path::{Path, PathBuf};

pub enum PoseModel {
    Body,
    WholeBody,
    Face,
    Hand,
}

impl PoseModel {
    fn input_size(&self) -> (usize, usize) {
        match self {
            PoseModel::Body | PoseModel::WholeBody => (256, 192),
            PoseModel::Face | PoseModel::Hand => (256, 256),
        }
    }
}

/// 检测器抽象：统一产出 `Vec<Detection>`，供 Pipeline 裁剪后送入姿态模型。
///
/// - Body / WholeBody / Hand 使用 [`Detector::RtmDet`]（检测人）；
/// - Face 使用 [`Detector::Face`]（检测人脸），因为 `RTMPose-Face` 期望紧贴人脸的裁剪。
pub enum Detector {
    RtmDet(RtmDet),
    Face(MediaPipeFaceDetection),
}

#[cfg(not(target_arch = "wasm32"))]
impl Detector {
    /// 对输入图像运行检测，返回原图坐标系下的检测框。
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<Detection>> {
        match self {
            Detector::RtmDet(d) => d.infer(pixels, width, height),
            Detector::Face(d) => d.infer(pixels, width, height),
        }
    }

    /// 从模型文件路径构造检测器，按文件名推断类型。
    pub fn from_path<P: AsRef<Path>>(path: P) -> Result<Self> {
        let p = path.as_ref();
        let name = p.to_string_lossy().to_lowercase();
        if name.contains("mediapipe_face") {
            Ok(Detector::Face(MediaPipeFaceDetection::from_file(p)?))
        } else {
            Ok(Detector::RtmDet(RtmDet::from_file(p)?))
        }
    }

    /// 从预训练模型构造检测器（按需下载）。
    pub fn from_pretrained(model: PretrainedModel) -> Result<Self> {
        let path = crate::model_hub::get_model_path(model)
            .ok_or_else(|| NodeError::Model("Cannot get model cache path".to_string()))?;
        download_if_missing(&path)?;
        Self::from_path(&path)
    }
}

/// 检测 + 姿态的通用流水线。
///
/// 检测器产出检测框，对每个框裁剪后送入姿态模型，关键点坐标回映到原图。
/// Face 变体自动使用人脸检测器，Body/WholeBody 使用人体检测器。
pub struct Pipeline {
    detector: Detector,
    pose_estimator: RtmPose,
}

#[cfg(not(target_arch = "wasm32"))]
impl Pipeline {
    pub fn builder() -> PipelineBuilder {
        PipelineBuilder::new()
    }

    pub fn from_files(detector_path: &Path, pose_path: &Path) -> Result<Self> {
        let detector = Detector::from_path(detector_path)?;
        let pose_estimator = RtmPose::from_file(pose_path)?;
        Ok(Self { detector, pose_estimator })
    }

    pub fn from_detector(detector: Detector, pose_path: &Path) -> Result<Self> {
        let pose_estimator = RtmPose::from_file(pose_path)?;
        Ok(Self { detector, pose_estimator })
    }

    pub fn run(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<Person>> {
        let detections = self.detector.infer(pixels, width, height)?;

        let mut persons = Vec::new();
        for det in &detections {
            let crop_result = crop_and_resize(pixels, width, height, &det.bbox)?;
            let keypoints = self.pose_estimator.infer(
                &crop_result.pixels,
                crop_result.width,
                crop_result.height,
            )?;

            let adjusted_kpts = adjust_keypoints(&keypoints, &det.bbox);

            persons.push(Person {
                bbox: det.bbox,
                keypoints: adjusted_kpts,
            });
        }

        Ok(persons)
    }
}

/// 两段式手部关键点流水线。
///
/// **第一段**：[`RtmDet`] 检测人 → 裁剪人体 → [`RtmPose`]（WholeBody, 133）定位手部；
/// **第二段**：按 WholeBody 手部关键点算手的 bbox → 裁剪每只手 → [`RtmPose`]（Hand, 21）精修，
/// 再做两级坐标回映（手裁剪坐标 → 人体裁剪坐标 → 原图坐标）。
///
/// 这样 `RTMPose-Hand` 拿到的是紧贴手部的裁剪，而非整条手臂/身体，从而达到与
/// Body/WholeBody 同等的可靠性。
pub struct HandPipeline {
    detector: RtmDet,
    wholebody: RtmPose,
    hand_pose: RtmPose,
}

/// WholeBody 133 关键点中左右手的索引区间（mmpose 标准布局：
/// body 0-16 / foot 17-22 / face 23-90 / 左手 91-111 / 右手 112-132）。
/// 左右手归属在实现时经测试图 + MediaPipe 实测校验，如需互换仅需调整这两个区间。
const WHOLEBODY_LEFT_HAND: Range<usize> = 91..112;
const WHOLEBODY_RIGHT_HAND: Range<usize> = 112..133;

#[cfg(not(target_arch = "wasm32"))]
impl HandPipeline {
    pub fn builder() -> HandPipelineBuilder {
        HandPipelineBuilder::new()
    }

    pub fn from_files(
        detector_path: &Path,
        wholebody_path: &Path,
        hand_path: &Path,
    ) -> Result<Self> {
        Ok(Self {
            detector: RtmDet::from_file(detector_path)?,
            wholebody: RtmPose::from_file(wholebody_path)?,
            hand_pose: RtmPose::from_file(hand_path)?,
        })
    }

    /// 运行两段式手部关键点估计，返回每只手的 `Person`（bbox + 21 关键点，原图坐标）。
    pub fn run(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<Person>> {
        let detections = self.detector.infer(pixels, width, height)?;

        let mut hands = Vec::new();
        for det in &detections {
            // 第一段：裁剪人体 → WholeBody 定位（关键点在人体裁剪坐标系内）
            let person_crop = crop_and_resize(pixels, width, height, &det.bbox)?;
            let wb_kpts = self.wholebody.infer(
                &person_crop.pixels,
                person_crop.width,
                person_crop.height,
            )?;

            // 第二段：对每只手算 bbox → 裁剪 → Hand 精修 → 两级回映
            for range in [WHOLEBODY_LEFT_HAND, WHOLEBODY_RIGHT_HAND] {
                if range.end > wb_kpts.len() {
                    continue;
                }
                let hand_kpts_crop = &wb_kpts[range];
                let Some(hand_bbox_crop) =
                    hand_bbox(hand_kpts_crop, person_crop.width, person_crop.height)
                else {
                    continue;
                };

                let hand_crop = crop_and_resize(
                    &person_crop.pixels,
                    person_crop.width,
                    person_crop.height,
                    &hand_bbox_crop,
                )?;
                let refined = self
                    .hand_pose
                    .infer(&hand_crop.pixels, hand_crop.width, hand_crop.height)?;

                // 两级回映：手裁剪坐标 + 手部 bbox 偏移（→人体裁剪坐标）+ 人体 bbox 偏移（→原图）
                let adjusted: Vec<Keypoint> = refined
                    .iter()
                    .map(|kp| Keypoint {
                        x: kp.x + hand_bbox_crop[0] + det.bbox[0],
                        y: kp.y + hand_bbox_crop[1] + det.bbox[1],
                        confidence: kp.confidence,
                    })
                    .collect();

                // 手部 bbox 同步回映到原图，便于可视化
                let hand_bbox_orig = [
                    hand_bbox_crop[0] + det.bbox[0],
                    hand_bbox_crop[1] + det.bbox[1],
                    hand_bbox_crop[2] + det.bbox[0],
                    hand_bbox_crop[3] + det.bbox[1],
                ];

                hands.push(Person {
                    bbox: hand_bbox_orig,
                    keypoints: adjusted,
                });
            }
        }

        Ok(hands)
    }
}

pub struct PipelineBuilder {
    detector_path: Option<PathBuf>,
    detector_model: Option<PretrainedModel>,
    pose_path: Option<PathBuf>,
    pose_model: Option<PretrainedModel>,
}

#[cfg(not(target_arch = "wasm32"))]
impl PipelineBuilder {
    pub fn new() -> Self {
        Self {
            detector_path: None,
            detector_model: None,
            pose_path: None,
            pose_model: None,
        }
    }

    pub fn detector<P: AsRef<Path>>(mut self, path: P) -> Self {
        self.detector_path = Some(path.as_ref().to_path_buf());
        self
    }

    pub fn detector_model(mut self, model: PretrainedModel) -> Self {
        self.detector_model = Some(model);
        self
    }

    pub fn pose<P: AsRef<Path>>(mut self, path: P) -> Self {
        self.pose_path = Some(path.as_ref().to_path_buf());
        self
    }

    pub fn body_pose<P: AsRef<Path>>(self, pose_path: P) -> Self {
        self.pose(pose_path)
    }

    pub fn wholebody_pose<P: AsRef<Path>>(self, pose_path: P) -> Self {
        self.pose(pose_path)
    }

    pub fn face_pose<P: AsRef<Path>>(self, pose_path: P) -> Self {
        self.pose(pose_path)
    }

    pub fn hand_pose<P: AsRef<Path>>(self, pose_path: P) -> Self {
        self.pose(pose_path)
    }

    pub fn pose_model(mut self, model: PretrainedModel) -> Self {
        self.pose_model = Some(model);
        self
    }

    pub fn build(self) -> Result<Pipeline> {
        let pose_path = self.resolve_pose_path()?;
        let pose_estimator = RtmPose::from_file(&pose_path)?;
        let detector = self.resolve_detector(&pose_path)?;
        Ok(Pipeline {
            detector,
            pose_estimator,
        })
    }

    fn resolve_pose_path(&self) -> Result<PathBuf> {
        if let Some(p) = &self.pose_path {
            return Ok(p.clone());
        }
        if let Some(model) = self.pose_model {
            let path = crate::model_hub::get_model_path(model)
                .ok_or_else(|| NodeError::Model("Cannot get model cache path".to_string()))?;
            download_if_missing(&path)?;
            return Ok(path);
        }
        Err(NodeError::Process("pose path not set".to_string()))
    }

    /// 检测器选择：手动指定优先；否则按 pose 变体自动选——
    /// Face → MediaPipeFaceDetection，Body/WholeBody → RtmDet。
    fn resolve_detector(&self, pose_path: &Path) -> Result<Detector> {
        if let Some(p) = &self.detector_path {
            let p = p.clone();
            download_if_missing(&p)?;
            return Detector::from_path(&p);
        }
        if let Some(model) = self.detector_model {
            return Detector::from_pretrained(model);
        }
        if self.pose_is_face(pose_path) {
            Detector::from_pretrained(PretrainedModel::MediaPipeFaceDetectionFullRange)
        } else {
            Detector::from_pretrained(PretrainedModel::RtmDetTiny)
        }
    }

    fn pose_is_face(&self, pose_path: &Path) -> bool {
        if let Some(model) = self.pose_model {
            return matches!(model, PretrainedModel::RtmPoseFace);
        }
        let name = pose_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_lowercase();
        name.contains("face")
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for PipelineBuilder {
    fn default() -> Self {
        Self::new()
    }
}

pub struct HandPipelineBuilder {
    detector_path: Option<PathBuf>,
    wholebody_path: Option<PathBuf>,
    hand_path: Option<PathBuf>,
}

#[cfg(not(target_arch = "wasm32"))]
impl HandPipelineBuilder {
    pub fn new() -> Self {
        Self {
            detector_path: None,
            wholebody_path: None,
            hand_path: None,
        }
    }

    pub fn detector<P: AsRef<Path>>(mut self, path: P) -> Self {
        self.detector_path = Some(path.as_ref().to_path_buf());
        self
    }

    pub fn detector_model(mut self, model: PretrainedModel) -> Self {
        self.detector_path = crate::model_hub::get_model_path(model);
        self
    }

    pub fn wholebody<P: AsRef<Path>>(mut self, path: P) -> Self {
        self.wholebody_path = Some(path.as_ref().to_path_buf());
        self
    }

    pub fn wholebody_model(mut self, model: PretrainedModel) -> Self {
        self.wholebody_path = crate::model_hub::get_model_path(model);
        self
    }

    pub fn hand<P: AsRef<Path>>(mut self, path: P) -> Self {
        self.hand_path = Some(path.as_ref().to_path_buf());
        self
    }

    pub fn hand_model(mut self, model: PretrainedModel) -> Self {
        self.hand_path = crate::model_hub::get_model_path(model);
        self
    }

    pub fn build(self) -> Result<HandPipeline> {
        let detector_path = self
            .detector_path
            .ok_or_else(|| NodeError::Process("detector path not set".to_string()))?;
        let wholebody_path = self
            .wholebody_path
            .ok_or_else(|| NodeError::Process("wholebody path not set".to_string()))?;
        let hand_path = self
            .hand_path
            .ok_or_else(|| NodeError::Process("hand path not set".to_string()))?;

        download_if_missing(&detector_path)?;
        download_if_missing(&wholebody_path)?;
        download_if_missing(&hand_path)?;

        HandPipeline::from_files(
            detector_path.as_path(),
            wholebody_path.as_path(),
            hand_path.as_path(),
        )
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for HandPipelineBuilder {
    fn default() -> Self {
        Self::new()
    }
}

/// 按 bbox 从图像裁剪（不缩放，仅裁剪），返回裁剪后的 [`ImageData`]。
fn crop_and_resize(
    pixels: &[u8],
    img_w: u32,
    _img_h: u32,
    bbox: &[f32; 4],
) -> Result<ImageData> {
    let [x1, y1, x2, y2] = *bbox;
    let crop_w = (x2 - x1) as u32;
    let crop_h = (y2 - y1) as u32;

    if crop_w == 0 || crop_h == 0 {
        return Err(NodeError::Process("Invalid crop size".to_string()));
    }

    let x1 = x1.max(0.0) as u32;
    let y1 = y1.max(0.0) as u32;
    let x2 = x2.min(img_w as f32) as u32;
    let y2 = y2.min(_img_h as f32) as u32;

    let mut crop_pixels = Vec::with_capacity((crop_w * crop_h * 3) as usize);
    for y in y1..y2 {
        for x in x1..x2 {
            let idx = ((y * img_w + x) * 3) as usize;
            crop_pixels.push(pixels[idx]);
            crop_pixels.push(pixels[idx + 1]);
            crop_pixels.push(pixels[idx + 2]);
        }
    }

    Ok(ImageData {
        width: x2 - x1,
        height: y2 - y1,
        format: crate::node::PixelFormat::Rgb,
        pixels: crop_pixels,
    })
}

/// 将关键点坐标加上 bbox 偏移，回映到原图坐标系。
fn adjust_keypoints(keypoints: &[Keypoint], bbox: &[f32; 4]) -> Vec<Keypoint> {
    keypoints
        .iter()
        .map(|kp| Keypoint {
            x: kp.x + bbox[0],
            y: kp.y + bbox[1],
            confidence: kp.confidence,
        })
        .collect()
}

/// 由一组关键点计算紧密包围框，四周留 20% 边距，并裁剪到给定范围内。
/// 返回 `None` 表示关键点为空或得到的框无效。
fn hand_bbox(kpts: &[Keypoint], crop_w: u32, crop_h: u32) -> Option<[f32; 4]> {
    if kpts.is_empty() {
        return None;
    }
    let xs: Vec<f32> = kpts.iter().map(|k| k.x).collect();
    let ys: Vec<f32> = kpts.iter().map(|k| k.y).collect();

    let x1 = xs.iter().cloned().fold(f32::MAX, f32::min);
    let y1 = ys.iter().cloned().fold(f32::MAX, f32::min);
    let x2 = xs.iter().cloned().fold(f32::MIN, f32::max);
    let y2 = ys.iter().cloned().fold(f32::MIN, f32::max);

    let margin = 0.2 * ((x2 - x1).max(y2 - y1)).max(1.0);
    let bbox = [
        (x1 - margin).max(0.0),
        (y1 - margin).max(0.0),
        (x2 + margin).min(crop_w as f32),
        (y2 + margin).min(crop_h as f32),
    ];

    if bbox[2] > bbox[0] && bbox[3] > bbox[1] {
        Some(bbox)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{adjust_keypoints, crop_and_resize, hand_bbox};
    use crate::node::{Keypoint, NodeError};

    fn kpt(x: f32, y: f32) -> Keypoint {
        Keypoint { x, y, confidence: 1.0 }
    }

    #[test]
    fn adjust_keypoints_adds_offset() {
        let kpts = vec![kpt(1.0, 2.0), kpt(3.0, 4.0)];
        let out = adjust_keypoints(&kpts, &[10.0, 20.0, 30.0, 40.0]);
        assert_eq!(out[0].x, 11.0);
        assert_eq!(out[0].y, 22.0);
        assert_eq!(out[1].x, 13.0);
        assert_eq!(out[1].y, 24.0);
    }

    #[test]
    fn crop_and_resize_full() {
        let px = vec![10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120];
        let img = crop_and_resize(&px, 2, 2, &[0.0, 0.0, 2.0, 2.0]).unwrap();
        assert_eq!(img.width, 2);
        assert_eq!(img.height, 2);
        assert_eq!(&img.pixels[0..3], &[10, 20, 30]);
    }

    #[test]
    fn crop_and_resize_subregion() {
        let px = vec![10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120];
        let img = crop_and_resize(&px, 2, 2, &[0.0, 0.0, 1.0, 1.0]).unwrap();
        assert_eq!(img.width, 1);
        assert_eq!(img.height, 1);
        assert_eq!(img.pixels, vec![10, 20, 30]);
    }

    #[test]
    fn crop_and_resize_invalid_bbox() {
        let px = vec![10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120];
        let err = crop_and_resize(&px, 2, 2, &[0.0, 0.0, 0.0, 0.0]);
        assert!(matches!(err, Err(NodeError::Process(_))));
    }

    #[test]
    fn hand_bbox_computes_margin() {
        // 关键点 (10,10)-(20,20)，边距 0.2*10=2
        let kpts = vec![kpt(10.0, 10.0), kpt(20.0, 20.0)];
        let bbox = hand_bbox(&kpts, 100, 100).unwrap();
        assert_eq!(bbox[0], 8.0);
        assert_eq!(bbox[1], 8.0);
        assert_eq!(bbox[2], 22.0);
        assert_eq!(bbox[3], 22.0);
    }

    #[test]
    fn hand_bbox_empty_returns_none() {
        assert!(hand_bbox(&[], 100, 100).is_none());
    }

    #[test]
    fn hand_bbox_clamps_to_crop() {
        // 单点 (95,95)，extent=0 → margin=0.2*1.0=0.2
        let kpts = vec![kpt(95.0, 95.0)];
        let bbox = hand_bbox(&kpts, 100, 100).unwrap();
        assert_eq!(bbox[0], 94.8);
        assert_eq!(bbox[2], 95.2);
    }
}

/// 若模型文件不存在，按文件名推断预训练模型并下载到缓存路径。
#[cfg(not(target_arch = "wasm32"))]
pub fn download_if_missing(path: &Path) -> Result<()> {
    if path.exists() {
        return Ok(());
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");

    // 辅助文件（分类标签 / 分词器 / ONNX 外部数据）按文件名直接从 hub 下载
    let is_aux = match name {
        "mobilenetv3_labels.txt"
        | "text_tokenizer.json"
        | "text_classifier_tokenizer.json"
        | "text_ner_tokenizer.json"
        | "lang_tokenizer.json"
        | "ppocr_dict.txt"
        | "face_blendshapes.onnx.data"
        | "yamnet_class_map.csv"
        | "text_sum_dec.onnx"
        | "text_sum_tokenizer.json"
        | "u2net.onnx.data" => true,
        _ => false,
    };
    if is_aux {
        crate::model_hub::download_file_by_name(name)
            .map_err(|e| NodeError::Model(format!("download: {}", e)))?;
        return Ok(());
    }

    let model = match name {
        "rtmdet-tiny-mmdeploy.onnx" => PretrainedModel::RtmDetTiny,
        "rtmpose-tiny-mmdeploy.onnx" => PretrainedModel::RtmPoseBody,
        "rtmpose-wholebody-mmdeploy.onnx" => PretrainedModel::RtmPoseWholeBody,
        "rtmpose-face-mmdeploy.onnx" => PretrainedModel::RtmPoseFace,
        "rtmpose-hand-mmdeploy.onnx" => PretrainedModel::RtmPoseHand,
        "movenet_singlepose_lightning.onnx" => PretrainedModel::MoveNetSinglePoseLightning,
        "movenet_singlepose_thunder.onnx" => PretrainedModel::MoveNetSinglePoseThunder,
        "movenet_multipose_lightning.onnx" => PretrainedModel::MoveNetMultiPoseLightning,
        "mediapipe_face_detection_full_range.onnx" => {
            PretrainedModel::MediaPipeFaceDetectionFullRange
        }
        "mediapipe_face_detection_short_range.onnx" => {
            PretrainedModel::MediaPipeFaceDetectionShortRange
        }
        "mediapipe_face_landmark.onnx" => PretrainedModel::MediaPipeFaceLandmark,
        "mobilenetv3_small.onnx" => PretrainedModel::MobileNetV3Small,
        "mobilenetv3_embed.onnx" => PretrainedModel::MobileNetV3Embed,
        "clip_vit_b32_embed.onnx" => PretrainedModel::ClipViTB32Embed,
        "face_stylizer.onnx" => PretrainedModel::FaceStylizer,
        "rtm_animal.onnx" => PretrainedModel::AnimalLandmarker,
        "text_embed.onnx" => PretrainedModel::TextEmbedderModel,
        "text_classifier.onnx" => PretrainedModel::TextClassifierModel,
        "text_ner.onnx" => PretrainedModel::TextNerModel,
        "u2net.onnx" => PretrainedModel::U2Net,
        "ppocr_det.onnx" => PretrainedModel::OcrDet,
        "ppocr_rec.onnx" => PretrainedModel::OcrRec,
        "hair_seg.onnx" => PretrainedModel::HairSegmenter,
        "midas_depth.onnx" => PretrainedModel::DepthEstimator,
        "lang_detect.onnx" => PretrainedModel::LanguageIdentifier,
        "face_blendshapes.onnx" => PretrainedModel::FaceBlendshapesModel,
        "yamnet.onnx" => PretrainedModel::AudioClassifierModel,
        "text_sum_enc.onnx" => PretrainedModel::TextSummarizerModel,
        _ => {
            return Err(NodeError::Model(format!(
                "cannot auto-download unknown model file: {}",
                name
            )))
        }
    };
    crate::model_hub::download_model_blocking(model)
        .map_err(|e| NodeError::Model(format!("download: {}", e)))?;
    Ok(())
}
