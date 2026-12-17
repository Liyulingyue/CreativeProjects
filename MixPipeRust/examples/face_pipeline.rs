use anyhow::Context;
use mixpipe::{Pipeline, PretrainedModel, Visualizer};

/// Face 流水线示例：MediaPipeFaceDetection 检测人脸 → 裁剪 → RTMPose-Face(68) 关键点。
///
/// 用法：cargo run --example face_pipeline -- <图片路径>
fn main() -> anyhow::Result<()> {
    println!("=== Face Pipeline (人脸检测 + RTMPose-Face) ===\n");

    let args: Vec<String> = std::env::args().collect();
    let img_path = args
        .get(1)
        .context("用法: cargo run --example face_pipeline -- <图片路径>")?;

    // 指定 Face 姿态模型，Pipeline 会自动选用 MediaPipeFaceDetection 作为检测器
    // （RTMPose-Face 期望紧贴人脸的裁剪，不能用人体检测器）。
    let pipeline = Pipeline::builder()
        .pose_model(PretrainedModel::RtmPoseFace)
        .build()?;

    println!("Pipeline 构建成功（检测器: MediaPipeFaceDetection，姿态: RTMPose-Face）\n");

    let img = image::open(img_path)
        .with_context(|| format!("无法打开图片: {}", img_path))?;
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    let pixels = rgb.into_raw();

    println!("在 {}x{} 图像上运行...", w, h);
    let faces = pipeline.run(&pixels, w, h)?;

    println!("\n检测到 {} 张人脸:\n", faces.len());
    let mut out = image::open(img_path)?.to_rgb8();
    let viz = Visualizer::face68();
    for (i, face) in faces.iter().enumerate() {
        println!(
            "  人脸 {}: bbox=[{:.0}, {:.0}, {:.0}, {:.0}]  关键点 {} 个",
            i,
            face.bbox[0], face.bbox[1], face.bbox[2], face.bbox[3],
            face.keypoints.len()
        );
        for (j, kp) in face.keypoints.iter().take(5).enumerate() {
            println!("    [{}] ({:.1}, {:.1}) conf={:.3}", j, kp.x, kp.y, kp.confidence);
        }
        viz.draw_person(&mut out, face);
    }

    out.save("face_output.jpg")
        .context("保存可视化失败")?;
    println!("\n可视化已保存到: face_output.jpg");
    Ok(())
}
