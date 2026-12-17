use anyhow::Context;
use mixpipe::{Classifier, PretrainedModel};

/// 图像分类示例：MobileNetV3Small (ImageNet 1000 类)，输出 top-5。
///
/// 用法：cargo run --example classifier_test -- <图片路径>
fn main() -> anyhow::Result<()> {
    println!("=== Image Classifier (MobileNetV3Small) ===\n");

    let args: Vec<String> = std::env::args().collect();
    let img_path = args
        .get(1)
        .context("用法: cargo run --example classifier_test -- <图片路径>")?;

    let classifier = Classifier::from_pretrained(PretrainedModel::MobileNetV3Small)?;
    println!("分类器加载成功（1000 类）\n");

    let img = image::open(img_path)
        .with_context(|| format!("无法打开图片: {}", img_path))?;
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    let pixels = rgb.into_raw();

    println!("在 {}x{} 图像上分类（top-5）...", w, h);
    let results = classifier.infer_top_k(&pixels, w, h, 5)?;

    println!("\nTop-5 分类结果:");
    for (i, c) in results.iter().enumerate() {
        println!(
            "  {}. [{}] {}  置信度={:.4}",
            i + 1, c.index, c.label, c.score
        );
    }

    Ok(())
}
