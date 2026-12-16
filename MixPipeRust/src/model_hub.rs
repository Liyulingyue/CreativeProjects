#![allow(unused_imports, dead_code)]
use anyhow::Context;
use std::path::PathBuf;

const MODELSCOPE_BASE: &str = "https://www.modelscope.cn/models/Liyulingyue/mixpipe-rs-model-hub/resolve/master";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelType {
    RtmDet,
    RtmPose,
    MoveNet,
    MediaPipeFace,
    Classifier,
    Segmenter,
    Embedder,
    Stylizer,
    Animal,
    TextEmbedder,
    Ner,
    Ocr,
    Hair,
    Depth,
    Language,
    Blendshape,
    Audio,
    Summarizer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoseVariant {
    Body,
    Face,
    Hand,
    WholeBody,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PretrainedModel {
    RtmDetTiny,
    RtmPoseBody,
    RtmPoseFace,
    RtmPoseHand,
    RtmPoseWholeBody,
    MoveNetSinglePoseLightning,
    MoveNetSinglePoseThunder,
    MoveNetMultiPoseLightning,
    MediaPipeFaceDetectionFullRange,
    MediaPipeFaceDetectionShortRange,
    MediaPipeFaceLandmark,
    // 阶段二
    MobileNetV3Small,
    U2Net,
    // 阶段三
    MobileNetV3Embed,
    ClipViTB32Embed,
    FaceStylizer,
    AnimalLandmarker,
    TextEmbedderModel,
    TextClassifierModel,
    TextNerModel,
    // 阶段五：全量对齐 MediaPipe
    OcrDet,            // PP-OCRv5 mobile 文本检测
    OcrRec,            // PP-OCRv5 mobile 文本识别
    HairSegmenter,     // SegFormer 人脸解析（含头发）
    DepthEstimator,    // MiDaS 小模型 深度估计
    LanguageIdentifier, // XLM-RoBERTa 语言识别
    FaceBlendshapesModel, // ARKit 人脸 blendshape（ResNet-18，51 表情系数）
    // 阶段六：音频模态
    AudioClassifierModel, // YAMNet 音频分类（521 类）
    AudioEmbedderModel,   // YAMNet 音频嵌入（1024 维）
    TextSummarizerModel,  // T5-small 文本摘要（seq2seq 生成）
}

impl PretrainedModel {
    pub fn model_type(&self) -> ModelType {
        match self {
            PretrainedModel::RtmDetTiny => ModelType::RtmDet,
            PretrainedModel::RtmPoseBody
            | PretrainedModel::RtmPoseFace
            | PretrainedModel::RtmPoseHand
            | PretrainedModel::RtmPoseWholeBody => ModelType::RtmPose,
            PretrainedModel::MoveNetSinglePoseLightning
            | PretrainedModel::MoveNetSinglePoseThunder
            | PretrainedModel::MoveNetMultiPoseLightning => ModelType::MoveNet,
            PretrainedModel::MediaPipeFaceDetectionFullRange
            | PretrainedModel::MediaPipeFaceDetectionShortRange
            | PretrainedModel::MediaPipeFaceLandmark => ModelType::MediaPipeFace,
            PretrainedModel::MobileNetV3Small => ModelType::Classifier,
            PretrainedModel::U2Net => ModelType::Segmenter,
            PretrainedModel::MobileNetV3Embed => ModelType::Embedder,
            PretrainedModel::ClipViTB32Embed => ModelType::Embedder,
            PretrainedModel::FaceStylizer => ModelType::Stylizer,
            PretrainedModel::AnimalLandmarker => ModelType::Animal,
            PretrainedModel::TextEmbedderModel => ModelType::TextEmbedder,
            PretrainedModel::TextClassifierModel => ModelType::Classifier,
            PretrainedModel::TextNerModel => ModelType::Ner,
            PretrainedModel::OcrDet | PretrainedModel::OcrRec => ModelType::Ocr,
            PretrainedModel::HairSegmenter => ModelType::Hair,
            PretrainedModel::DepthEstimator => ModelType::Depth,
            PretrainedModel::LanguageIdentifier => ModelType::Language,
            PretrainedModel::FaceBlendshapesModel => ModelType::Blendshape,
            PretrainedModel::AudioClassifierModel | PretrainedModel::AudioEmbedderModel => ModelType::Audio,
            PretrainedModel::TextSummarizerModel => ModelType::Summarizer,
        }
    }

    pub fn pose_variant(&self) -> Option<PoseVariant> {
        match self {
            PretrainedModel::RtmPoseBody => Some(PoseVariant::Body),
            PretrainedModel::RtmPoseFace => Some(PoseVariant::Face),
            PretrainedModel::RtmPoseHand => Some(PoseVariant::Hand),
            PretrainedModel::RtmPoseWholeBody => Some(PoseVariant::WholeBody),
            _ => None,
        }
    }

    pub fn filename(&self) -> &'static str {
        match self {
            PretrainedModel::RtmDetTiny => "rtmdet-tiny-mmdeploy.onnx",
            PretrainedModel::RtmPoseBody => "rtmpose-tiny-mmdeploy.onnx",
            PretrainedModel::RtmPoseFace => "rtmpose-face-mmdeploy.onnx",
            PretrainedModel::RtmPoseHand => "rtmpose-hand-mmdeploy.onnx",
            PretrainedModel::RtmPoseWholeBody => "rtmpose-wholebody-mmdeploy.onnx",
            PretrainedModel::MoveNetSinglePoseLightning => "movenet_singlepose_lightning.onnx",
            PretrainedModel::MoveNetSinglePoseThunder => "movenet_singlepose_thunder.onnx",
            PretrainedModel::MoveNetMultiPoseLightning => "movenet_multipose_lightning.onnx",
            PretrainedModel::MediaPipeFaceDetectionFullRange => "mediapipe_face_detection_full_range.onnx",
            PretrainedModel::MediaPipeFaceDetectionShortRange => "mediapipe_face_detection_short_range.onnx",
            PretrainedModel::MediaPipeFaceLandmark => "mediapipe_face_landmark.onnx",
            PretrainedModel::MobileNetV3Small => "mobilenetv3_small.onnx",
            PretrainedModel::U2Net => "u2net.onnx",
            PretrainedModel::MobileNetV3Embed => "mobilenetv3_embed.onnx",
            PretrainedModel::ClipViTB32Embed => "clip_vit_b32_embed.onnx",
            PretrainedModel::FaceStylizer => "face_stylizer.onnx",
            PretrainedModel::AnimalLandmarker => "rtm_animal.onnx",
            PretrainedModel::TextEmbedderModel => "text_embed.onnx",
            PretrainedModel::TextClassifierModel => "text_classifier.onnx",
            PretrainedModel::TextNerModel => "text_ner.onnx",
            PretrainedModel::OcrDet => "ppocr_det.onnx",
            PretrainedModel::OcrRec => "ppocr_rec.onnx",
            PretrainedModel::HairSegmenter => "hair_seg.onnx",
            PretrainedModel::DepthEstimator => "midas_depth.onnx",
            PretrainedModel::LanguageIdentifier => "lang_detect.onnx",
            PretrainedModel::FaceBlendshapesModel => "face_blendshapes.onnx",
            PretrainedModel::AudioClassifierModel | PretrainedModel::AudioEmbedderModel => "yamnet.onnx",
            PretrainedModel::TextSummarizerModel => "text_sum_enc.onnx",
        }
    }

    /// 分类模型的类别名文件名（仅分类模型有）。
    pub fn labels_filename(&self) -> Option<&'static str> {
        match self {
            PretrainedModel::MobileNetV3Small => Some("mobilenetv3_labels.txt"),
            _ => None,
        }
    }

    /// 分词器文件名（文本嵌入/分类模型有）。
    pub fn tokenizer_filename(&self) -> Option<&'static str> {
        match self {
            PretrainedModel::TextEmbedderModel => Some("text_tokenizer.json"),
            PretrainedModel::TextClassifierModel => Some("text_classifier_tokenizer.json"),
            PretrainedModel::TextNerModel => Some("text_ner_tokenizer.json"),
            PretrainedModel::LanguageIdentifier => Some("lang_tokenizer.json"),
            _ => None,
        }
    }

    pub fn url(&self) -> String {
        format!("{}/{}", MODELSCOPE_BASE, self.filename())
    }
}

pub fn get_cache_dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|p| p.join("mixpipe").join("models"))
}

pub fn get_model_path(model: PretrainedModel) -> Option<PathBuf> {
    get_cache_dir().map(|p| p.join(model.filename()))
}

/// 异步下载模型到本地缓存（仅原生目标可用；Web/WASM 无文件系统，由浏览器 fetch 加载）。
#[cfg(not(target_arch = "wasm32"))]
pub async fn download_model(model: PretrainedModel) -> anyhow::Result<PathBuf> {
    let cache_dir = get_cache_dir()
        .context("Cannot find local data directory")?;

    let model_path = cache_dir.join(model.filename());

    if model_path.exists() {
        println!("Using cached model: {:?}", model_path);
        return Ok(model_path);
    }

    std::fs::create_dir_all(&cache_dir)
        .context("Failed to create cache directory")?;

    println!("Downloading {} from ModelScope...", model.filename());
    println!("URL: {}", model.url());

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
        .build()
        .context("Failed to build HTTP client")?;

    let response = client.get(&model.url())
        .send()
        .await
        .context("Failed to download model")?;

    if !response.status().is_success() {
        anyhow::bail!("Download failed with status: {}", response.status());
    }

    let bytes = response.bytes().await
        .context("Failed to read response body")?;

    println!(
        "Downloaded {:.1} MB, saving to cache...",
        bytes.len() as f64 / 1_048_576.0
    );

    std::fs::write(&model_path, &bytes)
        .context("Failed to write model to cache")?;

    println!("Model saved to: {:?}", model_path);
    Ok(model_path)
}

/// Web/WASM 占位：浏览器环境由 onnxruntime-web 通过 fetch 直接加载模型，
/// 不走本地文件缓存。此函数在 wasm 下不可用，返回错误提示。
#[cfg(target_arch = "wasm32")]
pub async fn download_model(_model: PretrainedModel) -> anyhow::Result<PathBuf> {
    anyhow::bail!("download_model is not available on Web/WASM; load models via browser fetch")
}

/// 同步下载模型到本地缓存（仅原生目标可用；Web/WASM 无文件系统）。
#[cfg(not(target_arch = "wasm32"))]
pub fn download_model_blocking(model: PretrainedModel) -> anyhow::Result<PathBuf> {
    let cache_dir = get_cache_dir()
        .context("Cannot find local data directory")?;

    let model_path = cache_dir.join(model.filename());

    if model_path.exists() {
        println!("Using cached model: {:?}", model_path);
        return Ok(model_path);
    }

    std::fs::create_dir_all(&cache_dir)
        .context("Failed to create cache directory")?;

    println!("Downloading {} from ModelScope...", model.filename());
    println!("URL: {}", model.url());

    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
        .build()
        .context("Failed to build HTTP client")?;

    let mut response = client.get(&model.url())
        .send()
        .context("Failed to download model")?;

    if !response.status().is_success() {
        anyhow::bail!("Download failed with status: {}", response.status());
    }

    let mut file =
        std::fs::File::create(&model_path).context("Failed to create model file")?;

    use std::io::copy;
    let total_bytes =
        copy(&mut response, &mut file).context("Failed to copy response to file")?;

    println!(
        "Downloaded {:.1} MB, saved to {:?}",
        total_bytes as f64 / 1_048_576.0,
        model_path
    );
    Ok(model_path)
}

/// Web/WASM 占位：浏览器环境由 onnxruntime-web 通过 fetch 直接加载模型。
#[cfg(target_arch = "wasm32")]
pub fn download_model_blocking(_model: PretrainedModel) -> anyhow::Result<PathBuf> {
    anyhow::bail!("download_model_blocking is not available on Web/WASM; load models via browser fetch")
}

/// 按文件名从 ModelScope 下载任意文件到缓存目录（用于 labels / tokenizer / 外部数据等辅助文件）。
/// 与 `download_model_blocking` 同源，URL 按文件名拼接。
#[cfg(not(target_arch = "wasm32"))]
pub fn download_file_by_name(name: &str) -> anyhow::Result<PathBuf> {
    let cache_dir = get_cache_dir().context("Cannot find local data directory")?;
    let dest = cache_dir.join(name);
    if dest.exists() {
        return Ok(dest);
    }
    std::fs::create_dir_all(&cache_dir).context("Failed to create cache directory")?;

    let url = format!("{}/{}", MODELSCOPE_BASE, name);
    println!("Downloading {} ...", name);
    println!("URL: {}", url);

    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
        .build()
        .context("Failed to build HTTP client")?;

    let mut response = client.get(&url).send().context("Failed to download file")?;
    if !response.status().is_success() {
        anyhow::bail!("Download failed with status: {}", response.status());
    }

    let mut file = std::fs::File::create(&dest).context("Failed to create file")?;
    use std::io::copy;
    let _total = copy(&mut response, &mut file).context("Failed to copy response to file")?;

    println!("File saved to: {:?}", dest);
    Ok(dest)
}

/// Web/WASM 占位：浏览器环境通过 fetch 加载。
#[cfg(target_arch = "wasm32")]
pub fn download_file_by_name(_name: &str) -> anyhow::Result<PathBuf> {
    anyhow::bail!("download_file_by_name is not available on Web/WASM; load files via browser fetch")
}
