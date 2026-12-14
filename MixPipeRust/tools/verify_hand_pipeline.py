"""两段式 Hand 流水线的 Python 校验脚本。

用 onnxruntime 复现 Rust 端 HandPipeline 的完整逻辑（rtmdet 检人 → 裁剪人体 →
wholebody 定位手部 → 手部 bbox → 裁剪手 → hand 精修 → 两级坐标回映），
并以 MediaPipe Hands 作为基准（oracle）对比关键点，重点验证：

1. WholeBody 133 关键点中手部索引（91-111 / 112-132）是否正确；
2. 两级坐标回映（手裁剪坐标 → 人体裁剪坐标 → 原图坐标）数值是否正确；
3. 最终手部关键点是否落在真实手部区域（与 MediaPipe 对比）。

预处理严格复刻 Rust（src/models/rtmdet.rs、rtmpose.rs）的逐字节逻辑。
"""
import sys
import numpy as np
import onnxruntime as ort
import mediapipe as mp
from mediapipe.tasks import python as mpt
from mediapipe.tasks.python import vision
from PIL import Image

HAND_LANDMARKER_TASK = "/home/liyulingyue/Codes/CreativeProjects/MixPipeRust/tools/models/hand_landmarker.task"

MODEL_DIR = "/home/liyulingyue/.local/share/mixpipe/models"

# WholeBody 133 关键点中左右手的索引区间（mmpose 标准布局）
LEFT_HAND = range(91, 112)
RIGHT_HAND = range(112, 133)

MEAN = np.array([123.675, 116.28, 103.53], dtype=np.float32)
STD = np.array([58.395, 57.12, 57.375], dtype=np.float32)


# ---------- 预处理（严格复刻 Rust） ----------

def resize_to_fit(img, input_h, input_w, pad_val):
    """与 Rust preprocess 一致：等比缩放 + 居中填充，最近邻采样。"""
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


def rtmdet_preprocess(img):
    padded, scale, left, top, new_w, new_h = resize_to_fit(img, 640, 640, 0)
    flat = padded.reshape(-1, 3).astype(np.float32)
    # 复刻 Rust rtmdet.rs 通道序
    blob = np.stack([
        (flat[:, 2] - MEAN[0]) / STD[0],
        (flat[:, 1] - MEAN[1]) / STD[1],
        (flat[:, 0] - MEAN[2]) / STD[2],
    ], axis=-1).reshape(1, 3, 640, 640)
    return blob, scale, left, top, new_w, new_h


def rtmpose_preprocess(img, input_h, input_w):
    padded, scale, left, top, new_w, new_h = resize_to_fit(img, input_h, input_w, 114)
    flat = padded.reshape(-1, 3).astype(np.float32)
    # 复刻 Rust rtmpose.rs 通道序
    blob = np.stack([
        (flat[:, 0] - MEAN[2]) / STD[2],
        (flat[:, 1] - MEAN[1]) / STD[1],
        (flat[:, 2] - MEAN[0]) / STD[0],
    ], axis=-1).reshape(1, 3, input_h, input_w)
    return blob, scale, left, top, new_w, new_h


# ---------- 解码（复刻 Rust） ----------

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
        conf = float(np.sqrt(max(xs * ys, 0.0)) )
        conf = min(max(conf, 0.0), 1.0)
        kpts.append((x, y, conf))
    return kpts


def decode_rtmdet(dets, labels, left, top, new_w, new_h, W, H, score_thresh=0.3):
    # dets: (N, 5), labels: (N,)
    out = []
    for i in range(dets.shape[0]):
        x1, y1, x2, y2, score = dets[i]
        label = int(labels[i])
        if score > score_thresh:
            ox1 = (x1 - left) / new_w * W
            oy1 = (y1 - top) / new_h * H
            ox2 = (x2 - left) / new_w * W
            oy2 = (y2 - top) / new_h * H
            out.append({"bbox": [ox1, oy1, ox2, oy2], "score": float(score), "label": label})
    # NMS
    out.sort(key=lambda d: -d["score"])
    keep = []
    while out:
        best = out.pop(0)
        keep.append(best)
        out = [d for d in out if iou(best["bbox"], d["bbox"]) <= 0.65]
    return keep


def iou(a, b):
    x1 = max(a[0], b[0]); y1 = max(a[1], b[1])
    x2 = min(a[2], b[2]); y2 = min(a[3], b[3])
    inter = max(0.0, x2 - x1) * max(0.0, y2 - y1)
    ua = (a[2] - a[0]) * (a[3] - a[1]) + (b[2] - b[0]) * (b[3] - b[1]) - inter
    return inter / ua if ua > 0 else 0.0


# ---------- 模型加载 ----------

def load_model(name):
    return ort.InferenceSession(f"{MODEL_DIR}/{name}", providers=["CPUExecutionProvider"])


def crop(img, bbox):
    x1, y1, x2, y2 = bbox
    x1 = max(0, int(x1)); y1 = max(0, int(y1))
    x2 = min(img.shape[1], int(x2)); y2 = min(img.shape[0], int(y2))
    if x2 <= x1 or y2 <= y1:
        return None
    return img[y1:y2, x1:x2].copy()


def hand_bbox(kpts, crop_w, crop_h):
    if not kpts:
        return None
    xs = [k[0] for k in kpts]; ys = [k[1] for k in kpts]
    x1 = min(xs); y1 = min(ys); x2 = max(xs); y2 = max(ys)
    margin = 0.2 * max(x2 - x1, y2 - y1, 1.0)
    bbox = [
        max(0.0, x1 - margin),
        max(0.0, y1 - margin),
        min(crop_w, x2 + margin),
        min(crop_h, y2 + margin),
    ]
    if bbox[2] > bbox[0] and bbox[3] > bbox[1]:
        return bbox
    return None


# ---------- 两段式流水线 ----------

def run_hand_pipeline(rtmdet, wholebody, hand_pose, img):
    H, W = img.shape[:2]
    blob, scale, left, top, new_w, new_h = rtmdet_preprocess(img)
    rname = rtmdet.get_inputs()[0].name
    dets, labels = rtmdet.run(None, {rname: blob})
    dets = decode_rtmdet(dets[0], labels[0], left, top, new_w, new_h, W, H, score_thresh=0.1)
    print(f"  RTMDet 检测到 {len(dets)} 个目标（多类，不限定 person）")
    for d in dets:
        print(f"    label={d['label']} score={d['score']:.2f} bbox={[round(v,1) for v in d['bbox']]}")

    hands = []
    for det in dets:
        # 第一段：裁剪人体 → WholeBody
        person_crop = crop(img, det["bbox"])
        if person_crop is None:
            continue
        wb_blob, wscale, wleft, wtop, _, _ = rtmpose_preprocess(person_crop, 256, 192)
        wname = wholebody.get_inputs()[0].name
        wb_x, wb_y = wholebody.run(None, {wname: wb_blob})
        wb_kpts = decode_simcc(wb_x, wb_y, 256, 192, wleft, wtop, wscale)

        # 验证手部索引：打印两组 21 点的紧凑性
        for name, rng in [("left(91-111)", LEFT_HAND), ("right(112-132)", RIGHT_HAND)]:
            sub = wb_kpts[rng.start:rng.stop]
            xs = [k[0] for k in sub]; ys = [k[1] for k in sub]
            bw = max(xs) - min(xs); bh = max(ys) - min(ys)
            cx = (min(xs) + max(xs)) / 2; cy = (min(ys) + max(ys)) / 2
            print(f"    WholeBody {name}: 手部裁剪内 bbox={bw:.0f}x{bh:.0f} 中心=({cx:.0f},{cy:.0f}) "
                  f"(人体裁剪 {person_crop.shape[1]}x{person_crop.shape[0]})")

        # 第二段：每只手
        for rng in [LEFT_HAND, RIGHT_HAND]:
            hand_kpts_crop = wb_kpts[rng.start:rng.stop]
            hb = hand_bbox(hand_kpts_crop, person_crop.shape[1], person_crop.shape[0])
            if hb is None:
                continue
            hand_crop = crop(person_crop, hb)
            if hand_crop is None:
                continue
            h_blob, hscale, hleft, htop, _, _ = rtmpose_preprocess(hand_crop, 256, 256)
            hname = hand_pose.get_inputs()[0].name
            hx, hy = hand_pose.run(None, {hname: h_blob})
            refined = decode_simcc(hx, hy, 256, 256, hleft, htop, hscale)
            # 两级回映
            adjusted = [
                (k[0] + hb[0] + det["bbox"][0], k[1] + hb[1] + det["bbox"][1], k[2])
                for k in refined
            ]
            hb_orig = [hb[0] + det["bbox"][0], hb[1] + det["bbox"][1],
                       hb[2] + det["bbox"][0], hb[3] + det["bbox"][1]]
            hands.append({"bbox": hb_orig, "kpts": adjusted})
    return hands


# ---------- MediaPipe 基准 ----------

def mediapipe_hands(img):
    base_options = mpt.BaseOptions(model_asset_path=HAND_LANDMARKER_TASK)
    options = vision.HandLandmarkerOptions(
        base_options=base_options,
        running_mode=vision.RunningMode.IMAGE,
        num_hands=4,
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
                xs = [p[0] for p in pts]; ys = [p[1] for p in pts]
                out.append({"bbox": [min(xs), min(ys), max(xs), max(ys)], "kpts": pts})
    return out


def match_hands(my_hands, mp_hands):
    """按中心点最近匹配，报告 bbox 中心距离与关键点平均距离。"""
    if not my_hands or not mp_hands:
        return
    print(f"  我的流水线检出 {len(my_hands)} 只手，MediaPipe 检出 {len(mp_hands)} 只手")
    used = set()
    for mh in my_hands:
        mcx = (mh["bbox"][0] + mh["bbox"][2]) / 2
        mcy = (mh["bbox"][1] + mh["bbox"][3]) / 2
        best = None; bestd = 1e9
        for i, gh in enumerate(mp_hands):
            if i in used:
                continue
            gcx = (gh["bbox"][0] + gh["bbox"][2]) / 2
            gcy = (gh["bbox"][1] + gh["bbox"][3]) / 2
            d = abs(mcx - gcx) + abs(mcy - gcy)
            if d < bestd:
                bestd = d; best = i
        if best is not None and bestd < 80:
            used.add(best)
            gh = mp_hands[best]
            # 关键点平均距离（按索引对齐，两者均为 wrist+4指×4）
            dists = [np.hypot(mh["kpts"][i][0] - gh["kpts"][i][0],
                              mh["kpts"][i][1] - gh["kpts"][i][1])
                     for i in range(min(21, len(gh["kpts"])))]
            print(f"    匹配手: bbox中心距离={bestd:.1f}px  关键点均值距离={np.mean(dists):.1f}px  "
                  f"最大={np.max(dists):.1f}px")
        else:
            print(f"    手({mcx:.0f},{mcy:.0f}) 未匹配到 MediaPipe 手（最近 {bestd:.0f}px）")


def main():
    img_path = sys.argv[1] if len(sys.argv) > 1 else \
        "/home/liyulingyue/Codes/CreativeProjects/MixPipeRust/testdata/zidane.jpg"
    img = np.array(Image.open(img_path).convert("RGB"))
    H, W = img.shape[:2]
    print(f"图像: {img_path}  尺寸 {W}x{H}\n")

    rtmdet = load_model("rtmdet-tiny-mmdeploy.onnx")
    wholebody = load_model("rtmpose-wholebody-mmdeploy.onnx")
    hand_pose = load_model("rtmpose-hand-mmdeploy.onnx")

    print("=== MediaPipe 基准手部 ===")
    mp_hands = mediapipe_hands(img)
    for i, h in enumerate(mp_hands):
        print(f"  手{i}: bbox={[round(v,1) for v in h['bbox']]}")

    print("\n=== 我的两段式 ONNX 流水线 ===")
    my_hands = run_hand_pipeline(rtmdet, wholebody, hand_pose, img)
    for i, h in enumerate(my_hands):
        print(f"  手{i}: bbox={[round(v,1) for v in h['bbox']]} 关键点数={len(h['kpts'])}")

    print("\n=== 与 MediaPipe 对比 ===")
    match_hands(my_hands, mp_hands)


if __name__ == "__main__":
    main()
