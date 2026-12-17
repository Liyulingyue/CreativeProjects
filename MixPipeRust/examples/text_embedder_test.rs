use anyhow::Context;
use mixpipe::{PretrainedModel, TextEmbedder};

/// 文本嵌入示例：sentence-transformers all-MiniLM-L6-v2（384 维），计算余弦相似度。
///
/// 用法：cargo run --example text_embedder_test -- "文本1" "文本2"
fn main() -> anyhow::Result<()> {
    println!("=== Text Embedder (all-MiniLM-L6-v2, 384 维) ===\n");

    let args: Vec<String> = std::env::args().collect();
    let text1 = args
        .get(1)
        .context("用法: cargo run --example text_embedder_test -- \"文本1\" \"文本2\"")?;
    let text2 = args.get(2).context("需要第二段文本")?;

    let embedder = TextEmbedder::from_pretrained(PretrainedModel::TextEmbedderModel)?;
    println!("文本嵌入器加载成功（384 维）\n");

    println!("嵌入文本 1: {}", text1);
    let e1 = embedder.infer(text1)?;
    println!("嵌入文本 2: {}", text2);
    let e2 = embedder.infer(text2)?;

    println!("\n嵌入维度: {}", e1.len());
    let sim = TextEmbedder::cosine_similarity(&e1, &e2);
    println!("余弦相似度: {:.4}", sim);

    Ok(())
}
