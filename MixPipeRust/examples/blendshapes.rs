//! 人脸 blendshape 识别 e2e。
//!
//! 用法：cargo run --release --example blendshapes -- <人脸裁剪图路径>
use mixpipe::{FaceBlendshapes, PretrainedModel};

fn main() -> anyhow::Result<()> {
    println!("=== MixPipeRust: Face Blendshapes (ARKit 51) ===\n");

    let img_path = std::env::args()
        .nth(1)
        .expect("用法: cargo run --example blendshapes -- <人脸图路径>");
    let img = image::open(&img_path)?.to_rgb8();
    let (w, h) = img.dimensions();
    let pixels = img.as_raw().to_vec();
    println!("图像尺寸: {}x{}\n", w, h);

    let bs = FaceBlendshapes::from_pretrained(PretrainedModel::FaceBlendshapesModel)?;
    let result = bs.infer(&pixels, w, h)?;

    println!("识别到 {} 个 blendshape，{} 个 Action Unit", result.blendshapes.len(), result.aus.len());
    // 打印值最大的 5 个 blendshape
    let mut sorted: Vec<_> = result.blendshapes.iter().collect();
    sorted.sort_by(|a, b| b.value.partial_cmp(&a.value).unwrap());
    println!("\nTop-5 blendshape:");
    for item in sorted.iter().take(5) {
        println!("  {}: {:.3}", item.name, item.value);
    }
    println!("\nBlendshape 识别完成。");
    Ok(())
}
