//! 文本摘要 e2e。
//!
//! 用法：cargo run --release --example summarizer -- "待摘要的文本"
use mixpipe::{PretrainedModel, TextSummarizer};

fn main() -> anyhow::Result<()> {
    println!("=== MixPipeRust: Text Summarizer (T5-small) ===\n");

    let text = std::env::args()
        .nth(1)
        .expect("用法: cargo run --example summarizer -- \"文本\"");
    println!("原文: {}\n", text);

    let summarizer = TextSummarizer::from_pretrained(PretrainedModel::TextSummarizerModel)?;
    let summary = summarizer.infer(&text)?;

    println!("摘要: {}", summary);
    println!("\n文本摘要完成。");
    Ok(())
}
