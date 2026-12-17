"""探测新下载的 5 个 ONNX 模型的输入/输出契约。"""
import onnxruntime as ort
import numpy as np

MODEL_DIR = "/home/liyulingyue/.local/share/mixpipe/models"

MODELS = {
    "ppocr_det": ("ppocr_det.onnx", [(1, 3, 320, 320)]),
    "ppocr_rec": ("ppocr_rec.onnx", [(1, 3, 48, 320)]),
    "hair_seg": ("hair_seg.onnx", [(1, 3, 512, 512)]),
    "midas_depth": ("midas_depth.onnx", [(1, 3, 256, 256)]),
    "lang_detect": ("lang_detect.onnx", [(1, 128)]),
}


def inspect(name, path, input_shapes):
    print(f"\n{'='*70}\n模型: {name}\n{'='*70}")
    sess = ort.InferenceSession(path, providers=["CPUExecutionProvider"])
    inputs = sess.get_inputs()
    outputs = sess.get_outputs()
    print("--- 输入 ---")
    for i in inputs:
        print(f"  name={i.name} shape={i.shape} type={i.type}")
    print("--- 输出 ---")
    for o in outputs:
        print(f"  name={o.name} shape={o.shape} type={o.type}")

    # 实测推理
    print("--- 实测推理输出形状 ---")
    feeds = {}
    for i, inp in enumerate(inputs):
        shape = input_shapes[i] if i < len(input_shapes) else (1, 3, 224, 224)
        # 若输入是字符串类型则跳过（分词器输入）
        if inp.type in ("string", "tensor(string)"):
            feeds[inp.name] = np.array(["test"], dtype=object)
            continue
        feeds[inp.name] = np.zeros(shape, dtype=np.float32)
    try:
        out = sess.run(None, feeds)
        for o, v in zip(outputs, out):
            print(f"  {o.name}: {v.shape} {v.dtype}")
    except Exception as e:
        print(f"  推理失败: {e}")


for name, (fn, shapes) in MODELS.items():
    try:
        inspect(name, f"{MODEL_DIR}/{fn}", shapes)
    except Exception as e:
        print(f"\n模型 {name} 加载失败: {e}")
