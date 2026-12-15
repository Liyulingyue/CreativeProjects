"""将 CLIP ViT-B/32 图像编码器转为 ONNX（输出 512 维嵌入，对齐 MediaPipe Image Embedder）。

从 hf-mirror 下载的 openai/clip-vit-base-patch32（config + pytorch_model.bin）。
导出视觉编码器 + visual_projection，取 CLS token 投影后的 512 维图像嵌入。
"""
import os
import numpy as np
import torch
import torch.nn as nn
from transformers import CLIPModel

DL_DIR = "/tmp/clip_dl"
OUT_PATH = "/home/liyulingyue/.local/share/mixpipe/models/clip_vit_b32_embed.onnx"

# CLIP 预处理（来自 preprocessor_config.json）
CLIP_MEAN = np.array([0.48145466, 0.4578275, 0.40821073], dtype=np.float32)
CLIP_STD = np.array([0.26862954, 0.26130258, 0.27577711], dtype=np.float32)


class CLIPImageEmbedder(nn.Module):
    """CLIP 视觉编码器 + 投影，输出 512 维图像嵌入。"""

    def __init__(self, model: CLIPModel):
        super().__init__()
        self.vision_model = model.vision_model
        self.visual_projection = model.visual_projection

    def forward(self, x):
        outputs = self.vision_model(pixel_values=x)
        last_hidden = outputs.last_hidden_state  # (B, 197, 768)
        cls = last_hidden[:, 0]                  # CLS token (B, 768)
        return self.visual_projection(cls)      # (B, 512)


def main():
    print("加载 CLIP ViT-B/32...")
    model = CLIPModel.from_pretrained(DL_DIR)
    model.eval()

    embedder = CLIPImageEmbedder(model)
    embedder.eval()

    dummy = torch.randn(1, 3, 224, 224)
    with torch.no_grad():
        emb = embedder(dummy)
    print(f"嵌入维度: {emb.shape[1]}")

    print("导出 ONNX...")
    torch.onnx.export(
        embedder, dummy, OUT_PATH,
        input_names=['input'], output_names=['embedding'],
        opset_version=17, dynamo=False,
    )
    print(f"已保存: {OUT_PATH}  ({os.path.getsize(OUT_PATH)/1024:.0f} KB)")

    # 验证：两张猫图 vs 猫 vs 人像的相似度
    import onnxruntime as ort
    from PIL import Image
    sess = ort.InferenceSession(OUT_PATH, providers=['CPUExecutionProvider'])

    def embed(path):
        img = np.array(Image.open(path).convert('RGB'))
        im = Image.fromarray(img).resize((224, 224), Image.BILINEAR)
        x = np.array(im).astype(np.float32).transpose(2, 0, 1)
        x = (x / 255.0 - CLIP_MEAN.reshape(3, 1, 1)) / CLIP_STD.reshape(3, 1, 1)
        return sess.run(None, {'input': x[None]})[0][0]

    base = "/home/liyulingyue/Codes/CreativeProjects/MixPipeRust/testdata"
    e_cat = embed(f"{base}/object.jpg")

    def cos(a, b):
        return float(np.dot(a, b) / (np.linalg.norm(a) * np.linalg.norm(b)))

    print(f"猫 vs 猫（同图）: 余弦相似度={cos(e_cat, e_cat):.4f}")
    e_person = embed(f"{base}/person2.jpg")
    print(f"猫 vs 人像: 余弦相似度={cos(e_cat, e_person):.4f}")
    # 找第二张图（如果有）
    import glob
    others = [p for p in glob.glob(f"{base}/*.jpg") if 'object' not in p and 'person2' not in p]
    if others:
        e_other = embed(others[0])
        print(f"猫 vs {os.path.basename(others[0])}: 余弦相似度={cos(e_cat, e_other):.4f}")


if __name__ == '__main__':
    main()
