use anyhow::Context;
use image::{Rgba, RgbaImage};
use mixpipe::{PretrainedModel, Segmenter};

/// 人像分割示例：U2Net 输出前景掩码，生成透明背景 PNG。
///
/// 用法：cargo run --example segmenter_test -- <图片路径>
fn main() -> anyhow::Result<()> {
    println!("=== Segmenter (U2Net 人像分割) ===\n");

    let args: Vec<String> = std::env::args().collect();
    let img_path = args
        .get(1)
        .context("用法: cargo run --example segmenter_test -- <图片路径>")?;

    let segmenter = Segmenter::from_pretrained(PretrainedModel::U2Net)?;
    println!("分割器加载成功\n");

    let img = image::open(img_path)
        .with_context(|| format!("无法打开图片: {}", img_path))?;
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    let pixels = rgb.as_raw().to_vec();

    println!("在 {}x{} 图像上分割...", w, h);
    let mask = segmenter.infer(&pixels, w, h)?;

    // 前景占比
    let ratio: f32 = mask.iter().sum::<f32>() / mask.len() as f32;
    println!("前景占比: {:.2}%\n", ratio * 100.0);

    // 用掩码作为 alpha，生成透明背景 RGBA
    let mut out = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 3) as usize;
            let m = mask[(y * w + x) as usize].clamp(0.0, 1.0);
            let alpha = (m * 255.0) as u8;
            out.put_pixel(
                x,
                y,
                Rgba([
                    pixels[idx],
                    pixels[idx + 1],
                    pixels[idx + 2],
                    alpha,
                ]),
            );
        }
    }

    out.save("segment_output.png")
        .context("保存可视化失败")?;
    println!("透明背景结果已保存到: segment_output.png");
    Ok(())
}
