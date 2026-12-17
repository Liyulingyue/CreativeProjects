use anyhow::Context;
use mixpipe::{AnimalLandmarker, PretrainedModel, Visualizer};

/// 动物关键点示例：RTMPose-Animal-AP10K（17 关键点，对标 MediaPipe Animal Landmarker）。
///
/// 用法：cargo run --example animal_landmarker_test -- <动物图片路径>
fn main() -> anyhow::Result<()> {
    println!("=== Animal Landmarker (RTMPose-Animal, 17 关键点) ===\n");

    let args: Vec<String> = std::env::args().collect();
    let img_path = args
        .get(1)
        .context("用法: cargo run --example animal_landmarker_test -- <动物图片路径>")?;

    let landmarker = AnimalLandmarker::from_pretrained(PretrainedModel::AnimalLandmarker)?;
    println!("动物关键点检测器加载成功\n");

    let img = image::open(img_path)
        .with_context(|| format!("无法打开图片: {}", img_path))?;
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    let pixels = rgb.into_raw();

    println!("在 {}x{} 图像上检测动物关键点...", w, h);
    let keypoints = landmarker.infer(&pixels, w, h)?;

    println!("\n检测到 {} 个动物关键点:", keypoints.len());
    for (i, kp) in keypoints.iter().enumerate() {
        println!("  [{}] ({:.1}, {:.1}) conf={:.3}", i, kp.x, kp.y, kp.confidence);
    }

    // 可视化：绘制关键点（不画骨架，因动物骨架不同于 COCO）
    let mut out = image::open(img_path)?.to_rgb8();
    let viz = Visualizer::coco17();
    viz.draw_keypoints(&mut out, &keypoints, 3);
    out.save("animal_output.png")
        .context("保存可视化失败")?;
    println!("\n可视化已保存到: animal_output.png");

    Ok(())
}
