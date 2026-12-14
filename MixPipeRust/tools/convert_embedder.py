"""导出 MobileNetV3Small 的图像嵌入（倒数第二层特征，去掉分类头）。

复用 torchvision 预训练 MobileNetV3Small，将分类器替换为恒等，输出 avgpool 后的
576 维特征向量，作为图像嵌入。预处理同分类器：resize 224 → mean/std 归一化，NCHW。
"""
import os
import numpy as np
import torch
import torch.nn as nn
from torchvision.models import mobilenet_v3_small, MobileNet_V3_Small_Weights

OUT_PATH = "/home/liyulingyue/.local/share/mixpipe/models/mobilenetv3_embed.onnx"


class Embedder(nn.Module):
    def __init__(self, weights):
        super().__init__()
        base = mobilenet_v3_small(weights=weights)
        self.features = base.features
        self.avgpool = base.avgpool
        # 分类器替换为恒等，输出即嵌入
        self.classifier = nn.Identity()

    def forward(self, x):
        x = self.features(x)
        x = self.avgpool(x)
        x = torch.flatten(x, 1)
        return self.classifier(x)


def main():
    weights = MobileNet_V3_Small_Weights.IMAGENET1K_V1
    model = Embedder(weights)
    model.eval()

    # 检查嵌入维度
    dummy = torch.randn(1, 3, 224, 224)
    with torch.no_grad():
        emb = model(dummy)
    dim = emb.shape[1]
    print(f"嵌入维度: {dim}")

    print("导出 ONNX...")
    torch.onnx.export(
        model, dummy, OUT_PATH,
        input_names=['input'], output_names=['embedding'],
        opset_version=17, dynamo=False,
    )
    print(f"已保存: {OUT_PATH}  ({os.path.getsize(OUT_PATH)/1024:.0f} KB)")

    # 验证：两张图的嵌入与余弦相似度
    import onnxruntime as ort
    from PIL import Image
    sess = ort.InferenceSession(OUT_PATH, providers=['CPUExecutionProvider'])
    mean = np.array(weights.transforms().mean, dtype=np.float32)
    std = np.array(weights.transforms().std, dtype=np.float32)

    def embed(path):
        img = np.array(Image.open(path).convert('RGB'))
        im = Image.fromarray(img).resize((224, 224), Image.BILINEAR)
        x = np.array(im).astype(np.float32).transpose(2, 0, 1)
        x = (x / 255.0 - mean.reshape(3, 1, 1)) / std.reshape(3, 1, 1)
        return sess.run(None, {'input': x[None]})[0][0]

    base = "/home/liyulingyue/Codes/CreativeProjects/MixPipeRust/testdata"
    e1 = embed(f"{base}/object.jpg")   # 猫
    e2 = embed(f"{base}/object.jpg")   # 同一张
    # 找一张不同的图
    import glob
    others = [p for p in glob.glob(f"{base}/*.jpg") if 'object' not in p]
    e3 = embed(others[0]) if others else e1

    def cos(a, b):
        return float(np.dot(a, b) / (np.linalg.norm(a) * np.linalg.norm(b)))

    print(f"猫 vs 猫:  余弦相似度={cos(e1, e2):.4f}")
    if others:
        print(f"猫 vs {os.path.basename(others[0])}: 余弦相似度={cos(e1, e3):.4f}")


if __name__ == '__main__':
    main()
