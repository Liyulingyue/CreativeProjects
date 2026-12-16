"""MediaPipe 同任务耗时对比：在本机跑 MediaPipe Tasks，与 MixPipeRust 对比。

用法：.venv/bin/python tools/benchmark_mediapipe.py
"""
import time
import numpy as np
from PIL import Image
import mediapipe as mp
from mediapipe.tasks import python
from mediapipe.tasks.python import vision

MP_DIR = "/home/liyulingyue/.local/share/mixpipe/models/mp_models"
IMG = "testdata/person1.jpg"
RUNS = 5


def bench(detect_fn):
    detect_fn()  # warmup
    t0 = time.perf_counter()
    for _ in range(RUNS):
        detect_fn()
    return (time.perf_counter() - t0) / RUNS * 1000


def main():
    img = np.array(Image.open(IMG).convert("RGB"))
    mp_img = mp.Image(image_format=mp.ImageFormat.SRGB, data=img)
    print(f"输入图: {img.shape[1]}x{img.shape[0]} | 每任务 {RUNS} 次平均\n")

    results = {}

    try:
        opts = vision.FaceDetectorOptions(
            base_options=python.BaseOptions(model_asset_path=f"{MP_DIR}/mp_face_detector.tflite"),
            running_mode=vision.RunningMode.IMAGE,
            min_detection_confidence=0.5,
        )
        fd = vision.FaceDetector.create_from_options(opts)
        results["Face Detection"] = bench(lambda: fd.detect(mp_img))
        fd.close()
    except Exception as e:
        results["Face Detection"] = f"ERR {str(e)[:50]}"

    try:
        opts = vision.FaceLandmarkerOptions(
            base_options=python.BaseOptions(model_asset_path=f"{MP_DIR}/mp_face_landmarker.task"),
            running_mode=vision.RunningMode.IMAGE,
            num_faces=1, min_face_detection_confidence=0.5,
        )
        fl = vision.FaceLandmarker.create_from_options(opts)
        results["Face Landmarker"] = bench(lambda: fl.detect(mp_img))
        fl.close()
    except Exception as e:
        results["Face Landmarker"] = f"ERR {str(e)[:50]}"

    try:
        opts = vision.HandLandmarkerOptions(
            base_options=python.BaseOptions(model_asset_path=f"{MP_DIR}/mp_hand_landmarker.task"),
            running_mode=vision.RunningMode.IMAGE,
            num_hands=2, min_hand_detection_confidence=0.5, min_hand_presence_confidence=0.5,
        )
        hl = vision.HandLandmarker.create_from_options(opts)
        results["Hand Landmarker"] = bench(lambda: hl.detect(mp_img))
        hl.close()
    except Exception as e:
        results["Hand Landmarker"] = f"ERR {str(e)[:50]}"

    try:
        opts = vision.PoseLandmarkerOptions(
            base_options=python.BaseOptions(model_asset_path=f"{MP_DIR}/mp_pose_landmarker.task"),
            running_mode=vision.RunningMode.IMAGE,
            num_poses=1, min_pose_detection_confidence=0.5, min_pose_presence_confidence=0.5,
        )
        pl = vision.PoseLandmarker.create_from_options(opts)
        results["Pose Landmarker"] = bench(lambda: pl.detect(mp_img))
        pl.close()
    except Exception as e:
        results["Pose Landmarker"] = f"ERR {str(e)[:50]}"

    try:
        opts = vision.ObjectDetectorOptions(
            base_options=python.BaseOptions(model_asset_path=f"{MP_DIR}/mp_object_detector.tflite"),
            running_mode=vision.RunningMode.IMAGE,
            max_results=5, score_threshold=0.3,
        )
        od = vision.ObjectDetector.create_from_options(opts)
        results["Object Detector"] = bench(lambda: od.detect(mp_img))
        od.close()
    except Exception as e:
        results["Object Detector"] = f"ERR {str(e)[:50]}"

    print("=== MediaPipe 本机实测（CPU）===")
    for k, v in results.items():
        if isinstance(v, float):
            print(f"  {k:<22} {v:>8.2f} ms/次")
        else:
            print(f"  {k:<22} {v}")


if __name__ == "__main__":
    main()
