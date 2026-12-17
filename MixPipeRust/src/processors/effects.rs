//! 图像增强 Node（纯 CPU，无需模型），对标 MediaPipe 的 Image Processor：
//! Blur / Sharpener / Vignetting / Bloom。
//!
//! 所有算法为纯函数（RGB u8 → RGB u8），可独立测试；Node 封装负责 Frame 进出。

use std::any::Any;

use crate::node::{Frame, FrameData, ImageData, Node, NodeError, PixelFormat, Result};

/// 可分离高斯模糊（RGB，3 通道）。radius ≤ 0 时原样返回。
pub fn gaussian_blur_rgb(pixels: &[u8], w: u32, h: u32, radius: f32) -> Vec<u8> {
    let n = (w * h) as usize;
    if radius <= 0.0 || n == 0 || pixels.len() < n * 3 {
        return pixels.to_vec();
    }
    let r = radius.ceil() as i32;
    let sigma = (radius / 2.0).max(0.1);
    let mut kernel = Vec::with_capacity((2 * r + 1) as usize);
    let mut ksum = 0.0f32;
    for i in -r..=r {
        let g = (-(i * i) as f32 / (2.0 * sigma * sigma)).exp();
        kernel.push(g);
        ksum += g;
    }
    for k in &mut kernel {
        *k /= ksum;
    }

    // 拆为三通道 f32
    let mut ch: Vec<Vec<f32>> = (0..3)
        .map(|c| pixels.iter().skip(c).step_by(3).map(|&v| v as f32).collect())
        .collect();

    // 水平
    for c in 0..3 {
        let src = ch[c].clone();
        for y in 0..h {
            for x in 0..w {
                let mut acc = 0.0f32;
                for i in -r..=r {
                    let xx = (x as i32 + i).clamp(0, w as i32 - 1) as usize;
                    acc += src[(y * w) as usize + xx] * kernel[(i + r) as usize];
                }
                ch[c][(y * w) as usize + x as usize] = acc;
            }
        }
        // 垂直
        let src = ch[c].clone();
        for y in 0..h {
            for x in 0..w {
                let mut acc = 0.0f32;
                for i in -r..=r {
                    let yy = (y as i32 + i).clamp(0, h as i32 - 1) as usize;
                    acc += src[yy * (w as usize) + x as usize] * kernel[(i + r) as usize];
                }
                ch[c][(y * w) as usize + x as usize] = acc;
            }
        }
    }

    let mut out = vec![0u8; n * 3];
    for i in 0..n {
        for c in 0..3 {
            out[i * 3 + c] = ch[c][i].round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// 拉普拉斯锐化（RGB）。核 [0,-a,0, -a,1+4a,-a, 0,-a,0]，amount=1 为标准锐化。
pub fn sharpen_rgb(pixels: &[u8], w: u32, h: u32, amount: f32) -> Vec<u8> {
    let n = (w * h) as usize;
    if n == 0 || pixels.len() < n * 3 {
        return pixels.to_vec();
    }
    let get = |x: i32, y: i32, c: usize| -> f32 {
        let xx = x.clamp(0, w as i32 - 1) as usize;
        let yy = y.clamp(0, h as i32 - 1) as usize;
        pixels[(yy * (w as usize) + xx) * 3 + c] as f32
    };
    let mut out = vec![0u8; n * 3];
    for y in 0..h {
        for x in 0..w {
            let (xi, yi) = (x as i32, y as i32);
            for c in 0..3 {
                let center = get(xi, yi, c);
                let neighbors =
                    get(xi - 1, yi, c) + get(xi + 1, yi, c) + get(xi, yi - 1, c) + get(xi, yi + 1, c);
                let v = center * (1.0 + 4.0 * amount) - amount * neighbors;
                out[((y * w + x) as usize) * 3 + c] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// 暗角（RGB）：按到中心距离的平方衰减。中心不变，越靠边越暗。
pub fn vignette_rgb(pixels: &[u8], w: u32, h: u32, intensity: f32) -> Vec<u8> {
    let n = (w * h) as usize;
    if n == 0 || pixels.len() < n * 3 {
        return pixels.to_vec();
    }
    let cx = (w as f32 - 1.0) / 2.0;
    let cy = (h as f32 - 1.0) / 2.0;
    let rmax = (cx * cx + cy * cy).sqrt().max(1.0);
    let mut out = vec![0u8; n * 3];
    for y in 0..h {
        for x in 0..w {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let r = (dx * dx + dy * dy).sqrt() / rmax;
            let factor = (1.0 - intensity * r * r).clamp(0.0, 1.0);
            let idx = ((y * w + x) as usize) * 3;
            for c in 0..3 {
                out[idx + c] = (pixels[idx + c] as f32 * factor).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// 泛光（RGB）：提取高亮 → 模糊 → 叠加回原图。
pub fn bloom_rgb(
    pixels: &[u8],
    w: u32,
    h: u32,
    threshold: f32,
    radius: f32,
    intensity: f32,
) -> Vec<u8> {
    let n = (w * h) as usize;
    if n == 0 || pixels.len() < n * 3 {
        return pixels.to_vec();
    }
    // 提取高于阈值的部分
    let bright: Vec<u8> = pixels
        .iter()
        .map(|&v| if (v as f32) > threshold { v } else { 0 })
        .collect();
    // 模糊高亮
    let blurred = gaussian_blur_rgb(&bright, w, h, radius);
    // 叠加
    let mut out = vec![0u8; n * 3];
    for i in 0..n * 3 {
        let v = pixels[i] as f32 + blurred[i] as f32 * intensity;
        out[i] = v.round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// 取图像帧的 RGB 数据；非 RGB 图像返回错误。
fn rgb_image(frame: &Frame) -> Result<(Vec<u8>, u32, u32)> {
    match &frame.data {
        FrameData::Image(img) => {
            if img.format != PixelFormat::Rgb {
                return Err(NodeError::UnsupportedFormat(format!("{:?}", img.format)));
            }
            Ok((img.pixels.clone(), img.width, img.height))
        }
        _ => Err(NodeError::UnsupportedMediaType(frame.meta.media_type.clone())),
    }
}

/// 用处理后的像素重建 Frame（保留原 meta）。
fn rebuild(frame: Frame, pixels: Vec<u8>, w: u32, h: u32) -> Frame {
    Frame {
        data: FrameData::Image(ImageData { width: w, height: h, format: PixelFormat::Rgb, pixels }),
        meta: frame.meta.clone(),
    }
}

/// 高斯模糊 Node。
pub struct Blur {
    radius: f32,
}
impl Blur {
    pub fn new(radius: f32) -> Self {
        Self { radius }
    }
}
impl Node for Blur {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let (px, w, h) = rgb_image(&frame)?;
        Ok(rebuild(frame, gaussian_blur_rgb(&px, w, h, self.radius), w, h))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// 锐化 Node。
pub struct Sharpener {
    amount: f32,
}
impl Sharpener {
    pub fn new(amount: f32) -> Self {
        Self { amount }
    }
}
impl Node for Sharpener {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let (px, w, h) = rgb_image(&frame)?;
        Ok(rebuild(frame, sharpen_rgb(&px, w, h, self.amount), w, h))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// 暗角 Node。
pub struct Vignetting {
    intensity: f32,
}
impl Vignetting {
    pub fn new(intensity: f32) -> Self {
        Self { intensity }
    }
}
impl Node for Vignetting {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let (px, w, h) = rgb_image(&frame)?;
        Ok(rebuild(frame, vignette_rgb(&px, w, h, self.intensity), w, h))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// 泛光 Node。
pub struct Bloom {
    threshold: f32,
    radius: f32,
    intensity: f32,
}
impl Bloom {
    pub fn new(threshold: f32, radius: f32, intensity: f32) -> Self {
        Self { threshold, radius, intensity }
    }
}
impl Node for Bloom {
    fn process(&self, frame: Frame) -> Result<Frame> {
        let (px, w, h) = rgb_image(&frame)?;
        Ok(rebuild(frame, bloom_rgb(&px, w, h, self.threshold, self.radius, self.intensity), w, h))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, v: u8) -> Vec<u8> {
        vec![v; (w * h * 3) as usize]
    }

    #[test]
    fn blur_zero_radius_is_identity() {
        let px = vec![10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120];
        assert_eq!(gaussian_blur_rgb(&px, 2, 2, 0.0), px);
    }

    #[test]
    fn blur_keeps_constant_image() {
        let px = solid(4, 4, 128);
        let out = gaussian_blur_rgb(&px, 4, 4, 2.0);
        assert_eq!(out.len(), px.len());
        // 常量图模糊后仍（近似）常量
        for &v in &out {
            assert!((v as i32 - 128).abs() <= 1);
        }
    }

    #[test]
    fn blur_preserves_size() {
        let px = solid(5, 3, 100);
        assert_eq!(gaussian_blur_rgb(&px, 5, 3, 1.5).len(), (5 * 3 * 3) as usize);
    }

    #[test]
    fn sharpen_keeps_constant_image() {
        // 常量图拉普拉斯为 0，锐化后不变
        let px = solid(4, 4, 128);
        let out = sharpen_rgb(&px, 4, 4, 1.0);
        assert_eq!(out, px);
    }

    #[test]
    fn sharpen_increases_edge_contrast() {
        // 左暗右亮的竖直边，边缘像素应被进一步拉开
        let mut px = vec![0u8; 4 * 3 * 3];
        for y in 0..3 {
            for x in 0..4 {
                let v = if x < 2 { 50u8 } else { 200u8 };
                let idx = ((y * 4 + x) as usize) * 3;
                px[idx] = v;
                px[idx + 1] = v;
                px[idx + 2] = v;
            }
        }
        let out = sharpen_rgb(&px, 4, 3, 1.0);
        // x=1（亮区左缘）应更亮，x=2（暗区右缘）应更暗
        let idx_bright_edge = ((0 * 4 + 2) as usize) * 3;
        let idx_dark_edge = ((0 * 4 + 1) as usize) * 3;
        assert!(out[idx_bright_edge] >= 200);
        assert!(out[idx_dark_edge] <= 50);
    }

    #[test]
    fn vignette_center_unchanged_corners_darker() {
        let px = solid(5, 5, 200);
        let out = vignette_rgb(&px, 5, 5, 0.8);
        // 中心 (2,2)：r=0 → factor=1 → 不变
        let center = ((2 * 5 + 2) as usize) * 3;
        assert_eq!(out[center], 200);
        // 角 (0,0) 应更暗
        assert!(out[0] < 200);
    }

    #[test]
    fn vignette_zero_intensity_is_identity() {
        let px = solid(4, 4, 150);
        assert_eq!(vignette_rgb(&px, 4, 4, 0.0), px);
    }

    #[test]
    fn bloom_dark_image_unchanged() {
        // 全部低于阈值 → 无高亮 → 输出不变
        let px = solid(4, 4, 50);
        let out = bloom_rgb(&px, 4, 4, 200.0, 2.0, 1.0);
        assert_eq!(out, px);
    }

    #[test]
    fn bloom_brightens_highlights() {
        let px = solid(4, 4, 255);
        // 全高亮，模糊后仍高亮，叠加后应饱和到 255
        let out = bloom_rgb(&px, 4, 4, 100.0, 1.0, 1.0);
        assert_eq!(out.len(), px.len());
        assert!(out.iter().all(|&v| v == 255));
    }

    #[test]
    fn bloom_preserves_size() {
        let px = solid(6, 4, 100);
        assert_eq!(bloom_rgb(&px, 6, 4, 50.0, 2.0, 0.5).len(), (6 * 4 * 3) as usize);
    }
}
