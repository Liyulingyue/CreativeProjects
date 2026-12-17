//! 音频模态 e2e：分类 + 嵌入。
//!
//! 用法：cargo run --release --example audio -- <音频文件路径>
//! 输入音频需为 16kHz 单声道 PCM（原始 f32 波形，范围 [-1,1]）。
use mixpipe::{AudioClassifier, AudioEmbedder, PretrainedModel};

fn main() -> anyhow::Result<()> {
    println!("=== MixPipeRust: Audio (YAMNet 分类 + 嵌入) ===\n");

    let path = std::env::args()
        .nth(1)
        .expect("用法: cargo run --example audio -- <音频文件路径>");

    // 读取音频为 f32 波形（16kHz 单声道）
    let raw = std::fs::read(&path)?;
    let samples: Vec<f32> = raw
        .chunks_exact(4)
        .map(|c| {
            let v = i32::from_le_bytes([c[0], c[1], c[2], c[3]]);
            v as f32 / i32::MAX as f32
        })
        .collect();
    let sample_rate = 16000u32;
    println!("音频: {} 样本, {} 样本/秒, 时长 {:.2}s\n",
        samples.len(), sample_rate, samples.len() as f32 / sample_rate as f32);

    if samples.is_empty() {
        anyhow::bail!("音频为空");
    }

    // 分类
    let clf = AudioClassifier::from_pretrained(PretrainedModel::AudioClassifierModel)?;
    let classes = clf.infer(&samples)?;
    println!("Top-5 音频分类:");
    for c in &classes {
        println!("  [{}] {}: {:.3}", c.index, c.label, c.score);
    }

    // 嵌入
    let emb = AudioEmbedder::from_pretrained(PretrainedModel::AudioEmbedderModel)?;
    let embedding = emb.infer(&samples)?;
    println!("\n音频嵌入维度: {}, 前 5 维: {:?}", embedding.len(), &embedding[..5.min(embedding.len())]);
    println!("\n音频模态完成。");
    Ok(())
}
