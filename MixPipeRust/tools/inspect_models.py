"""调试脚本：实测 MixPipeRust 各 ONNX 模型的输入/输出契约，与 Rust 解码假设比对。"""
import onnxruntime as ort
import numpy as np
import sys

MODEL_DIR = "/home/liyulingyue/.local/share/mixpipe/models"


def inspect(name, path, input_shapes):
    print(f"\n{'='*70}")
    print(f"模型: {name}")
    print(f"文件: {path}")
    print(f"{'='*70}")
    sess = ort.InferenceSession(path, providers=["CPUExecutionProvider"])
    inputs = sess.get_inputs()
    outputs = sess.get_outputs()
    print("--- 输入 ---")
    for i in inputs:
        print(f"  name={i.name} shape={i.shape} type={i.type}")
    print("--- 输出 ---")
    for o in outputs:
        print(f"  name={o.name} shape={o.shape} type={o.type}")

    # 用给定输入形状跑一次推理，看输出真实形状
    print("--- 实测推理输出形状 ---")
    feeds = {}
    for i, inp in enumerate(inputs):
        arr = np.zeros(input_shapes[i], dtype=np.float32)
        feeds[inp.name] = arr
    out_names = [o.name for o in outputs]
    outs = sess.run(out_names, feeds)
    for o, arr in zip(outputs, outs):
        print(f"  out[{o.name}] shape={arr.shape} dtype={arr.dtype} "
              f"min={arr.min():.3f} max={arr.max():.3f} mean={arr.mean():.3f}")
        # 对 simcc 类输出，看关键点数
        if arr.ndim == 3 and arr.shape[0] == 1:
            print(f"    -> 关键点数(num_kpts) = shape[1] = {arr.shape[1]}, "
                  f"每关键点采样数 = shape[2] = {arr.shape[2]}")
    return outs


models = [
    ("RTMDet-Tiny", f"{MODEL_DIR}/rtmdet-tiny-mmdeploy.onnx", [(1, 3, 640, 640)]),
    ("RTMPose-Hand", f"{MODEL_DIR}/rtmpose-hand-mmdeploy.onnx", [(1, 3, 256, 256)]),
    ("RTMPose-Face", f"{MODEL_DIR}/rtmpose-face-mmdeploy.onnx", [(1, 3, 256, 256)]),
    ("RTMPose-Body", f"{MODEL_DIR}/rtmpose-tiny-mmdeploy.onnx", [(1, 3, 256, 192)]),
]

for name, path, shapes in models:
    try:
        inspect(name, path, shapes)
    except Exception as e:
        print(f"  [错误] {name}: {e}")
