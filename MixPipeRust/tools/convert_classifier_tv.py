"""用 torchvision 预训练 MobileNetV3Small (ImageNet) 转为 ONNX。

torchvision 权重加载可靠（避开 keras 3.x 权重兼容问题）。
预处理：resize 224 → normalize(mean/std)，NCHW 输入，输出 1000 维 logits。
类名复用已有 mobilenetv3_labels.txt（标准 ImageNet 1000 类，索引一致）。
"""
import os
import numpy as np
import torch
import torchvision
from torchvision.models import mobilenet_v3_small, MobileNet_V3_Small_Weights

OUT_PATH = "/home/liyulingyue/.local/share/mixpipe/models/mobilenetv3_small.onnx"


def main():
    print("加载 torchvision MobileNetV3Small (ImageNet)...")
    weights = MobileNet_V3_Small_Weights.IMAGENET1K_V1
    model = mobilenet_v3_small(weights=weights)
    model.eval()

    # 获取预处理参数
    meta = weights.transforms()
    mean = np.array(meta.mean, dtype=np.float32)
    std = np.array(meta.std, dtype=np.float32)
    print(f"预处理 mean={mean} std={std}  crop={meta.crop_size}")

    print("导出 ONNX（输入 1x3x224x224，输出 1x1000）...")
    dummy = torch.randn(1, 3, 224, 224)
    torch.onnx.export(
        model, dummy, OUT_PATH,
        input_names=['input'], output_names=['output'],
        opset_version=17, dynamo=False,
    )
    print(f"已保存: {OUT_PATH}  ({os.path.getsize(OUT_PATH)/1024:.0f} KB)")

    # 验证：在猫图上分类
    import onnxruntime as ort
    from PIL import Image
    sess = ort.InferenceSession(OUT_PATH, providers=['CPUExecutionProvider'])
    img = np.array(Image.open(
        "/home/liyulingyue/Codes/CreativeProjects/MixPipeRust/testdata/object.jpg"
    ).convert('RGB'))
    im = Image.fromarray(img).resize((224, 224), Image.BILINEAR)
    x = np.array(im).astype(np.float32).transpose(2, 0, 1)  # HWC->CHW
    x = (x / 255.0 - mean.reshape(3, 1, 1)) / std.reshape(3, 1, 1)
    x = x[None]
    logits = sess.run(None, {'input': x})[0][0]
    logits = logits - logits.max()
    p = np.exp(logits); p = p / p.sum()
    top = np.argsort(p)[::-1][:5]
    print(f"猫图 top-5: {[(int(i), round(float(p[i]), 4)) for i in top]}")


if __name__ == '__main__':
    main()
