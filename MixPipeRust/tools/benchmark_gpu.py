"""核显（Intel GPU）推理性能验证：OpenVINO CPU vs GPU 对比。

用 OpenVINO 原生运行时直接在 Intel 核显上推理，不依赖 onnxruntime 的 OpenVINO EP
（pip 版 onnxruntime 不含该 EP）。输入用零数组，仅测推理耗时。
"""
import time
import numpy as np
import openvino as ov

MODEL_DIR = "/home/liyulingyue/.local/share/mixpipe/models"
MODELS = [
    "rtmdet-tiny-mmdeploy.onnx",
    "movenet_singlepose_lightning.onnx",
    "mobilenetv3_small.onnx",
    "u2net.onnx",
    "clip_vit_b32_embed.onnx",
    "rtm_animal.onnx",
]


def np_dtype(et):
    if et == ov.Type.f32:
        return np.float32
    if et == ov.Type.i32:
        return np.int32
    if et == ov.Type.i64:
        return np.int64
    return np.float32


def fixed_shape(shape):
    out = []
    for s in shape:
        if isinstance(s, int):
            out.append(s if s > 0 else 1)
        else:
            out.append(1)
    return out


def bench(compiled, arr, inp_name, runs=5):
    req = compiled.create_infer_request()
    req.infer(inputs={inp_name: arr})  # 预热
    t0 = time.perf_counter()
    for _ in range(runs):
        req.infer(inputs={inp_name: arr})
    return (time.perf_counter() - t0) / runs * 1000


core = ov.Core()
print(f"OpenVINO {ov.__version__}")
print(f"可用设备: {core.available_devices}\n")

for fn in MODELS:
    path = f"{MODEL_DIR}/{fn}"
    try:
        model = core.read_model(path)
        inp = model.input(0)
        shape = fixed_shape(inp.shape)
        dtype = np_dtype(inp.element_type)
        arr = np.zeros(shape, dtype=dtype)
        inp_name = inp.any_name or inp.node.get_friendly_name()

        cpu = core.compile_model(model, "CPU")
        cpu_ms = bench(cpu, arr, inp_name)

        try:
            gpu = core.compile_model(model, "GPU")
            gpu_ms = bench(gpu, arr, inp_name)
            print(f"{fn:<38} CPU {cpu_ms:7.1f}ms | 核显 {gpu_ms:7.1f}ms | 加速 {cpu_ms/gpu_ms:.2f}x")
        except Exception as e:
            print(f"{fn:<38} CPU {cpu_ms:7.1f}ms | 核显 不可用: {str(e)[:60]}")
    except Exception as e:
        print(f"{fn:<38} 加载失败: {str(e)[:80]}")
