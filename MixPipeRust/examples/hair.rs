//! 头发分割 e2e。
//!
//! 用法：cargo run --release --example hair -- <图片路径>
//! 注：头发类别索引因数据集而异，默认 14；如结果不准可用 .with_hair_class(idx, thresh) 调整。
use mixpipe::{HairSegmenter, PretrainedModel};

fn main() -> anyhow::Result<()> {
    println!("=== MixPipeRust: Hair Segmentation (SegFormer) ===\n");

    let img_path = std::env::args().nth(1).expect("用法: cargo run --example hair -- <图片路径>");
    let img = image::open(&img_path)?.to_rgb8();
    let (w, h) = img.dimensions();
    let pixels = img.as_raw().to_vec();
    println!("图像尺寸: {}x{}\n", w, h);

    let hair = HairSegmenter::from_pretrained(PretrainedModel::HairSegmenter)?;
    let mask = hair.infer(&pixels, w, h)?;

    let n = mask.len();
    let hair_count = mask.iter().filter(|&&v| v > 0.5).count();
    let ratio = hair_count as f32 / n as f32;
    println!("头发掩码: {} 像素, 头发占比: {:.1}%", n, ratio * 100.0);
    println!("头发分割完成（类别索引 {}，阈值 0.5）。", HairSegmenter::DEFAULT_HAIR_CLASS);
    Ok(())
}
