//! 语言识别 e2e。
//!
//! 用法：cargo run --release --example language -- "待识别的文本"
use mixpipe::{LanguageIdentifier, PretrainedModel};

fn main() -> anyhow::Result<()> {
    println!("=== MixPipeRust: Language Identification (XLM-RoBERTa) ===\n");

    let text = std::env::args()
        .nth(1)
        .expect("用法: cargo run --example language -- \"文本\"");
    println!("识别文本: {}\n", text);

    let lang = LanguageIdentifier::from_pretrained(PretrainedModel::LanguageIdentifier)?;
    let result = lang.infer(&text)?;
    println!("识别语言: {} (index={}, confidence={:.3})", result.label, result.index, result.score);
    Ok(())
}
