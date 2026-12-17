"""将 BERT NER 模型转为 ONNX，并保存 tokenizer.json。

模型：SubegSingh/bert-finetuned-ner（BertForTokenClassification，9 类 BIO）。
输出 ONNX：输入 input_ids/attention_mask/token_type_ids，输出 logits (1, seq, 9)。
"""
import os
import shutil
import numpy as np
import torch
from transformers import BertForTokenClassification, AutoTokenizer

DL_DIR = "/tmp/text_ner_dl"
OUT_DIR = "/home/liyulingyue/.local/share/mixpipe/models"
ONNX_PATH = os.path.join(OUT_DIR, "text_ner.onnx")
TOK_PATH = os.path.join(OUT_DIR, "text_ner_tokenizer.json")


def main():
    print("加载 BertForTokenClassification...")
    model = BertForTokenClassification.from_pretrained(DL_DIR)
    model.eval()
    id2label = model.config.id2label
    print(f"类别数: {len(id2label)}, id2label: {id2label}")

    # 保存 tokenizer.json
    tok = AutoTokenizer.from_pretrained(DL_DIR)
    tok.save_pretrained(DL_DIR)
    shutil.copy(os.path.join(DL_DIR, "tokenizer.json"), TOK_PATH)
    print(f"已保存分词器: {TOK_PATH}")

    # 导出 ONNX（动态序列长度）
    print("导出 ONNX...")
    seq = 16
    vocab_size = model.bert.embeddings.word_embeddings.weight.shape[0]
    dummy_ids = torch.randint(0, vocab_size, (1, seq), dtype=torch.long)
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
            'logits': {0: 'batch', 1: 'sequence'},
        },
        opset_version=17,
        dynamo=False,
    )
    print(f"已保存: {ONNX_PATH}  ({os.path.getsize(ONNX_PATH)/1024:.0f} KB)")

    # 验证
    import onnxruntime as ort
    sess = ort.InferenceSession(ONNX_PATH, providers=['CPUExecutionProvider'])
    enc = tok("Barack Obama was born in Hawaii", padding=True, truncation=True, max_length=64, return_tensors='pt')
    logits = sess.run(None, {
        'input_ids': enc['input_ids'].numpy(),
        'attention_mask': enc['attention_mask'].numpy(),
        'token_type_ids': enc['token_type_ids'].numpy(),
    })[0][0]
    labels = [id2label[int(a)] for a in np.argmax(logits, axis=-1)]
    print("验证文本 'Barack Obama was born in Hawaii' 逐 token 标签:")
    print("  tokens:", enc['input_ids'][0].tolist())
    print("  labels:", labels)


if __name__ == '__main__':
    main()
