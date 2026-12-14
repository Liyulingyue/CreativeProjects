use anyhow::Context;
use mixpipe::{Embedder, PretrainedModel};

/// 图像嵌入示例：嵌入两张图并计算余弦相似度。
///
/// 用法：cargo run --example embedder_test -- <图片1> <图片2>
fn main() -> anyhow::Result<()> {
    println!("=== Image Embedder (MobileNetV3 576 维嵌入) ===\n");

    let args: Vec<String> = std::env::args().collect();
    let img1 = args
        .get(1)
        .context("用法: cargo run --example embedder_test -- <图片1> <图片2>")?;
    let img2 = args
        .get(2)
        .context("需要第二张图片路径")?;

    let embedder = Embedder::from_pretrained(PretrainedModel::MobileNetV3Embed)?;
    println!("嵌入器加载成功（576 维）\n");

    let load = |p: &str| -> anyhow::Result<(Vec<u8>, u32, u32)> {
        let img = image::open(p).with_context(|| format!("无法打开图片: {}", p))?;
        let rgb = img.to_rgb8();
        let (w, h) = rgb.dimensions();
        Ok((rgb.into_raw(), w, h))
    };

    let (p1, w1, h1) = load(img1)?;
    let (p2, w2, h2) = load(img2)?;

    println!("嵌入图片1 ({}x{})...", w1, h1);
    let e1 = embedder.infer(&p1, w1, h1)?;
    println!("嵌入图片2 ({}x{})...", w2, h2);
    let e2 = embedder.infer(&p2, w2, h2)?;

    println!("\n嵌入维度: {}", e1.len());
    let sim = Embedder::cosine_similarity(&e1, &e2);
    println!("余弦相似度: {:.4}", sim);

    Ok(())
}
