"""手部模型校验：RTMPose-Hand(21 关键点) 对比 MediaPipe Hands(21 关键点)。

验证 RTMPose-Hand 的预处理、decode_simcc 解码与关键点顺序是否正确——
两者均采用 wrist + 4 指 × 4 关节 的 21 点布局，可逐点对比。
"""
import sys
import numpy as np
import onnxruntime as ort
import mediapipe as mp
from mediapipe.tasks import python as mpt
from mediapipe.tasks.python import vision
from PIL import Image

MODEL_DIR = "/home/liyulingyue/.local/share/mixpipe/models"
HAND_LANDMARKER_TASK = "/home/liyulingyue/Codes/CreativeProjects/MixPipeRust/tools/models/hand_landmarker.task"

MEAN = np.array([123.675, 116.28, 103.53], dtype=np.float32)
STD = np.array([58.395, 57.12, 57.375], dtype=np.float32)


def resize_to_fit(img, input_h, input_w, pad_val):
    H, W = img.shape[:2]
    scale = min(input_h / H, input_w / W)
    new_w = int(W * scale)
    new_h = int(H * scale)
    xs = (np.arange(new_w) / new_w * W).astype(np.int32)
    ys = (np.arange(new_h) / new_h * H).astype(np.int32)
    resized = img[np.ix_(ys, xs)]
    padded = np.full((input_h, input_w, 3), pad_val, dtype=np.uint8)
    top = (input_h - new_h) // 2
    left = (input_w - new_w) // 2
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
    mi = int(np.argmax(h))
    return mi, float(h[mi])


def decode_simcc(simcc_x, simcc_y, input_h, input_w, left, top, scale):
    num_kpts = simcc_x.shape[1]
    kpts = []
    for k in range(num_kpts):
        xi, xs = peak(simcc_x[0, k, :])
        yi, ys = peak(simcc_y[0, k, :])
        x_padded = xi / simcc_x.shape[2] * input_w
        y_padded = yi / simcc_y.shape[2] * input_h
        x = (x_padded - left) / scale
        y = (y_padded - top) / scale
        conf = min(max(float(np.sqrt(max(xs * ys, 0.0))), 0.0), 1.0)
        kpts.append((x, y, conf))
    return kpts


def mediapipe_hands(img):
    base_options = mpt.BaseOptions(model_asset_path=HAND_LANDMARKER_TASK)
    options = vision.HandLandmarkerOptions(
        base_options=base_options,
        running_mode=vision.RunningMode.IMAGE,
        num_hands=2,
        min_hand_detection_confidence=0.5,
    )
    out = []
    with vision.HandLandmarker.create_from_options(options) as detector:
        mp_image = mp.Image(image_format=mp.ImageFormat.SRGB, data=img.copy())
        result = detector.detect(mp_image)
        if result.hand_landmarks:
            H, W = img.shape[:2]
            for hand in result.hand_landmarks:
                pts = [(lm.x * W, lm.y * H) for lm in hand]
                out.append(pts)
    return out


def main():
    img_path = sys.argv[1] if len(sys.argv) > 1 else \
        "/home/liyulingyue/Codes/CreativeProjects/MixPipeRust/testdata/hand.jpg"
    img = np.array(Image.open(img_path).convert("RGB"))
    H, W = img.shape[:2]
    print(f"图像: {img_path}  尺寸 {W}x{H}\n")

    # 用 MediaPipe 在全图定位手，裁剪出紧贴手部的区域（RTMPose-Hand 期望手部裁剪）
    mp_full = mediapipe_hands(img)
    if not mp_full:
        print("MediaPipe 未在全图检出手，无法定位裁剪")
        return
    ref_full = mp_full[0]
    xs = [p[0] for p in ref_full]; ys = [p[1] for p in ref_full]
    bx1, by1, bx2, by2 = min(xs), min(ys), max(xs), max(ys)
    margin = 0.3 * max(bx2 - bx1, by2 - by1)
    bx1 = max(0, bx1 - margin); by1 = max(0, by1 - margin)
    bx2 = min(W, bx2 + margin); by2 = min(H, by2 + margin)
    hand_crop = img[int(by1):int(by2), int(bx1):int(bx2)].copy()
    ch, cw = hand_crop.shape[:2]
    print(f"手部裁剪: 原图({bx1:.0f},{by1:.0f})-({bx2:.0f},{by2:.0f})  裁剪尺寸 {cw}x{ch}\n")

    # MediaPipe 在手部裁剪上的基准
    mp_crop = mediapipe_hands(hand_crop)
    if not mp_crop:
        print("MediaPipe 未在手部裁剪上检出手")
        return
    ref = mp_crop[0]
    print(f"MediaPipe(手部裁剪) 检出 1 只手，{len(ref)} 个关键点")

    # RTMPose-Hand 在手部裁剪上
    sess = ort.InferenceSession(f"{MODEL_DIR}/rtmpose-hand-mmdeploy.onnx",
                                providers=["CPUExecutionProvider"])
    blob, scale, left, top, new_w, new_h = rtmpose_preprocess(hand_crop, 256, 256)
    rname = sess.get_inputs()[0].name
    hx, hy = sess.run(None, {rname: blob})
    my_kpts = decode_simcc(hx, hy, 256, 256, left, top, scale)
    print(f"RTMPose-Hand(手部裁剪) 输出 {len(my_kpts)} 个关键点\n")

    # 逐点对比（裁剪坐标系内）
    print("=== 逐点对比（RTMPose-Hand vs MediaPipe Hands，裁剪内像素距离）===")
    dists = []
    for i in range(21):
        dx = my_kpts[i][0] - ref[i][0]
        dy = my_kpts[i][1] - ref[i][1]
        d = float(np.hypot(dx, dy))
        dists.append(d)
        print(f"  kp{i:2d}: 我的=({my_kpts[i][0]:6.1f},{my_kpts[i][1]:6.1f}) "
              f"基准=({ref[i][0]:6.1f},{ref[i][1]:6.1f}) 距离={d:5.1f}px "
              f"conf={my_kpts[i][2]:.2f}")
    dists = np.array(dists)
    print(f"\n=== 汇总 ===")
    print(f"  平均距离: {dists.mean():.1f}px  最大: {dists.max():.1f}px  "
          f"中位: {np.median(dists):.1f}px")
    print(f"  裁剪尺寸 {cw}x{ch}，平均距离占比 {dists.mean()/max(cw,ch)*100:.1f}%")


if __name__ == "__main__":
    main()
