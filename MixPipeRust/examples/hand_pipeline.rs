use anyhow::Context;
use mixpipe::{HandPipeline, PretrainedModel, Visualizer};

/// Hand 流水线示例：两段式 WholeBody → Hand 精修。
///
/// 第一段：RTMDet 检测人 → 裁剪人体 → RTMPose-WholeBody(133) 定位手部；
/// 第二段：按手部关键点算手的 bbox → 裁剪每只手 → RTMPose-Hand(21) 精修 → 两级坐标回映。
///
/// 用法：cargo run --example hand_pipeline -- <图片路径>
fn main() -> anyhow::Result<()> {
    println!("=== Hand Pipeline（两段式: RtmDet + WholeBody + Hand）===\n");

    let args: Vec<String> = std::env::args().collect();
    let img_path = args
        .get(1)
        .context("用法: cargo run --example hand_pipeline -- <图片路径>")?;

    let pipeline = HandPipeline::builder()
        .detector_model(PretrainedModel::RtmDetTiny)
        .wholebody_model(PretrainedModel::RtmPoseWholeBody)
        .hand_model(PretrainedModel::RtmPoseHand)
        .build()?;

    println!("Pipeline 构建成功（两段式）\n");

    let img = image::open(img_path)
        .with_context(|| format!("无法打开图片: {}", img_path))?;
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    let pixels = rgb.into_raw();

    println!("在 {}x{} 图像上运行...", w, h);
    let hands = pipeline.run(&pixels, w, h)?;

    println!("\n检测到 {} 只手:\n", hands.len());
    let mut out = image::open(img_path)?.to_rgb8();
    let viz = Visualizer::hand21();
    for (i, hand) in hands.iter().enumerate() {
        println!(
            "  手 {}: bbox=[{:.0}, {:.0}, {:.0}, {:.0}]  关键点 {} 个",
            i,
            hand.bbox[0], hand.bbox[1], hand.bbox[2], hand.bbox[3],
            hand.keypoints.len()
        );
        for (j, kp) in hand.keypoints.iter().take(5).enumerate() {
            println!("    [{}] ({:.1}, {:.1}) conf={:.3}", j, kp.x, kp.y, kp.confidence);
        }
        viz.draw_person(&mut out, hand);
    }

    out.save("hand_output.jpg")
        .context("保存可视化失败")?;
    println!("\n可视化已保存到: hand_output.jpg");
    Ok(())
}
