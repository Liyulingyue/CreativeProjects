"""生成文本嵌入模型的分词器 tokenizer.json。

从 hf-mirror 下载基座模型 nreimers/MiniLM-L6-H384-uncased 的分词器文件，
用 transformers 生成 tokenizer.json，供 Rust tokenizers crate 加载。
输出到模型缓存目录（与 text_embed.onnx 同目录）。
"""
import os
import shutil

OUT_DIR = "/home/liyulingyue/.local/share/mixpipe/models"
TMP = "/tmp/text_tok"
BASE = "https://hf-mirror.com/nreimers/MiniLM-L6-H384-uncased/resolve/main"

os.makedirs(TMP, exist_ok=True)
for f in ["vocab.txt", "tokenizer_config.json", "special_tokens_map.json"]:
    dst = os.path.join(TMP, f)
    if not os.path.exists(dst):
        import urllib.request
        print(f"下载 {f}...")
        urllib.request.urlretrieve(f"{BASE}/{f}", dst)

import os
os.environ["TF_CPP_MIN_LOG_LEVEL"] = "3"
from transformers import BertTokenizerFast

tok = BertTokenizerFast.from_pretrained(TMP)
tok.save_pretrained(TMP)

dst = os.path.join(OUT_DIR, "text_tokenizer.json")
shutil.copy(os.path.join(TMP, "tokenizer.json"), dst)
print(f"已生成 {dst} ({os.path.getsize(dst)/1024:.0f} KB)")
