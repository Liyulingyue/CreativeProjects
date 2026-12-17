use anyhow::Context;
use mixpipe::{PretrainedModel, TextNer};

/// 文本命名实体识别示例：BERT NER（CONLL03 BIO，9 类）。
///
/// 用法：cargo run --example text_ner_test -- "文本"
fn main() -> anyhow::Result<()> {
    println!("=== Text NER (BERT NER, CONLL03) ===\n");

    let args: Vec<String> = std::env::args().collect();
    let text = args
        .get(1)
        .context("用法: cargo run --example text_ner_test -- \"文本\"")?;

    let ner = TextNer::from_pretrained(PretrainedModel::TextNerModel)?;
    println!("NER 模型加载成功\n");

    println!("识别文本: {}", text);
    let entities = ner.infer(text)?;

    println!("\n识别到 {} 个实体:", entities.len());
    for e in &entities {
        println!(
            "  [{}] \"{}\"  区间=[{},{})",
            e.label, e.text, e.start, e.end
        );
    }

    Ok(())
}
