"""将 keras MobileNetV3Small (ImageNet) 转为 ONNX，并提取 1000 类名。"""
import os
os.environ['TF_CPP_MIN_LOG_LEVEL'] = '3'
import numpy as np
import tensorflow as tf
import tf2onnx

OUT_DIR = "/home/liyulingyue/.local/share/mixpipe/models"
os.makedirs(OUT_DIR, exist_ok=True)

print("加载 MobileNetV3Small (ImageNet)...")
model = tf.keras.applications.MobileNetV3Small(
    weights='imagenet',
    input_shape=(224, 224, 3),
    classes=1000,
)
print("模型加载成功，输出:", model.output.shape)

print("转换为 ONNX...")
input_signature = [tf.TensorSpec(shape=(None, 224, 224, 3), dtype=tf.float32, name="input")]
result = tf2onnx.convert.from_keras(
    model,
    input_signature=input_signature,
    opset=17,
)
onnx_model = result[0] if isinstance(result, tuple) else result
onnx_path = os.path.join(OUT_DIR, "mobilenetv3_small.onnx")
import onnx
onnx.save(onnx_model, onnx_path)
print(f"已保存: {onnx_path}  ({os.path.getsize(onnx_path)/1024:.0f} KB)")

# 提取 ImageNet 1000 类名
import keras.src.applications.mobilenet_v3 as mnv3
classes = None
for attr in ["_IMAGENET_CLASSES", "IMAGENET_CLASSES"]:
    if hasattr(mnv3, attr):
        v = getattr(mnv3, attr)
        if isinstance(v, (list, tuple)) and len(v) >= 1000:
            classes = list(v)
            break
if classes is None:
    from keras.src.applications.mobilenet_v3 import decode_predictions
    preds = np.zeros((1, 1000), dtype=np.float32)
    preds[0] = np.arange(1000)
    decoded = decode_predictions(preds, top=1000)  # [[(name, idx, conf), ...]]
    items = decoded[0]
    name_by_idx = {int(idx): name for name, idx, conf in items}
    classes = [name_by_idx[i] for i in range(1000)]
print(f"提取到 {len(classes)} 个类名")
# 保存类名到文件
labels_path = os.path.join(OUT_DIR, "mobilenetv3_labels.txt")
with open(labels_path, 'w') as f:
    for c in classes:
        f.write(c + "\n")
print(f"类名已保存: {labels_path}")
print("前 5 类:", classes[:5])

# 验证 ONNX 推理
import onnxruntime as ort
sess = ort.InferenceSession(onnx_path, providers=["CPUExecutionProvider"])
iname = sess.get_inputs()[0].name
print("ONNX 输入:", iname, sess.get_inputs()[0].shape)
print("ONNX 输出:", sess.get_outputs()[0].name, sess.get_outputs()[0].shape)
blob = np.random.rand(1, 224, 224, 3).astype(np.float32)
out = sess.run(None, {iname: blob})[0]
print("推理输出形状:", out.shape, " argmax:", int(np.argmax(out)))
