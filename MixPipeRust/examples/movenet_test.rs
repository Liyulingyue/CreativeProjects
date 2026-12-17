use anyhow::Context;
use mixpipe::{
    download_model_blocking, model_hub::PretrainedModel, ImageData, MoveNet,
    MoveNetVariant, Node, PixelFormat,
};
use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    println!("=== MoveNet Inference Test ===\n");

    let args: Vec<String> = std::env::args().collect();
    let img_path = args
        .get(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("path/to/image.png"));

    println!("Loading image: {}", img_path.display());
    let img = image::open(&img_path).with_context(|| format!("Failed to open {}", img_path.display()))?;
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    let pixels = rgb.as_raw().to_vec();
    println!("Image size: {}x{}\n", w, h);

    // 覆盖 MoveNet 全部 3 个变体：单姿态 Lightning / Thunder、多姿态 Lightning
    let variants = [
        (PretrainedModel::MoveNetSinglePoseLightning, MoveNetVariant::SinglePoseLightning),
        (PretrainedModel::MoveNetSinglePoseThunder, MoveNetVariant::SinglePoseThunder),
        (PretrainedModel::MoveNetMultiPoseLightning, MoveNetVariant::MultiPoseLightning),
    ];

    for (model_enum, variant) in variants {
        println!("=== MoveNet {:?} ===", variant);
        println!("Downloading model from ModelScope...");
        let model_path = download_model_blocking(model_enum)?;
        let model = MoveNet::from_file(&model_path, variant)?;
        println!("Model initialized!\n");

        let frame = mixpipe::Frame {
            data: mixpipe::FrameData::Image(ImageData {
                pixels: pixels.clone(),
                width: w,
                height: h,
                format: PixelFormat::Rgb,
            }),
            meta: mixpipe::FrameMeta::default(),
        };

        println!("Running inference...");
        let output = model.process(frame)?;
        let keypoints_json = output
            .meta
            .custom
            .get("movenet_keypoints")
            .ok_or_else(|| anyhow::anyhow!("No keypoints found"))?;
        let keypoints: Vec<Vec<mixpipe::Keypoint>> =
            serde_json::from_value(keypoints_json.clone())?;
        println!("Detected {} person(s)\n", keypoints.len());

        let mut output_img = img.to_rgb8();
        model.draw(&mut output_img, &keypoints);
        let out_name = format!("movenet_{:?}_output.jpg", variant);
        output_img.save(&out_name)?;
        println!("Visualization saved to: {}\n", out_name);
    }

    Ok(())
}
