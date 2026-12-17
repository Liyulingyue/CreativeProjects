use anyhow::Context;
use mixpipe::{GestureRecognizer, HandPipeline, PretrainedModel, Visualizer};

/// 手势识别示例：两段式 Hand 流水线输出手部关键点，再用几何分类器识别手势。
///
/// 用法：cargo run --example gesture_test -- <图片路径>
fn main() -> anyhow::Result<()> {
    println!("=== Gesture Recognizer（两段式 Hand + 几何分类）===\n");

    let args: Vec<String> = std::env::args().collect();
    let img_path = args
        .get(1)
        .context("用法: cargo run --example gesture_test -- <图片路径>")?;

    let pipeline = HandPipeline::builder()
        .detector_model(PretrainedModel::RtmDetTiny)
        .wholebody_model(PretrainedModel::RtmPoseWholeBody)
        .hand_model(PretrainedModel::RtmPoseHand)
        .build()?;
    let gesture = GestureRecognizer::new();
    println!("流水线构建成功\n");

    let img = image::open(img_path)
        .with_context(|| format!("无法打开图片: {}", img_path))?;
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    let pixels = rgb.into_raw();

    println!("在 {}x{} 图像上运行两段式 Hand 流水线...", w, h);
    let hands = pipeline.run(&pixels, w, h)?;
    println!("检测到 {} 只手\n", hands.len());

    let mut out = image::open(img_path)?.to_rgb8();
    let viz = Visualizer::hand21();
    for (i, hand) in hands.iter().enumerate() {
        let result = gesture.classify(&hand.keypoints);
        println!(
            "  手 {}: 手势={}  置信度={:.3}  关键点={}  bbox=[{:.0},{:.0},{:.0},{:.0}]",
            i,
            result.name,
            result.confidence,
            hand.keypoints.len(),
            hand.bbox[0], hand.bbox[1], hand.bbox[2], hand.bbox[3]
        );
        viz.draw_person(&mut out, hand);
    }

    out.save("gesture_output.jpg")
        .context("保存可视化失败")?;
    println!("\n可视化已保存到: gesture_output.jpg");
    Ok(())
}
