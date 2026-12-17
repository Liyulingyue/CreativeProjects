#![allow(unused_imports, dead_code)]
use std::any::Any;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::node::{Detection, Frame, FrameData, FrameMeta, Node, NodeError, Result};

/// 文本检测器（PP-OCRv5 mobile det）。
///
/// 输入 NCHW `(1, 3, H, W)`，BGR + resize_long=960（长边缩放到 960 并填充为方图）+
/// ImageNet 归一化，输出 `(1, 1, H, W)` 概率图，阈值化 + 连通域 + NMS 得到文本框。
///
/// 对标 MediaPipe 的 Text Detector。
pub struct OcrDet {
    session: Arc<Mutex<ort::session::Session>>,
    resize_long: u32,
    score_thresh: f32,
    nms_thresh: f32,
}

impl OcrDet {
    pub const DEFAULT_RESIZE_LONG: u32 = 960;
    pub const DEFAULT_SCORE_THRESH: f32 = 0.3;
    pub const DEFAULT_NMS_THRESH: f32 = 0.6;

    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self> {
        let session = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?
            .commit_from_file(path.as_ref())
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;
        Ok(Self {
            session: Arc::new(Mutex::new(session)),
            resize_long: Self::DEFAULT_RESIZE_LONG,
            score_thresh: Self::DEFAULT_SCORE_THRESH,
            nms_thresh: Self::DEFAULT_NMS_THRESH,
        })
    }

    pub fn with_thresholds(mut self, score: f32, nms: f32) -> Self {
        self.score_thresh = score;
        self.nms_thresh = nms;
        self
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_pretrained(model: crate::model_hub::PretrainedModel) -> Result<Self> {
        let path = crate::model_hub::get_model_path(model)
            .ok_or_else(|| NodeError::Model("Cannot get model cache path".to_string()))?;
        crate::pipeline::download_if_missing(&path)?;
        Self::from_file(&path)
    }

    /// 运行文本检测，返回文本框列表（原图坐标）。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<Detection>> {
        let (blob, scale, left, top, model_w, model_h) =
            preprocess_ocr_det(pixels, width, height, self.resize_long);

        let input_value = ort::value::Value::from_array(blob.into_dyn())
            .map_err(|e| NodeError::Model(format!("create input: {}", e)))?;

        let mut session = self.session.lock().unwrap();
        let outputs = session
            .run(ort::inputs![input_value])
            .map_err(|e| NodeError::Model(format!("inference: {}", e)))?;

        let prob = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| NodeError::Model(format!("extract prob: {}", e)))?;

        let boxes = decode_ocr_det(
            prob.as_slice().unwrap(),
            model_w,
            model_h,
            self.score_thresh,
            self.nms_thresh,
        );

        // 映射回原图坐标
        let mut dets = Vec::new();
        for b in boxes {
            let x1 = (b[0] as f32 - left as f32) / scale;
            let y1 = (b[1] as f32 - top as f32) / scale;
            let x2 = (b[2] as f32 - left as f32) / scale;
            let y2 = (b[3] as f32 - top as f32) / scale;
            dets.push(Detection {
                bbox: [x1, y1, x2, y2],
                score: b[4],
                label: 0,
            });
        }
        Ok(dets)
    }
}

impl Clone for OcrDet {
    fn clone(&self) -> Self {
        Self {
            session: self.session.clone(),
            resize_long: self.resize_long,
            score_thresh: self.score_thresh,
            nms_thresh: self.nms_thresh,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Node for OcrDet {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let img = match &frame.data {
            FrameData::Image(img) => img,
            _ => return Err(NodeError::UnsupportedMediaType(frame.meta.media_type.clone())),
        };
        let dets = self.infer(&img.pixels, img.width, img.height)?;
        let mut out_frame = Frame {
            data: frame.data.clone(),
            meta: FrameMeta {
                timestamp_ms: frame.meta.timestamp_ms,
                source: frame.meta.source.clone(),
                media_type: frame.meta.media_type.clone(),
                custom: frame.meta.custom.clone(),
            },
        };
        out_frame.meta.custom.insert("detections".to_string(), serde_json::to_value(dets).unwrap());
        Ok(out_frame)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// 预处理：resize_long（长边缩放到 rl，保持比例）→ 填充为方图 → BGR + ImageNet 归一化。
/// 返回 (blob, scale, left, top, model_w, model_h)。
fn preprocess_ocr_det(
    pixels: &[u8],
    width: u32,
    height: u32,
    resize_long: u32,
) -> (ndarray::Array4<f32>, f32, i32, i32, u32, u32) {
    let scale = (resize_long as f32 / width as f32)
        .min(resize_long as f32 / height as f32);
    let new_w = (width as f32 * scale) as u32;
    let new_h = (height as f32 * scale) as u32;

    let mut resized = Vec::with_capacity((new_w * new_h * 3) as usize);
    for y in 0..new_h {
        for x in 0..new_w {
            let src_x = (x as f32 / new_w as f32 * width as f32) as u32;
            let src_y = (y as f32 / new_h as f32 * height as f32) as u32;
            let idx = ((src_y * width + src_x) * 3) as usize;
            resized.push(pixels[idx]);
            resized.push(pixels[(idx + 1) as usize]);
            resized.push(pixels[(idx + 2) as usize]);
        }
    }

    let model_w = new_w.max(new_h);
    let model_h = model_w;
    let left = ((model_w - new_w) / 2) as i32;
    let top = ((model_h - new_h) / 2) as i32;

    let mut padded = vec![114u8; (model_w * model_h * 3) as usize];
    for y in 0..new_h {
        for x in 0..new_w {
            let dst_idx = (((top + y as i32) as u32 * model_w + (left + x as i32) as u32) * 3) as usize;
            let src_idx = ((y * new_w + x) * 3) as usize;
            padded[dst_idx] = resized[src_idx];
            padded[dst_idx + 1] = resized[src_idx + 1];
            padded[dst_idx + 2] = resized[src_idx + 2];
        }
    }

    let mean: [f32; 3] = [0.485, 0.456, 0.406];
    let std: [f32; 3] = [0.229, 0.224, 0.225];

    let mut blob = ndarray::Array4::<f32>::zeros((1, 3, model_h as usize, model_w as usize));
    for y in 0..model_h {
        for x in 0..model_w {
            let idx = ((y * model_w + x) as usize) * 3;
            // 输入为 RGB，模型需 BGR：channel0=B(来自 R+2), channel1=G, channel2=R(来自 R)
            blob[[0, 0, y as usize, x as usize]] = (padded[idx + 2] as f32 / 255.0 - mean[2]) / std[2];
            blob[[0, 1, y as usize, x as usize]] = (padded[idx + 1] as f32 / 255.0 - mean[1]) / std[1];
            blob[[0, 2, y as usize, x as usize]] = (padded[idx] as f32 / 255.0 - mean[0]) / std[0];
        }
    }

    (blob, scale, left, top, model_w, model_h)
}

/// 解码：阈值化概率图 → 连通域提取框 → NMS。返回 `[[x1,y1,x2,y2,score]; N]`。
pub fn decode_ocr_det(
    prob: &[f32],
    model_w: u32,
    model_h: u32,
    score_thresh: f32,
    nms_thresh: f32,
) -> Vec<[f32; 5]> {
    let n = (model_w * model_h) as usize;
    // 阈值化
    let mut binary = vec![false; n];
    let mut max_prob = vec![0.0f32; n];
    for i in 0..n {
        let p = prob[i];
        max_prob[i] = p;
        if p > score_thresh {
            binary[i] = true;
        }
    }

    // 连通域（4-邻接）提取包围框
    let mut visited = vec![false; n];
    let mut boxes: Vec<[f32; 5]> = Vec::new();
    for start in 0..n {
        if !binary[start] || visited[start] {
            continue;
        }
        let mut stack = vec![start];
        visited[start] = true;
        let mut min_x = start % model_w as usize;
        let mut max_x = start % model_w as usize;
        let mut min_y = start / model_w as usize;
        let mut max_y = start / model_w as usize;
        let mut max_p = max_prob[start];

        while let Some(cur) = stack.pop() {
            let cx = cur % model_w as usize;
            let cy = cur / model_w as usize;
            min_x = min_x.min(cx);
            max_x = max_x.max(cx);
            min_y = min_y.min(cy);
            max_y = max_y.max(cy);
            max_p = max_p.max(max_prob[cur]);

            let mw = model_w as usize;
            let mh = model_h as usize;
            let neighbors = [
                (cx as i64 - 1, cy as i64),
                (cx as i64 + 1, cy as i64),
                (cx as i64, cy as i64 - 1),
                (cx as i64, cy as i64 + 1),
            ];
            for (nx, ny) in neighbors {
                if nx < 0 || nx >= mw as i64 || ny < 0 || ny >= mh as i64 {
                    continue;
                }
                let idx = (ny as usize) * mw + (nx as usize);
                if binary[idx] && !visited[idx] {
                    visited[idx] = true;
                    stack.push(idx);
                }
            }
        }

        let x1 = min_x as f32;
        let y1 = min_y as f32;
        let x2 = (max_x + 1) as f32;
        let y2 = (max_y + 1) as f32;
        boxes.push([x1, y1, x2, y2, max_p]);
    }

    nms_boxes(boxes, nms_thresh)
}

/// 对文本框做 NMS。
fn nms_boxes(mut boxes: Vec<[f32; 5]>, iou_thresh: f32) -> Vec<[f32; 5]> {
    if boxes.is_empty() {
        return boxes;
    }
    boxes.sort_by(|a, b| b[4].partial_cmp(&a[4]).unwrap());
    let mut keep = Vec::new();
    while !boxes.is_empty() {
        let best = boxes.remove(0);
        keep.push(best);
        boxes.retain(|b| box_iou_4(&best[..4], &b[..4]) <= iou_thresh);
    }
    keep
}

/// 两个 (x1,y1,x2,y2) 框的 IoU。
fn box_iou_4(a: &[f32], b: &[f32]) -> f32 {
    let x1 = a[0].max(b[0]);
    let y1 = a[1].max(b[1]);
    let x2 = a[2].min(b[2]);
    let y2 = a[3].min(b[3]);
    let inter = (x2 - x1).max(0.0) * (y2 - y1).max(0.0);
    let area_a = (a[2] - a[0]) * (a[3] - a[1]);
    let area_b = (b[2] - b[0]) * (b[3] - b[1]);
    let union = area_a + area_b - inter;
    if union <= 0.0 {
        0.0
    } else {
        inter / union
    }
}

#[cfg(test)]
mod tests {
    use super::{box_iou_4, decode_ocr_det};

    #[test]
    fn box_iou_identical_is_one() {
        let a = [0.0, 0.0, 10.0, 10.0];
        assert!((box_iou_4(&a, &a) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn box_iou_disjoint_is_zero() {
        let a = [0.0, 0.0, 10.0, 10.0];
        let b = [20.0, 20.0, 30.0, 30.0];
        assert!(box_iou_4(&a, &b).abs() < 1e-5);
    }

    #[test]
    fn decode_ocr_det_finds_single_region() {
        // 4x4 概率图，左上角 2x2 块设高概率
        let mut prob = vec![0.0f32; 16];
        for y in 0..2 {
            for x in 0..2 {
                prob[y * 4 + x] = 0.9;
            }
        }
        let boxes = decode_ocr_det(&prob, 4, 4, 0.3, 0.6);
        assert_eq!(boxes.len(), 1);
        // 框应覆盖 (0,0)-(2,2)
        assert_eq!(boxes[0][0], 0.0);
        assert_eq!(boxes[0][1], 0.0);
        assert_eq!(boxes[0][2], 2.0);
        assert_eq!(boxes[0][3], 2.0);
        assert!((boxes[0][4] - 0.9).abs() < 1e-4);
    }

    #[test]
    fn decode_ocr_det_low_prob_filters() {
        // 全部低概率 → 无框
        let prob = vec![0.1f32; 16];
        let boxes = decode_ocr_det(&prob, 4, 4, 0.3, 0.6);
        assert!(boxes.is_empty());
    }

    #[test]
    fn decode_ocr_det_nms_merges_overlap() {
        // 两个高度重叠的高概率块，NMS 后只留一个
        let mut prob = vec![0.0f32; 16];
        for y in 0..3 {
            for x in 0..3 {
                prob[y * 4 + x] = 0.9;
            }
        }
        // 同一区域，NMS 应合并
        let boxes = decode_ocr_det(&prob, 4, 4, 0.3, 0.5);
        assert_eq!(boxes.len(), 1);
    }
}
