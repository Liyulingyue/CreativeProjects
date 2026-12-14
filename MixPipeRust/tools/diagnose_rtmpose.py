"""诊断 RTMPose 预处理/解码：用 Body（路线图已验证可用）校验解码，并诊断 Hand 的 simcc 输出。"""
import numpy as np
import onnxruntime as ort
from PIL import Image

MODEL_DIR = "/home/liyulingyue/.local/share/mixpipe/models"
MEAN = np.array([123.675, 116.28, 103.53], dtype=np.float32)
STD = np.array([58.395, 57.12, 57.375], dtype=np.float32)


def resize_to_fit(img, input_h, input_w, pad_val):
    H, W = img.shape[:2]
    scale = min(input_h / H, input_w / W)
    new_w = int(W * scale); new_h = int(H * scale)
    xs = (np.arange(new_w) / new_w * W).astype(np.int32)
    ys = (np.arange(new_h) / new_h * H).astype(np.int32)
    resized = img[np.ix_(ys, xs)]
    padded = np.full((input_h, input_w, 3), pad_val, dtype=np.uint8)
    top = (input_h - new_h) // 2; left = (input_w - new_w) // 2
    padded[top:top + new_h, left:left + new_w] = resized
    return padded, scale, left, top, new_w, new_h


def rtmpose_preprocess(img, input_h, input_w):
    padded, scale, left, top, new_w, new_h = resize_to_fit(img, input_h, input_w, 114)
    flat = padded.reshape(-1, 3).astype(np.float32)
    blob = np.stack([
        (flat[:, 0] - MEAN[2]) / STD[2],
        (flat[:, 1] - MEAN[1]) / STD[1],
        (flat[:, 2] - MEAN[0]) / STD[0],
    ], axis=-1).reshape(1, 3, input_h, input_w)
    return blob, scale, left, top, new_w, new_h


def peak(h):
    mi = int(np.argmax(h)); return mi, float(h[mi])


def decode_simcc(simcc_x, simcc_y, input_h, input_w, left, top, scale):
    kpts = []
    for k in range(simcc_x.shape[1]):
        xi, xs = peak(simcc_x[0, k, :]); yi, ys = peak(simcc_y[0, k, :])
        x = ((xi / simcc_x.shape[2] * input_w - left) / scale)
        y = ((yi / simcc_y.shape[2] * input_h - top) / scale)
        kpts.append((x, y, min(max(float(np.sqrt(max(xs * ys, 0))), 0), 1)))
    return kpts


def load(name):
    return ort.InferenceSession(f"{MODEL_DIR}/{name}", providers=["CPUExecutionProvider"])


def run(sess, img, input_h, input_w, label):
    blob, scale, left, top, nw, nh = rtmpose_preprocess(img, input_h, input_w)
    rname = sess.get_inputs()[0].name
    out = sess.run(None, {rname: blob})
    sx, sy = out[0], out[1]
    print(f"\n[{label}] 输入 {input_h}x{input_w}  simcc_x{sx.shape} simcc_y{sy.shape}")
    print(f"  simcc_x 范围 [{sx.min():.3f},{sx.max():.3f}] 均值{sx.mean():.3f}  "
          f"simcc_y 范围 [{sy.min():.3f},{sy.max():.3f}] 均值{sy.mean():.3f}")
    kpts = decode_simcc(sx, sy, input_h, input_w, left, top, scale)
    xs = [k[0] for k in kpts]; ys = [k[1] for k in kpts]
    confs = [k[2] for k in kpts]
    print(f"  关键点数={len(kpts)}  x范围[{min(xs):.0f},{max(xs):.0f}] "
          f"y范围[{min(ys):.0f},{max(ys):.0f}]  置信度均值{np.mean(confs):.3f} 最大{np.max(confs):.3f}")
    return kpts


img = np.array(Image.open("testdata/person2.jpg").convert("RGB"))
H, W = img.shape[:2]
print(f"图像 {W}x{H}")

# Body 模型（路线图已验证可用）：对整图运行，检查关键点是否落在身体区域
body = load("rtmpose-tiny-mmdeploy.onnx")
bk = run(body, img, 256, 192, "RTMPose-Body (整图)")
print("  Body 前5点:", [(round(k[0]), round(k[1]), round(k[2], 2)) for k in bk[:5]])

# Hand 模型：裁剪 person2 中 MediaPipe 检出的手 [820,628,888,750]，加边距
hand_crop = img[int(628 - 60):int(750 + 60), int(820 - 60):int(888 + 60)].copy()
print(f"\n手部裁剪尺寸 {hand_crop.shape[1]}x{hand_crop.shape[0]}")
hand = load("rtmpose-hand-mmdeploy.onnx")
hk = run(hand, hand_crop, 256, 256, "RTMPose-Hand (手部裁剪)")
print("  Hand 前5点:", [(round(k[0]), round(k[1]), round(k[2], 2)) for k in hk[:5]])
print("  Hand 全部点:", [(round(k[0]), round(k[1])) for k in hk])
