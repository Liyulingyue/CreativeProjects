//! MixPipeRust 全模型推理耗时 benchmark（CPU）。
//!
//! 对每个模型的 `infer` 预热 1 次后循环计时，输出平均单次耗时（含预处理+推理+后处理）。
//! 用法：cargo run --release --example benchmark
use mixpipe::*;
use std::time::Instant;

const RUNS: u32 = 5;

fn bench<T>(name: &str, mut f: impl FnMut() -> Result<T>) {
    let _ = f(); // 预热
    let start = Instant::now();
    for _ in 0..RUNS {
        let _ = f();
    }
    let elapsed = start.elapsed();
    let avg_ms = elapsed.as_secs_f64() * 1000.0 / RUNS as f64;
    println!("  {:<34} {:>9.2} ms/次", name, avg_ms);
}

fn main() -> anyhow::Result<()> {
    println!("=== MixPipeRust Benchmark ===");
    println!("CPU: Intel Core Ultra 5 125H | 内存 22G | 无 GPU | ort CPU 后端\n");

    let img = image::open("testdata/person1.jpg")?.to_rgb8();
    let (w, h) = img.dimensions();
    let pixels = img.as_raw().to_vec();
    let text = "Barack Obama was born in Hawaii and worked at the White House.";
    println!("图像输入 {}x{} | 文本 {:.30}... | 每模型 {RUNS} 次平均\n", w, h, text);

    // ===== 检测 / 姿态 =====
    println!("[检测 / 姿态]");
    let det = RtmDet::from_pretrained(PretrainedModel::RtmDetTiny)?;
    bench("RtmDetTiny (多类检测)", || det.infer(&pixels, w, h));

    let pose_wb = RtmPose::from_pretrained(PretrainedModel::RtmPoseWholeBody)?;
    bench("RtmPoseWholeBody (133点)", || pose_wb.infer(&pixels, w, h));

    let pose_body = RtmPose::from_pretrained(PretrainedModel::RtmPoseBody)?;
    bench("RtmPoseBody (17点)", || pose_body.infer(&pixels, w, h));

    let pose_face = RtmPose::from_pretrained(PretrainedModel::RtmPoseFace)?;
    bench("RtmPoseFace (68点)", || pose_face.infer(&pixels, w, h));

    let pose_hand = RtmPose::from_pretrained(PretrainedModel::RtmPoseHand)?;
    bench("RtmPoseHand (21点)", || pose_hand.infer(&pixels, w, h));

    // ===== MoveNet =====
    println!("\n[MoveNet]");
    let movenet_variants = [
        ("MoveNet SinglePoseLightning", PretrainedModel::MoveNetSinglePoseLightning, MoveNetVariant::SinglePoseLightning),
        ("MoveNet SinglePoseThunder", PretrainedModel::MoveNetSinglePoseThunder, MoveNetVariant::SinglePoseThunder),
        ("MoveNet MultiPoseLightning", PretrainedModel::MoveNetMultiPoseLightning, MoveNetVariant::MultiPoseLightning),
    ];
    for (name, model_enum, variant) in movenet_variants {
        let p = download_model_blocking(model_enum)?;
        let m = MoveNet::from_file(&p, variant)?;
        bench(name, || m.infer(&pixels, w, h));
    }

    // ===== 人脸 =====
    println!("\n[人脸]");
    let face_fr = MediaPipeFaceDetection::from_pretrained(PretrainedModel::MediaPipeFaceDetectionFullRange)?;
    bench("MediaPipeFaceDetection FullRange", || face_fr.infer(&pixels, w, h));

    let face_sr = MediaPipeFaceDetection::from_pretrained(PretrainedModel::MediaPipeFaceDetectionShortRange)?;
    bench("MediaPipeFaceDetection ShortRange", || face_sr.infer(&pixels, w, h));

    let face_lm = MediaPipeFaceLandmark::from_pretrained(PretrainedModel::MediaPipeFaceLandmark)?;
    bench("MediaPipeFaceLandmark (468点)", || face_lm.infer(&pixels, w, h));

    // ===== 分类 / 分割 / 嵌入 / 风格化 / 动物 =====
    println!("\n[分类 / 分割 / 嵌入 / 风格化 / 动物]");
    let clf = Classifier::from_pretrained(PretrainedModel::MobileNetV3Small)?;
    bench("MobileNetV3Small (分类 1000类)", || clf.infer(&pixels, w, h));

    let seg = Segmenter::from_pretrained(PretrainedModel::U2Net)?;
    bench("U2Net (人像分割)", || seg.infer(&pixels, w, h));

    let emb = Embedder::from_pretrained(PretrainedModel::MobileNetV3Embed)?;
    bench("MobileNetV3Embed (576维)", || emb.infer(&pixels, w, h));

    let clip = ClipEmbedder::from_pretrained(PretrainedModel::ClipViTB32Embed)?;
    bench("ClipViTB32Embed (512维)", || clip.infer(&pixels, w, h));

    let styl = Stylizer::from_pretrained(PretrainedModel::FaceStylizer)?;
    bench("FaceStylizer (AnimeGANv2)", || styl.infer(&pixels, w, h));

    let animal = AnimalLandmarker::from_pretrained(PretrainedModel::AnimalLandmarker)?;
    bench("AnimalLandmarker (17点)", || animal.infer(&pixels, w, h));

    // ===== 文本 =====
    println!("\n[文本]");
    let te = TextEmbedder::from_pretrained(PretrainedModel::TextEmbedderModel)?;
    bench("TextEmbedder (384维)", || te.infer(text));

    let tc = TextClassifier::from_pretrained(PretrainedModel::TextClassifierModel)?;
    bench("TextClassifier (top-1)", || tc.infer(text, 1));

    let tn = TextNer::from_pretrained(PretrainedModel::TextNerModel)?;
    bench("TextNer (NER)", || tn.infer(text));

    // ===== 流水线 =====
    println!("\n[流水线]");
    let pipe = Pipeline::builder()
        .detector_model(PretrainedModel::RtmDetTiny)
        .pose_model(PretrainedModel::RtmPoseWholeBody)
        .build()?;
    bench("Pipeline (检测+WholeBody)", || pipe.run(&pixels, w, h));

    let hand_pipe = HandPipeline::builder()
        .detector_model(PretrainedModel::RtmDetTiny)
        .wholebody_model(PretrainedModel::RtmPoseWholeBody)
        .hand_model(PretrainedModel::RtmPoseHand)
        .build()?;
    bench("HandPipeline (两段式手部)", || hand_pipe.run(&pixels, w, h));

    println!("\n=== 完成 ===");
    Ok(())
}
