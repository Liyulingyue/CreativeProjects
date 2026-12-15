# MixPipeRust 模型推理性能 Benchmark

本文档记录 MixPipeRust 全部模型在参考硬件上的 CPU 推理耗时，供选型与性能评估参考。

## 测试环境

| 项 | 值 |
|----|----|
| CPU | Intel Core Ultra 5 125H |
| 内存 | 22 GB |
| GPU | 无（纯 CPU 推理） |
| ONNX Runtime 后端 | CPU（ort `ndarray`，未启用 CUDA EP） |
| 操作系统 | Linux |

## 测试方法

- **输入**：图像 1280×1939（`testdata/person1.jpg`），文本一句（`"Barack Obama was born in Hawaii and worked at the White House."`）。
- **计时**：每个模型预热 1 次后循环 **5 次**，取平均单次耗时。
- **口径**：耗时包含**预处理 + ONNX 推理 + 后处理**（即 `infer` / `run` 调用的完整耗时，不含模型加载与图像解码）。
- **流水线**：`Pipeline` / `HandPipeline` 为端到端（检测→裁剪→姿态→坐标回映），含多模型串联。

## 复跑方式

```bash
cargo run --release --example benchmark
```

示例源码：[examples/benchmark.rs](../examples/benchmark.rs)，覆盖全部 19 个模型变体 + 2 个流水线。

## 实测结果

### 检测 / 姿态

| 模型 | 耗时 (ms/次) |
|------|------------:|
| RtmDetTiny（多类检测） | 85.28 |
| RtmPoseWholeBody（133 点） | 16.81 |
| RtmPoseBody（17 点） | 4.82 |
| RtmPoseFace（68 点） | 19.12 |
| RtmPoseHand（21 点） | 17.72 |

### MoveNet

| 模型 | 耗时 (ms/次) |
|------|------------:|
| SinglePoseLightning | 4.60 |
| SinglePoseThunder | 11.92 |
| MultiPoseLightning | 15.71 |

### 人脸

| 模型 | 耗时 (ms/次) |
|------|------------:|
| MediaPipeFaceDetection FullRange | 5.18 |
| MediaPipeFaceDetection ShortRange | 1.95 |
| MediaPipeFaceLandmark（468 点） | 2.59 |

### 分类 / 分割 / 嵌入 / 风格化 / 动物

| 模型 | 耗时 (ms/次) |
|------|------------:|
| MobileNetV3Small（分类 1000 类） | 5.43 |
| U2Net（人像分割） | 310.16 |
| MobileNetV3Embed（576 维） | 3.03 |
| ClipViTB32Embed（512 维） | 33.22 |
| FaceStylizer（AnimeGANv2） | 977.27 |
| AnimalLandmarker（17 点） | 18.40 |

### 文本

| 模型 | 耗时 (ms/次) |
|------|------------:|
| TextEmbedder（384 维） | 3.61 |
| TextClassifier（top-1） | 18.48 |
| TextNer（NER） | 18.84 |

### 流水线（端到端）

| 流水线 | 耗时 (ms/次) |
|--------|------------:|
| Pipeline（检测 + WholeBody） | 126.18 |
| HandPipeline（两段式手部） | 197.53 |

## 性能分析

### 快速档（< 20 ms，适合实时 / 流式）

姿态类（RtmPose 全系）、MoveNet 全系、人脸检测/关键点、图像分类、图像/文本嵌入、文本分类/NER、AnimalLandmarker。这些模型在 CPU 上即可满足实时或准实时需求。

### 中速档（20 ~ 100 ms）

RtmDetTiny（多类检测，85 ms）、AnimalLandmarker（18 ms）、文本分类/NER（约 18 ms）。适合单帧处理或低频调用。

### 慢速档（> 100 ms，适合离线）

- **FaceStylizer（977 ms）**：AnimeGANv2 生成式模型，计算量最大，CPU 上偏慢，建议离线批处理。
- **U2Net（310 ms）**：分割网络，全图逐像素推理，CPU 上较慢。

### 流水线

- `Pipeline`（检测 + WholeBody）约 126 ms，主要耗时在 RtmDet 检测（85 ms）。
- `HandPipeline`（两段式手部）约 198 ms，为检测 + WholeBody + Hand 精修的多模型串联。

## 备注

- 以上均为 **CPU 推理**结果。当前参考机器无 GPU；若启用 ort CUDA EP（GPU 后端），重模型（FaceStylizer、U2Net、ClipViTB32Embed 等）预计有数量级提升，轻量模型提升相对有限。
- 耗时与输入分辨率、文本长度、CPU 负载相关，本数据为特定输入下的参考值，实际以复跑为准。
- 模型加载时间未计入（仅计推理）；首次加载含 ONNX Runtime 初始化与图优化，耗时较长，建议常驻复用。
