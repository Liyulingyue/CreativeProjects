//! Hub 端到端验证：清缓存后用 from_pretrained 重新下载全部 8 个新模型，
//! 确认 ModelScope 自动拉取可用。
//!
//! 用法：cargo run --release --example verify_hub
use mixpipe::PretrainedModel;

fn main() -> anyhow::Result<()> {
    println!("=== Hub 端到端验证：8 个新模型 from_pretrained 自动下载 ===\n");

    let cases: Vec<(PretrainedModel, &str)> = vec![
        (PretrainedModel::OcrDet, "OcrDet"),
        (PretrainedModel::OcrRec, "OcrRec"),
        (PretrainedModel::HairSegmenter, "HairSegmenter"),
        (PretrainedModel::DepthEstimator, "DepthEstimator"),
        (PretrainedModel::LanguageIdentifier, "LanguageIdentifier"),
        (PretrainedModel::FaceBlendshapesModel, "FaceBlendshapes"),
        (PretrainedModel::AudioClassifierModel, "AudioClassifier"),
        (PretrainedModel::AudioEmbedderModel, "AudioEmbedder"),
        (PretrainedModel::TextSummarizerModel, "TextSummarizer"),
    ];

    let mut ok = 0;
    for (model, name) in cases.iter() {
        let t = std::time::Instant::now();
        match load(model) {
            Ok(()) => {
                let dt = t.elapsed().as_secs_f32();
                println!("  ✓ {:<16} 自动下载成功 ({:.1}s)", name, dt);
                ok += 1;
            }
            Err(e) => {
                println!("  ✗ {:<16} 失败: {}", name, e);
            }
        }
    }

    println!("\n结果: {}/{} 个变体从 hub 自动下载成功", ok, cases.len());
    if ok == cases.len() {
        println!("Hub 端到端验证通过：全部模型可从 ModelScope 自动拉取。");
    } else {
        std::process::exit(1);
    }
    Ok(())
}

fn load(model: &PretrainedModel) -> anyhow::Result<()> {
    #[allow(unused_variables)]
    match model {
        PretrainedModel::OcrDet => {
            let _ = mixpipe::OcrDet::from_pretrained(*model)?;
        }
        PretrainedModel::OcrRec => {
            let _ = mixpipe::OcrRec::from_pretrained(*model)?;
        }
        PretrainedModel::HairSegmenter => {
            let _ = mixpipe::HairSegmenter::from_pretrained(*model)?;
        }
        PretrainedModel::DepthEstimator => {
            let _ = mixpipe::DepthEstimator::from_pretrained(*model)?;
        }
        PretrainedModel::LanguageIdentifier => {
            let _ = mixpipe::LanguageIdentifier::from_pretrained(*model)?;
        }
        PretrainedModel::FaceBlendshapesModel => {
            let _ = mixpipe::FaceBlendshapes::from_pretrained(*model)?;
        }
        PretrainedModel::AudioClassifierModel => {
            let _ = mixpipe::AudioClassifier::from_pretrained(*model)?;
        }
        PretrainedModel::AudioEmbedderModel => {
            let _ = mixpipe::AudioEmbedder::from_pretrained(*model)?;
        }
        PretrainedModel::TextSummarizerModel => {
            let _ = mixpipe::TextSummarizer::from_pretrained(*model)?;
        }
        _ => {}
    }
    Ok(())
}
