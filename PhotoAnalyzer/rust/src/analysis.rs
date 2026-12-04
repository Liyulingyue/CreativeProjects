//! 照片分析核心逻辑。
//!
//! 这一层不依赖 axum / HTTP，HTTP handler 与 CLI 共用同一份实现，
//! 保证两种入口的评分结果、重试策略、错误语义完全一致。

use std::path::{Path, PathBuf};
use std::time::Duration;

use image::imageops::FilterType;
use openaijsonwrapper::{
    ChatOptions, ContentPart, Message, MessageContent, OpenAIClientBuilder, OpenAIJsonWrapper,
};
use serde_json::json;

use crate::models::{AnalysisResult, PhotoAnalysis};

const MAX_RETRIES: usize = 3;
const RETRY_DELAY_MS: u64 = 5000;
const MIN_RESIZE_DIM: u32 = 100;
/// 预设压缩尺寸的下限，太小的值没有意义
const MIN_UPLOAD_DIM: u32 = 256;
/// 压缩后 JPEG 的质量
const UPLOAD_JPEG_QUALITY: u8 = 88;

/// 模型被要求输出的 JSON 结构。
pub fn build_target_structure() -> serde_json::Value {
    json!({
        "score": "int, 0-100, 代表照片质量评分",
        "style": "str, 照片风格描述",
        "caption": "str, 用中文写一句话，不超过 30 字",
        "main_objects": "list[str], 至少 2 个主要物体",
        "blurry": "str, 照片是否模糊，'模糊'、'略微模糊'、'清晰' 三选一",
        "comments": "str, 对照片的详细评价，至少 50 字",
        "recommendations": "str, 对拍摄者的改进建议，至少 30 字"
    })
}

/// 分析单张照片，阻塞调用。
///
/// `max_image_dim` 为 `Some(n)` 时，发送前会把长边超过 `n` 的图压缩到 `n`；
/// 为 `None` 时直接发原图，只有请求失败才在重试里逐步缩小。
///
/// 失败时返回 `success: false` 的结果而不 panic，便于批处理继续。
pub fn analyze_one(
    api_key: &str,
    base_url: &str,
    model: &str,
    path: &str,
    file_name: &str,
    max_image_dim: Option<u32>,
) -> AnalysisResult {
    let client = OpenAIClientBuilder::new(api_key.to_string())
        .base_url(base_url.to_string())
        .build();
    let wrapper = OpenAIJsonWrapper::new(
        Box::new(client),
        model,
        Some(build_target_structure()),
        Some(vec![
            "照片的评价评分需要基于照片的清晰度、构图、色彩和主题等因素综合评定。",
            "请确保输出的 JSON 严格符合指定的结构和类型要求。",
        ]),
        Some("你是一名专业的旅行照片分析师，擅长从图片中分析出丰富的细节和信息。"),
    );

    // 配置了尺寸上限时，先按需压缩；没配置就直接发原图。
    let mut temp_paths: Vec<PathBuf> = Vec::new();
    let original_path = match prepare_upload_image(Path::new(path), max_image_dim) {
        Some(compressed) => {
            let p = compressed.to_string_lossy().to_string();
            temp_paths.push(compressed);
            p
        }
        None => path.to_string(),
    };
    let mut current_path = original_path.clone();
    let mut last_error: Option<String> = None;
    let mut last_reasoning: String = String::new();

    for attempt in 0..MAX_RETRIES {
        let messages = build_messages(&current_path);

        match wrapper.chat(messages, ChatOptions::default()) {
            Ok(chat_result) => {
                if !chat_result.reasoning.is_empty() {
                    last_reasoning = chat_result.reasoning.clone();
                }

                if let Some(data_value) = chat_result.data {
                    let result = build_success_result(
                        path,
                        file_name,
                        data_value,
                        &chat_result.reasoning,
                    );
                    cleanup_temp(&temp_paths);
                    return result;
                }

                let err = chat_result
                    .error
                    .clone()
                    .unwrap_or_else(|| "模型未返回结构化 JSON".to_string());
                last_error = Some(err.clone());
                let action = handle_failure(
                    &err,
                    &mut current_path,
                    &original_path,
                    &mut temp_paths,
                );

                match action {
                    RetryAction::GiveUp => break,
                    RetryAction::ContinueImmediate => continue,
                    RetryAction::SleepAndRetry => {
                        if attempt + 1 < MAX_RETRIES {
                            std::thread::sleep(Duration::from_millis(RETRY_DELAY_MS));
                            continue;
                        }
                    }
                }
            }
            Err(e) => {
                last_error = Some(e.clone());
                let action = handle_failure(
                    &e,
                    &mut current_path,
                    &original_path,
                    &mut temp_paths,
                );

                match action {
                    RetryAction::GiveUp => break,
                    RetryAction::ContinueImmediate => continue,
                    RetryAction::SleepAndRetry => {
                        if attempt + 1 < MAX_RETRIES {
                            std::thread::sleep(Duration::from_millis(RETRY_DELAY_MS));
                            continue;
                        }
                    }
                }
            }
        }
    }

    cleanup_temp(&temp_paths);
    AnalysisResult {
        file_path: path.to_string(),
        file_name: file_name.to_string(),
        success: false,
        error: last_error.or(Some("分析失败".to_string())),
        data: None,
        reasoning: if last_reasoning.is_empty() {
            None
        } else {
            Some(last_reasoning)
        },
    }
}

pub fn build_messages(path: &str) -> Vec<Message> {
    vec![Message {
        role: "user".to_string(),
        content: MessageContent::Array(vec![
            ContentPart::Text {
                part_type: "text".to_string(),
                text: "请仔细观察这张图片，按指定 JSON 结构输出。".to_string(),
            },
            ContentPart::ImagePath {
                part_type: "image_path".to_string(),
                image_path: path.to_string(),
            },
        ]),
    }]
}

pub fn build_success_result(
    path: &str,
    file_name: &str,
    data_value: serde_json::Value,
    reasoning: &str,
) -> AnalysisResult {
    match serde_json::from_value::<PhotoAnalysis>(data_value) {
        Ok(data) => AnalysisResult {
            file_path: path.to_string(),
            file_name: file_name.to_string(),
            success: true,
            error: None,
            data: Some(data),
            reasoning: if reasoning.is_empty() {
                None
            } else {
                Some(reasoning.to_string())
            },
        },
        Err(e) => AnalysisResult {
            file_path: path.to_string(),
            file_name: file_name.to_string(),
            success: false,
            error: Some(format!("模型返回结构解析失败: {}", e)),
            data: None,
            reasoning: if reasoning.is_empty() {
                None
            } else {
                Some(reasoning.to_string())
            },
        },
    }
}

#[derive(Debug)]
pub enum RetryAction {
    /// 已成功缩小，立即用新图重试（不 sleep）。
    ContinueImmediate,
    /// 用当前（原图）路径重试，需要 sleep 后再试。
    SleepAndRetry,
    /// 无法继续挽救，放弃。
    GiveUp,
}

pub fn handle_failure(
    err_msg: &str,
    current_path: &mut String,
    original_path: &str,
    temp_paths: &mut Vec<PathBuf>,
) -> RetryAction {
    // 体积相关的错误，或请求根本没发出去（大包被服务端掐断/挂住），
    // 都直接缩一半重试，比原样重试更有意义。
    let lower = err_msg.to_lowercase();
    let should_shrink = lower.contains("exceeds size")
        || lower.contains("error sending request")
        || lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("connection");

    if should_shrink {
        match resize_image_half(Path::new(current_path.as_str())) {
            Some(resized) => {
                *current_path = resized.to_string_lossy().to_string();
                if !temp_paths.contains(&resized) {
                    temp_paths.push(resized);
                }
                RetryAction::ContinueImmediate
            }
            None => RetryAction::GiveUp,
        }
    } else {
        if *current_path != original_path {
            *current_path = original_path.to_string();
        }
        RetryAction::SleepAndRetry
    }
}

/// 配置了尺寸上限时，把长边超限的图压缩到上限。
///
/// 返回 `None` 表示不需要压缩（没配置上限，或原图本来就在限制内）。
///
/// 临时文件写到系统临时目录，不污染用户的照片目录。
pub fn prepare_upload_image(path: &Path, max_dim: Option<u32>) -> Option<PathBuf> {
    let limit = max_dim.filter(|d| *d >= MIN_UPLOAD_DIM)?;

    let img = image::open(path).ok()?;
    let (w, h) = (img.width(), img.height());
    let long_edge = w.max(h);
    if long_edge <= limit {
        return None;
    }

    let scale = limit as f32 / long_edge as f32;
    let new_w = ((w as f32 * scale).round() as u32).max(1);
    let new_h = ((h as f32 * scale).round() as u32).max(1);
    let resized = img.resize_exact(new_w, new_h, FilterType::Lanczos3);

    let temp_path = upload_temp_path(path)?;
    let file = std::fs::File::create(&temp_path).ok()?;
    let mut writer = std::io::BufWriter::new(file);
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(
        &mut writer,
        UPLOAD_JPEG_QUALITY,
    );
    encoder.encode_image(&resized).ok()?;
    Some(temp_path)
}

/// 上传压缩图的临时路径，按原图路径做哈希，避免并发/重复时互相覆盖。
fn upload_temp_path(path: &Path) -> Option<PathBuf> {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let mut hasher = DefaultHasher::new();
    path.to_string_lossy().hash(&mut hasher);
    let dir = std::env::temp_dir().join("photoanalyzer_upload");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join(format!("{:016x}.jpg", hasher.finish())))
}

/// 把图片缩小一半，返回临时文件路径。用于绕过模型的体积上限。
///
/// 临时文件写到系统临时目录 —— 以前是写在原图旁边（`xxx.half.jpg`），
/// 会污染用户的照片文件夹，而且中途崩溃会留下垃圾文件。
pub fn resize_image_half(path: &Path) -> Option<PathBuf> {
    let img = image::open(path).ok()?;
    let (w, h) = (img.width(), img.height());
    let new_w = w / 2;
    let new_h = h / 2;
    if new_w < MIN_RESIZE_DIM || new_h < MIN_RESIZE_DIM {
        return None;
    }
    let resized = img.resize(new_w, new_h, FilterType::Lanczos3);

    let temp_path = upload_temp_path(path)?;
    let file = std::fs::File::create(&temp_path).ok()?;
    let mut writer = std::io::BufWriter::new(file);
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(
        &mut writer,
        UPLOAD_JPEG_QUALITY,
    );
    encoder.encode_image(&resized).ok()?;
    Some(temp_path)
}

pub fn cleanup_temp(paths: &[PathBuf]) {
    for p in paths {
        let _ = std::fs::remove_file(p);
    }
}

/// 支持的图片扩展名。
pub fn is_image_file(path: &str) -> bool {
    let ext = Path::new(path)
        .extension()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tiff"
    )
}

/// 路径归一化，仅用于比较，不用于显示。
pub fn normalize_path(path: &str) -> String {
    let replaced = strip_windows_verbatim_prefix(path).replace('/', "\\");
    #[cfg(windows)]
    {
        replaced.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        replaced
    }
}

pub fn strip_windows_verbatim_prefix(path: &str) -> String {
    if let Some(stripped) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{}", stripped);
    }
    if let Some(stripped) = path.strip_prefix(r"\\?\") {
        return stripped.to_string();
    }
    path.to_string()
}

/// 解析绝对路径（去掉 Windows 的 `\\?\` 前缀），失败时回退到原路径。
pub fn canonical_path(path: &str) -> String {
    std::fs::canonicalize(path)
        .map(|p| strip_windows_verbatim_prefix(&p.to_string_lossy()))
        .unwrap_or_else(|_| path.to_string())
}
