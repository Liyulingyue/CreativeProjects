use anyhow::Context;
use mixpipe::{PretrainedModel, Stylizer};

/// 人脸风格化示例：AnimeGANv2（照片 → 动漫风格）。
///
/// 用法：cargo run --example stylizer_test -- <图片路径>
fn main() -> anyhow::Result<()> {
    println!("=== Face Stylizer (AnimeGANv2) ===\n");

    let args: Vec<String> = std::env::args().collect();
    let img_path = args
        .get(1)
        .context("用法: cargo run --example stylizer_test -- <图片路径>")?;

    let stylizer = Stylizer::from_pretrained(PretrainedModel::FaceStylizer)?;
    println!("风格化器加载成功\n");

    let img = image::open(img_path)
        .with_context(|| format!("无法打开图片: {}", img_path))?;
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    let pixels = rgb.into_raw();

    println!("在 {}x{} 图像上风格化...", w, h);
    let (stylized, sw, sh) = stylizer.infer(&pixels, w, h)?;

    let out = image::RgbImage::from_raw(sw, sh, stylized)
        .context("构造风格化图像失败")?;
    out.save("stylizer_output.png")
        .context("保存可视化失败")?;
    println!("风格化结果已保存到: stylizer_output.png ({}x{})", sw, sh);

    Ok(())
}
