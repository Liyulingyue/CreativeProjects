"""将印尼 BERT 情感分类器转为 ONNX，并生成 tokenizer.json。

模型：mdhugol/indonesia-bert-sentiment-classification（BertForSequenceClassification，3 类）。
输出 ONNX：输入 input_ids/attention_mask/token_type_ids，输出 logits (1, num_labels)。
"""
import os
import numpy as np
import torch
from transformers import BertForSequenceClassification, BertTokenizerFast

DL_DIR = "/tmp/text_cls"
OUT_DIR = "/home/liyulingyue/.local/share/mixpipe/models"
ONNX_PATH = os.path.join(OUT_DIR, "text_classifier.onnx")
TOK_PATH = os.path.join(OUT_DIR, "text_classifier_tokenizer.json")


def main():
    print("加载 BertForSequenceClassification...")
    model = BertForSequenceClassification.from_pretrained(DL_DIR)
    model.eval()
    num_labels = model.config.num_labels
    print(f"类别数: {num_labels}, id2label: {model.config.id2label}")

    # 生成 tokenizer.json
    print("生成 tokenizer.json...")
    tok = BertTokenizerFast.from_pretrained(DL_DIR)
    tok.save_pretrained(DL_DIR)
    import shutil
    shutil.copy(os.path.join(DL_DIR, "tokenizer.json"), TOK_PATH)
    print(f"已保存分词器: {TOK_PATH}")

    # 导出 ONNX
    print("导出 ONNX...")
    seq = 16
    dummy_ids = torch.randint(0, 30000, (1, seq), dtype=torch.long)
    dummy_mask = torch.ones(1, seq, dtype=torch.long)
    dummy_type = torch.zeros(1, seq, dtype=torch.long)

    torch.onnx.export(
        model,
        (dummy_ids, dummy_mask, dummy_type),
        ONNX_PATH,
        input_names=['input_ids', 'attention_mask', 'token_type_ids'],
        output_names=['logits'],
        dynamic_axes={
            'input_ids': {0: 'batch', 1: 'sequence'},
            'attention_mask': {0: 'batch', 1: 'sequence'},
            'token_type_ids': {0: 'batch', 1: 'sequence'},
            'logits': {0: 'batch'},
        },
        opset_version=17,
        dynamo=False,
    )
    print(f"已保存: {ONNX_PATH}  ({os.path.getsize(ONNX_PATH)/1024:.0f} KB)")

    # 验证
    import onnxruntime as ort
    sess = ort.InferenceSession(ONNX_PATH, providers=['CPUExecutionProvider'])
    enc = tok("Saya sangat suka produk ini", padding=True, truncation=True, max_length=64, return_tensors='pt')
    logits = sess.run(None, {
        'input_ids': enc['input_ids'].numpy(),
        'attention_mask': enc['attention_mask'].numpy(),
        'token_type_ids': enc['token_type_ids'].numpy(),
    })[0][0]
    probs = np.exp(logits - logits.max()); probs /= probs.sum()
    top = int(np.argmax(probs))
    print(f"验证文本 'Saya sangat suka produk ini' -> 类别 {top} 概率 {probs[top]:.3f}")


if __name__ == '__main__':
    main()
