use std::any::Any;

use crate::node::{Frame, FrameData, FrameMeta, Keypoint, Node, NodeError, Result};

/// 识别到的手势类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Gesture {
    /// 张开手掌
    OpenPalm,
    /// 握拳
    Fist,
    /// 点赞（大拇指朝上）
    ThumbsUp,
    /// OK（拇指与食指成圈）
    Ok,
    /// 指向（仅食指伸出）
    Pointing,
    /// 剪刀手（食指与中指伸出）
    VSign,
    /// 未识别
    Unknown,
}

impl Gesture {
    pub fn name(&self) -> &'static str {
        match self {
            Gesture::OpenPalm => "open_palm",
            Gesture::Fist => "fist",
            Gesture::ThumbsUp => "thumbs_up",
            Gesture::Ok => "ok",
            Gesture::Pointing => "pointing",
            Gesture::VSign => "v_sign",
            Gesture::Unknown => "unknown",
        }
    }
}

/// 手势识别结果。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct GestureResult {
    pub gesture: Gesture,
    pub name: String,
    pub confidence: f32,
}

/// 基于手部关键点的手势识别器（无模型，几何规则分类）。
///
/// 输入 21 个手部关键点（mmpose 布局：0=手腕，1-4=拇指，5-8=食指，
/// 9-12=中指，13-16=无名指，17-20=小指，末位为指尖）。
///
/// 通过各指尖到手腕的距离（归一化）判断手指是否伸直，结合拇指-食指间距
/// 识别 OK，从而分类常见手势。类别集可通过扩展匹配分支自定义。
pub struct GestureRecognizer {
    /// 伸直判定阈值：指尖到手腕距离 / 手部尺度 超过该值视为伸直。
    ext_threshold: f32,
    /// OK 判定：拇指尖到食指尖距离 / 手部尺度 低于该值视为成圈。
    ok_threshold: f32,
}

impl GestureRecognizer {
    pub fn new() -> Self {
        Self {
            ext_threshold: 0.55,
            ok_threshold: 0.30,
        }
    }

    pub fn with_thresholds(mut self, ext: f32, ok: f32) -> Self {
        self.ext_threshold = ext;
        self.ok_threshold = ok;
        self
    }

    /// 对手部关键点分类，返回手势与置信度。
    pub fn classify(&self, keypoints: &[Keypoint]) -> GestureResult {
        // 指尖索引（mmpose 手部布局）
        let tips = [4, 8, 12, 16, 20]; // 拇指/食指/中指/无名指/小指
        let wrist = &keypoints[0];

        // 各指尖到手腕的距离
        let dists: Vec<f32> = tips
            .iter()
            .map(|&t| {
                let kp = &keypoints[t];
                ((kp.x - wrist.x).powi(2) + (kp.y - wrist.y).powi(2)).sqrt()
            })
            .collect();

        let hand_scale = dists.iter().cloned().fold(0.0f32, f32::max).max(1.0);

        // 归一化伸直度
        let ext: Vec<f32> = dists.iter().map(|&d| d / hand_scale).collect();
        let extended: Vec<bool> = ext.iter().map(|&e| e > self.ext_threshold).collect();

        // 拇指-食指指尖距离（用于 OK 判定）
        let thumb_idx = dist(&keypoints[4], &keypoints[8]);
        let thumb_idx_norm = thumb_idx / hand_scale;

        // 分类
        let gesture;
        let confidence;

        if thumb_idx_norm < self.ok_threshold
            && extended[2]
            && extended[3]
            && extended[4]
        {
            // 拇指与食指成圈，其余三指伸直 → OK
            gesture = Gesture::Ok;
            confidence = (1.0 - thumb_idx_norm).min(1.0);
        } else if extended.iter().all(|&e| e) {
            gesture = Gesture::OpenPalm;
            confidence = ext.iter().sum::<f32>() / ext.len() as f32;
        } else if !extended.iter().any(|&e| e) {
            gesture = Gesture::Fist;
            confidence = 1.0 - ext.iter().sum::<f32>() / ext.len() as f32;
        } else if extended[0] && !extended[1] && !extended[2] && !extended[3] && !extended[4] {
            gesture = Gesture::ThumbsUp;
            confidence = ext[0].min(1.0);
        } else if !extended[0] && extended[1] && !extended[2] && !extended[3] && !extended[4] {
            gesture = Gesture::Pointing;
            confidence = ext[1].min(1.0);
        } else if !extended[0] && extended[1] && extended[2] && !extended[3] && !extended[4] {
            gesture = Gesture::VSign;
            confidence = (ext[1].min(ext[2])).min(1.0);
        } else {
            gesture = Gesture::Unknown;
            confidence = 0.0;
        }

        GestureResult {
            gesture,
            name: gesture.name().to_string(),
            confidence: confidence.clamp(0.0, 1.0),
        }
    }
}

impl Default for GestureRecognizer {
    fn default() -> Self {
        Self::new()
    }
}

impl Node for GestureRecognizer {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let keypoints = frame
            .keypoints()
            .ok_or_else(|| NodeError::Process("frame has no keypoints".to_string()))?;

        let result = self.classify(&keypoints);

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
            "gesture".to_string(),
            serde_json::to_value(result).unwrap(),
        );
        Ok(out_frame)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn dist(a: &Keypoint, b: &Keypoint) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}
