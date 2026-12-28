//! 「找相似照片」：以图搜图。
//!
//! 和去重管线的嵌入阶段共用同一份特征缓存 —— 这里建好索引，
//! 去重那边就不用再算一遍。
//!
//! 索引落在照片目录下的 `.photoanalyzer/embeddings/`（folder 模式），
//! 和去重阶段、评分结果（`results.json`）放在一起，搬家也跟着走。
//!
//! 搜索本身是纯查表：把索引里的特征全读出来算余弦相似度，
//! 按相似度降序取前 N 个。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::Json;

use crate::dedup::embedding::{self, Backend, EmbeddingModel};
use crate::models::{SimilarItem, SimilarSearchResponse, SimilarityJob};
use crate::paths::FOLDER_CACHE_DIR_NAME;
use crate::services::{AppState, SimilarityJobUpdate};

/// 默认返回多少条。
const DEFAULT_LIMIT: usize = 60;

// ------------------------------------------------------------------ 建索引

#[derive(serde::Deserialize)]
pub struct IndexRequest {
    /// 要索引哪些目录（dir_id）。不填就是所有已添加的目录。
    #[serde(rename = "dir_ids")]
    pub dir_ids: Option<Vec<String>>,
    /// 用哪个模型。不填就用设置里 embedding 阶段配的那个。
    pub model: Option<String>,
}

pub async fn start_similarity_index(
    State(state): State<Arc<AppState>>,
    Json(body): Json<IndexRequest>,
) -> Result<Json<SimilarityJob>, (StatusCode, String)> {
    let settings = state.get_settings();
    let model = resolve_model(body.model.as_deref(), &settings);

    // 要索引哪些目录
    let dirs: Vec<PathBuf> = match &body.dir_ids {
        Some(ids) if !ids.is_empty() => ids
            .iter()
            .filter_map(|id| state.get_dir(id))
            .map(|d| PathBuf::from(d.path))
            .collect(),
        _ => state.list_dirs().into_iter().map(|d| PathBuf::from(d.path)).collect(),
    };

    if dirs.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "没有可索引的目录".to_string()));
    }

    let files = collect_image_files(&dirs);
    if files.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "目录下没有图片".to_string()));
    }

    let job = state.create_similarity_job(files.len(), model.id());
    let job_id = job.job_id.clone();
    let state_clone = state.clone();

    // 特征提取要解码大图 + 跑 ONNX 推理，是 CPU 密集型阻塞操作，
    // 绝不能直接跑在 tokio worker 上。
    tokio::task::spawn_blocking(move || {
        run_index_job(state_clone, job_id, files, model);
    });

    Ok(Json(job))
}

fn run_index_job(
    state: Arc<AppState>,
    job_id: String,
    files: Vec<PathBuf>,
    model: EmbeddingModel,
) {
    state.update_similarity_job(
        &job_id,
        SimilarityJobUpdate {
            status: Some("running".to_string()),
            stage: Some("加载模型…".to_string()),
            processed: None,
            cached: None,
            failed: None,
            finished_at: None,
        },
    );

    // 模型文件缺失时这里会下载。CLIP 那个 351MB 可能要几分钟，
    // 状态先摆出去，别让用户以为卡死了。
    let backend = match Backend::load(model) {
        Ok(b) => b,
        Err(e) => {
            state.update_similarity_job(
                &job_id,
                SimilarityJobUpdate {
                    status: Some("failed".to_string()),
                    stage: Some(format!("模型加载失败: {}", e)),
                    processed: None,
                    cached: None,
                    failed: None,
                    finished_at: Some(chrono::Utc::now().to_rfc3339()),
                },
            );
            return;
        }
    };

    // 按目录分组，每组写自己的 .photoanalyzer/embeddings/
    let mut by_dir: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    for f in files {
        let base = f
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        by_dir.entry(base).or_default().push(f);
    }

    let mut processed = 0usize;
    let mut cached = 0usize;
    let mut failed = 0usize;

    for (dir, group) in by_dir {
        // 缓存放在这一组照片的公共祖先下 —— 和去重管线一致。
        let root = crate::dedup::common_ancestor(&group).unwrap_or_else(|| dir.clone());
        let stats = embedding::build_index(&root, &group, model, &backend);

        processed += stats.total();
        cached += stats.cached;
        failed += stats.failed;

        state.update_similarity_job(
            &job_id,
            SimilarityJobUpdate {
                status: None,
                stage: Some(format!("提取特征 {}/{}", processed, processed + failed)),
                processed: Some(processed),
                cached: Some(cached),
                failed: Some(failed),
                finished_at: None,
            },
        );
    }

    state.update_similarity_job(
        &job_id,
        SimilarityJobUpdate {
            status: Some("completed".to_string()),
            stage: Some("完成".to_string()),
            processed: Some(processed),
            cached: Some(cached),
            failed: Some(failed),
            finished_at: Some(chrono::Utc::now().to_rfc3339()),
        },
    );
}

pub async fn get_similarity_job(
    State(state): State<Arc<AppState>>,
    AxumPath(job_id): AxumPath<String>,
) -> Result<Json<SimilarityJob>, (StatusCode, String)> {
    state
        .get_similarity_job(&job_id)
        .map(Json)
        .ok_or((StatusCode::NOT_FOUND, "任务不存在".to_string()))
}

// ------------------------------------------------------------------ 搜索

#[derive(serde::Deserialize)]
pub struct SearchRequest {
    /// 查询图
    pub path: String,
    /// 用哪个模型。不填就用设置里 embedding 阶段配的那个。
    pub model: Option<String>,
    /// 相似度阈值。不填就用模型/设置里的默认值。
    pub threshold: Option<f32>,
    /// 最多返回几条
    pub limit: Option<usize>,
    /// 只在这个目录里找。不填就是所有已添加的目录。
    #[serde(rename = "dir_id")]
    pub dir_id: Option<String>,
}

pub async fn search_similar(
    State(state): State<Arc<AppState>>,
    Json(body): Json<SearchRequest>,
) -> Result<Json<SimilarSearchResponse>, (StatusCode, String)> {
    let settings = state.get_settings();
    let model = resolve_model(body.model.as_deref(), &settings);
    let threshold = resolve_threshold(body.threshold, model, &settings);
    let limit = body.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, 1000);

    // 搜索范围
    let roots: Vec<PathBuf> = match &body.dir_id {
        Some(id) => state
            .get_dir(id)
            .map(|d| vec![PathBuf::from(d.path)])
            .ok_or((StatusCode::NOT_FOUND, "目录不存在".to_string()))?,
        None => state.list_dirs().into_iter().map(|d| PathBuf::from(d.path)).collect(),
    };

    let query_path = PathBuf::from(&body.path);
    if !query_path.is_file() {
        return Err((StatusCode::BAD_REQUEST, "查询图不存在".to_string()));
    }

    // 读索引 + 算查询图 —— 都是阻塞操作。
    let roots_for_task = roots.clone();
    let query_for_task = query_path.clone();

    let result = tokio::task::spawn_blocking(move || {
        search_blocking(&roots_for_task, &query_for_task, model, threshold, limit)
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("搜索任务失败: {}", e)))?;

    match result {
        Ok(resp) => Ok(Json(resp)),
        Err(e) => Err((StatusCode::INTERNAL_SERVER_ERROR, e)),
    }
}

fn search_blocking(
    roots: &[PathBuf],
    query_path: &Path,
    model: EmbeddingModel,
    threshold: f32,
    limit: usize,
) -> Result<SimilarSearchResponse, String> {
    // 索引可能在好几个目录的 .photoanalyzer 下（嵌套目录结构）
    let embedding_dirs = embedding::find_embedding_dirs(roots);
    let query_str = query_path.to_string_lossy().to_string();

    let found = embedding::search_similar(&embedding_dirs, query_path, model, threshold, limit)?;

    let results: Vec<SimilarItem> = found
        .hits
        .iter()
        .map(|(path, similarity)| build_item(path, *similarity as f64))
        .collect();

    Ok(SimilarSearchResponse {
        query: build_item(&query_str, 1.0),
        model: model.id().to_string(),
        threshold: threshold as f64,
        scanned: found.scanned,
        results,
    })
}

fn build_item(path: &str, similarity: f64) -> SimilarItem {
    let p = Path::new(path);
    SimilarItem {
        path: path.to_string(),
        file_name: p
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default(),
        thumbnail_url: Some(format!("/api/thumbnails?path={}", encode_uri(path))),
        file_size: std::fs::metadata(p).map(|m| m.len()).unwrap_or(0),
        similarity,
    }
}

fn encode_uri(input: &str) -> String {
    let mut result = String::new();
    for c in input.chars() {
        match c {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | '~' => result.push(c),
            _ => {
                for byte in c.to_string().as_bytes() {
                    result.push_str(&format!("%{:02X}", byte));
                }
            }
        }
    }
    result
}

// ------------------------------------------------------------------ 工具

/// 收集要索引的图片文件。
fn collect_image_files(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for dir in dirs {
        for entry in walkdir::WalkDir::new(dir)
            .into_iter()
            .filter_entry(|e| e.file_name().to_string_lossy() != FOLDER_CACHE_DIR_NAME)
            .filter_map(|e| e.ok())
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let is_img = path
                .extension()
                .map(|e| crate::dedup::family::is_image_ext(&e.to_string_lossy()))
                .unwrap_or(false);
            if is_img {
                files.push(path.to_path_buf());
            }
        }
    }
    files.sort();
    files
}

/// 模型 id 解析：请求里指定的优先，否则用设置里 embedding 阶段配的，
/// 再否则用小模型默认档。
fn resolve_model(requested: Option<&str>, settings: &crate::models::AppSettings) -> EmbeddingModel {
    if let Some(id) = requested {
        if let Some(m) = EmbeddingModel::from_id(id) {
            return m;
        }
    }
    for stage in &settings.dedup_stages {
        if stage.type_field == "embedding" {
            if let Some(id) = stage.params.get("model").and_then(|v| v.as_str()) {
                if let Some(m) = EmbeddingModel::from_id(id) {
                    return m;
                }
            }
        }
    }
    EmbeddingModel::MobileNet
}

/// 阈值：请求里指定的优先，否则设置里 embedding 阶段配的，
/// 再否则用模型自己的默认档。
fn resolve_threshold(
    requested: Option<f32>,
    model: EmbeddingModel,
    settings: &crate::models::AppSettings,
) -> f32 {
    if let Some(t) = requested {
        return t.clamp(-1.0, 1.0);
    }
    for stage in &settings.dedup_stages {
        if stage.type_field == "embedding" {
            if let Some(t) = stage.params.get("threshold").and_then(|v| v.as_f64()) {
                return t.clamp(-1.0, 1.0) as f32;
            }
        }
    }
    model.default_threshold()
}
