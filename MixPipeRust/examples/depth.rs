//! 深度估计 e2e。
//!
//! 用法：cargo run --release --example depth -- <图片路径>
use mixpipe::{DepthEstimator, PretrainedModel};

fn main() -> anyhow::Result<()> {
    println!("=== MixPipeRust: Depth Estimation (MiDaS) ===\n");

    let img_path = std::env::args().nth(1).expect("用法: cargo run --example depth -- <图片路径>");
    let img = image::open(&img_path)?.to_rgb8();
    let (w, h) = img.dimensions();
    let pixels = img.as_raw().to_vec();
    println!("图像尺寸: {}x{}\n", w, h);

    let depth = DepthEstimator::from_pretrained(PretrainedModel::DepthEstimator)?;
    let map = depth.infer(&pixels, w, h)?;

    let n = map.len();
    let (min, max, mean) = map.iter().fold((f32::INFINITY, f32::NEG_INFINITY, 0.0), |(mn, mx, s), &v| {
        (mn.min(v), mx.max(v), s + v)
    });
    let mean = mean / n as f32;
    println!("深度图: {} 像素, min={:.3}, max={:.3}, mean={:.3}", n, min, max, mean);
    println!("深度估计完成（值越大越远）。");
    Ok(())
}
