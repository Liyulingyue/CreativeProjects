use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirEntry {
    pub id: String,
    pub path: String,
    pub name: String,
    #[serde(rename = "added_at")]
    pub added_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileNode {
    pub name: String,
    pub path: String,
    #[serde(rename = "is_dir")]
    pub is_dir: bool,
    pub size: u64,
    pub modified: String,
    #[serde(rename = "thumbnail_url", skip_serializing_if = "Option::is_none")]
    pub thumbnail_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowseResult {
    #[serde(rename = "current_path")]
    pub current_path: String,
    #[serde(rename = "parent_path", skip_serializing_if = "Option::is_none")]
    pub parent_path: Option<String>,
    pub items: Vec<FileNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhotoAnalysis {
    pub score: u32,
    pub style: String,
    pub caption: String,
    #[serde(rename = "main_objects")]
    pub main_objects: Vec<String>,
    pub blurry: String,
    pub comments: String,
    pub recommendations: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysisResult {
    #[serde(rename = "file_path")]
    pub file_path: String,
    #[serde(rename = "file_name")]
    pub file_name: String,
    pub success: bool,
    pub error: Option<String>,
    pub data: Option<PhotoAnalysis>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysisJob {
    #[serde(rename = "job_id")]
    pub job_id: String,
    pub status: String,
    pub total: usize,
    pub progress: usize,
    #[serde(rename = "current_file", skip_serializing_if = "Option::is_none")]
    pub current_file: Option<String>,
    pub results: Vec<AnalysisResult>,
    #[serde(rename = "created_at")]
    pub created_at: String,
    #[serde(rename = "finished_at", skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DedupGroup {
    #[serde(rename = "group_id")]
    pub group_id: String,
    pub items: Vec<DedupItem>,
    pub representative: Option<String>,
    pub stage: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DedupItem {
    pub path: String,
    #[serde(rename = "file_name")]
    pub file_name: String,
    #[serde(rename = "thumbnail_url", skip_serializing_if = "Option::is_none")]
    pub thumbnail_url: Option<String>,
    #[serde(rename = "file_size")]
    pub file_size: u64,
    pub similarity: f64,
    pub metadata: HashMap<String, serde_json::Value>,
    pub siblings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DedupJob {
    #[serde(rename = "job_id")]
    pub job_id: String,
    pub status: String,
    #[serde(rename = "total_files")]
    pub total_files: usize,
    #[serde(rename = "groups_count")]
    pub groups_count: usize,
    pub groups: Vec<DedupGroup>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    #[serde(rename = "dir_id", skip_serializing_if = "Option::is_none")]
    pub dir_id: Option<String>,
    #[serde(rename = "dir_path", skip_serializing_if = "Option::is_none")]
    pub dir_path: Option<String>,
    #[serde(rename = "created_at")]
    pub created_at: String,
    #[serde(rename = "finished_at", skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
}

/// 一条「相似照片」搜索结果。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimilarItem {
    pub path: String,
    #[serde(rename = "file_name")]
    pub file_name: String,
    #[serde(rename = "thumbnail_url", skip_serializing_if = "Option::is_none")]
    pub thumbnail_url: Option<String>,
    #[serde(rename = "file_size")]
    pub file_size: u64,
    /// 与查询图的余弦相似度，0~1
    pub similarity: f64,
}

/// 「找相似照片」的搜索结果。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimilarSearchResponse {
    /// 查询图自身
    pub query: SimilarItem,
    /// 用的哪个模型
    pub model: String,
    /// 生效的相似度阈值
    pub threshold: f64,
    /// 参与比较的特征总数（索引里有的）
    pub scanned: usize,
    /// 按相似度降序
    pub results: Vec<SimilarItem>,
}

/// 下载嵌入模型的任务。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelJob {
    #[serde(rename = "job_id")]
    pub job_id: String,
    pub status: String,
    /// 模型 id
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    /// 模型文件最终位置
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(rename = "file_size", skip_serializing_if = "Option::is_none")]
    pub file_size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(rename = "created_at")]
    pub created_at: String,
    #[serde(rename = "finished_at", skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
}

/// 建立嵌入索引的任务。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimilarityJob {
    #[serde(rename = "job_id")]
    pub job_id: String,
    pub status: String,
    #[serde(rename = "total_files")]
    pub total_files: usize,
    /// 已处理（含缓存命中）
    pub processed: usize,
    /// 缓存命中、没重新算的数量
    pub cached: usize,
    /// 解码或推理失败的数量
    pub failed: usize,
    /// 用的哪个模型
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    #[serde(rename = "created_at")]
    pub created_at: String,
    #[serde(rename = "finished_at", skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DedupStageConfig {
    #[serde(rename = "type")]
    pub type_field: String,
    pub enabled: bool,
    #[serde(default)]
    pub params: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(rename = "api_key")]
    pub api_key: String,
    #[serde(rename = "base_url")]
    pub base_url: String,
    pub model: String,
    pub delay: u32,
    #[serde(rename = "storage_mode")]
    pub storage_mode: String,
    #[serde(rename = "dedup_stages")]
    pub dedup_stages: Vec<DedupStageConfig>,
    /// 上传前把长边压到这个像素上限。
    ///
    /// - `None`（默认）→ 不预设，直接发原图；请求失败时再重试缩小
    /// - `Some(n)`     → 发送前检查，长边超过 `n` 就先压缩
    ///
    /// 有些视觉模型接口吃不下大图（实测 10MB 的 base64 请求会让服务端挂住），
    /// 这时把它设成 1536 之类的值即可。
    #[serde(rename = "max_image_dim", default, skip_serializing_if = "Option::is_none")]
    pub max_image_dim: Option<u32>,
    /// 嵌入模型文件的位置，键是模型 id（`mobilenet` / `clip`）。
    ///
    /// 值可以是**文件**也可以是**目录**：
    /// - 目录 → 取 `<目录>/<模型标准文件名>`
    /// - 文件 → 直接用它
    ///
    /// 配了就会优先用配的那个；配的文件不存在就退回默认行为
    /// （mixpipe 的缓存目录 `%LOCALAPPDATA%\mixpipe\models`，缺文件时自动下载）。
    ///
    /// 用途：模型几百 MB，有些网络环境下载不动或者不想让程序自己下，
    /// 可以自己先放到任意位置再指过来。
    #[serde(
        rename = "embedding_model_paths",
        default,
        skip_serializing_if = "HashMap::is_empty"
    )]
    pub embedding_model_paths: HashMap<String, String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            base_url: "https://api.minimaxi.com/v1".to_string(),
            model: "MiniMax-M3".to_string(),
            delay: 1000,
            storage_mode: "folder".to_string(),
            max_image_dim: None,
            embedding_model_paths: HashMap::new(),
            dedup_stages: vec![
                DedupStageConfig {
                    type_field: "exif".to_string(),
                    enabled: true,
                    params: serde_json::json!({"time_window": 5}),
                },
                DedupStageConfig {
                    type_field: "phash".to_string(),
                    enabled: true,
                    params: serde_json::json!({"threshold": 5}),
                },
                DedupStageConfig {
                    type_field: "embedding".to_string(),
                    enabled: false,
                    // 小模型默认档：MobileNetV3 的嵌入模型只有 3.7MB，
                    // CLIP 那个 351MB 留给需要更强语义判别时手动切。
                    //
                    // 阈值必须和 `EmbeddingModel::default_threshold()` 一致 ——
                    // 这里写死的是 MobileNet 的默认档 0.90。
                    // （曾经两边不一致：这里是 0.80、那边是 0.90，
                    //   没有 settings.json 时就按 0.80 跑，聚类会松一大截。）
                    params: serde_json::json!({"model": "mobilenet", "threshold": 0.90}),
                },
            ],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stats {
    #[serde(rename = "total_photos")]
    pub total_photos: usize,
    #[serde(rename = "analyzed_photos")]
    pub analyzed_photos: usize,
    #[serde(rename = "duplicate_groups")]
    pub duplicate_groups: usize,
    pub directories: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsEntry {
    pub name: String,
    pub path: String,
    #[serde(rename = "is_dir")]
    pub is_dir: bool,
    #[serde(rename = "children_count", skip_serializing_if = "Option::is_none")]
    pub children_count: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsBrowseResult {
    #[serde(rename = "current_path")]
    pub current_path: String,
    #[serde(rename = "parent_path", skip_serializing_if = "Option::is_none")]
    pub parent_path: Option<String>,
    pub entries: Vec<FsEntry>,
    pub home: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsSuggestResult {
    pub suggestions: Vec<FsEntry>,
    pub partial: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThumbnailJob {
    #[serde(rename = "job_id")]
    pub job_id: String,
    pub status: String,
    pub total: usize,
    pub progress: usize,
    pub completed: usize,
    pub failed: usize,
    #[serde(rename = "current_file", skip_serializing_if = "Option::is_none")]
    pub current_file: Option<String>,
    #[serde(rename = "created_at")]
    pub created_at: String,
    #[serde(rename = "finished_at", skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
}
