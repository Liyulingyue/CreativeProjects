use anyhow::Context;
use mixpipe::{PretrainedModel, TextClassifier};

/// 文本分类示例：印尼 BERT 情感分类（3 类），输出 top-3。
///
/// 用法：cargo run --example text_classifier_test -- "文本"
fn main() -> anyhow::Result<()> {
    println!("=== Text Classifier (BERT 情感分类, 3 类) ===\n");

    let args: Vec<String> = std::env::args().collect();
    let text = args
        .get(1)
        .context("用法: cargo run --example text_classifier_test -- \"文本\"")?;

    let classifier = TextClassifier::from_pretrained(PretrainedModel::TextClassifierModel)?;
    println!("文本分类器加载成功\n");

    println!("分类文本: {}", text);
    let results = classifier.infer(text, 3)?;

    println!("\nTop-3 分类结果:");
    for (i, c) in results.iter().enumerate() {
        println!("  {}. [{}] {}  置信度={:.4}", i + 1, c.index, c.label, c.score);
    }

    Ok(())
}
