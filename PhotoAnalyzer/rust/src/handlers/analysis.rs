use axum::{extract::{Path as AxumPath, State}, Json};
use std::{path::Path, sync::Arc, time::Duration};

use crate::analysis::{analyze_one, canonical_path, is_image_file, normalize_path};
use crate::models::{AnalysisJob, AnalysisResult};
use crate::paths::FOLDER_CACHE_DIR_NAME;
use crate::services::{AnalysisJobUpdate, AppState};

#[derive(serde::Deserialize)]
pub struct StartAnalysisRequest {
    #[serde(default)]
    pub file_paths: Vec<String>,
    pub delay: Option<u64>,
}

#[derive(serde::Deserialize)]
pub struct StartFolderAnalysisRequest {
    pub dir_id: String,
    pub sub_path: Option<String>,
    pub recursive: Option<bool>,
    pub delay: Option<u64>,
}

pub async fn start_analysis(
    State(state): State<Arc<AppState>>,
    Json(body): Json<StartAnalysisRequest>,
) -> Result<Json<AnalysisJob>, (axum::http::StatusCode, &'static str)> {
    let valid_paths: Vec<String> = body
        .file_paths
        .into_iter()
        .filter(|p| Path::new(p).exists() && is_image_file(p))
        .collect();

    if valid_paths.is_empty() {
        return Err((axum::http::StatusCode::BAD_REQUEST, "没有有效的图片路径"));
    }

    let job = state.create_analysis_job(valid_paths.len());
    let state_clone = state.clone();
    let job_id = job.job_id.clone();
    let settings = state.get_settings();
    let delay_ms = body.delay.unwrap_or(settings.delay as u64);
    tokio::spawn(async move {
        run_analysis(state_clone, job_id, valid_paths, delay_ms).await;
    });

    Ok(Json(job))
}

pub async fn start_folder_analysis(
    State(state): State<Arc<AppState>>,
    Json(body): Json<StartFolderAnalysisRequest>,
) -> Result<Json<AnalysisJob>, (axum::http::StatusCode, &'static str)> {
    let entry = state
        .get_dir(&body.dir_id)
        .ok_or((axum::http::StatusCode::NOT_FOUND, "目录不存在"))?;

    let base = Path::new(&entry.path).to_path_buf();
    let target = body
        .sub_path
        .as_ref()
        .map(Path::new)
        .unwrap_or(base.as_path())
        .to_path_buf();

    if !target.exists() {
        return Err((axum::http::StatusCode::BAD_REQUEST, "路径不存在"));
    }

    let recursive = body.recursive.unwrap_or(true);
    let mut paths = Vec::new();

    if recursive {
        for entry in walkdir::WalkDir::new(&target).into_iter().filter_map(Result::ok) {
            let p = entry.path();
            if p.is_file() && is_image_file(p.to_string_lossy().as_ref()) {
                paths.push(p.to_string_lossy().to_string());
            }
        }
    } else {
        let read_dir = std::fs::read_dir(&target)
            .map_err(|_| (axum::http::StatusCode::BAD_REQUEST, "路径不存在"))?;
        for item in read_dir.filter_map(Result::ok) {
            let p = item.path();
            if p.is_file() && is_image_file(p.to_string_lossy().as_ref()) {
                paths.push(p.to_string_lossy().to_string());
            }
        }
    }

    if paths.is_empty() {
        return Err((axum::http::StatusCode::BAD_REQUEST, "目录下没有图片"));
    }

    if state.get_settings().storage_mode == "folder" {
        let _ = std::fs::create_dir_all(target.join(FOLDER_CACHE_DIR_NAME));
    }

    let job = state.create_analysis_job(paths.len());
    let state_clone = state.clone();
    let job_id = job.job_id.clone();
    let settings = state.get_settings();
    let delay_ms = body.delay.unwrap_or(settings.delay as u64);
    tokio::spawn(async move {
        run_analysis(state_clone, job_id, paths, delay_ms).await;
    });

    Ok(Json(job))
}

pub async fn get_analysis_job(
    State(state): State<Arc<AppState>>,
    AxumPath(job_id): AxumPath<String>,
) -> Result<Json<AnalysisJob>, (axum::http::StatusCode, &'static str)> {
    state
        .get_analysis_job(&job_id)
        .map(Json)
        .ok_or((axum::http::StatusCode::NOT_FOUND, "任务不存在"))
}

pub async fn cancel_analysis_job(
    State(state): State<Arc<AppState>>,
    AxumPath(job_id): AxumPath<String>,
) -> Result<Json<AnalysisJob>, (axum::http::StatusCode, &'static str)> {
    state
        .cancel_analysis_job(&job_id)
        .map(Json)
        .ok_or((axum::http::StatusCode::NOT_FOUND, "任务不存在"))
}

pub async fn list_results(
    State(state): State<Arc<AppState>>,
) -> Json<Vec<AnalysisResult>> {
    Json(state.list_results())
}

pub async fn get_result(
    State(state): State<Arc<AppState>>,
    AxumPath(file_path): AxumPath<String>,
) -> Result<Json<AnalysisResult>, (axum::http::StatusCode, &'static str)> {
    let target = normalize_path(&file_path);
    for r in state.list_results() {
        if normalize_path(&r.file_path) == target {
            return Ok(Json(r));
        }
    }
    Err((axum::http::StatusCode::NOT_FOUND, "结果不存在"))
}

async fn run_analysis(state: Arc<AppState>, job_id: String, paths: Vec<String>, delay_ms: u64) {
    if let Some(job) = state.get_analysis_job(&job_id) {
        if job.status == "canceled" {
            return;
        }
    }

    state.update_analysis_job(
        &job_id,
        AnalysisJobUpdate {
            status: Some("running".to_string()),
            progress: None,
            current_file: None,
            results: None,
            finished_at: None,
        },
    );

    let settings = state.get_settings();

    let mut all_results = Vec::new();
    for (idx, path) in paths.iter().enumerate() {
        if let Some(job) = state.get_analysis_job(&job_id) {
            if job.status == "canceled" {
                state.add_results(all_results.clone());
                state.update_analysis_job(
                    &job_id,
                    AnalysisJobUpdate {
                        status: Some("canceled".to_string()),
                        progress: Some(idx),
                        current_file: None,
                        results: Some(all_results),
                        finished_at: Some(chrono::Utc::now().to_rfc3339()),
                    },
                );
                return;
            }
        }

        let abs_path = canonical_path(path);
        let file_name = Path::new(path)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();

        state.update_analysis_job(
            &job_id,
            AnalysisJobUpdate {
                status: None,
                progress: Some(idx),
                current_file: Some(file_name.clone()),
                results: None,
                finished_at: None,
            },
        );

        let result = if Path::new(path).exists() {
            if settings.api_key.is_empty() {
                AnalysisResult {
                    file_path: abs_path.clone(),
                    file_name,
                    success: false,
                    error: Some("未配置 API Key，请先在设置页保存 api_key/base_url/model".to_string()),
                    data: None,
                    reasoning: None,
                }
            } else {
                let api_key = settings.api_key.clone();
                let base_url = settings.base_url.clone();
                let model = settings.model.clone();
                let max_image_dim = settings.max_image_dim;
                let path_owned = abs_path.clone();
                let file_name_owned = file_name.clone();

                match tokio::task::spawn_blocking(move || {
                    analyze_one(
                        &api_key,
                        &base_url,
                        &model,
                        &path_owned,
                        &file_name_owned,
                        max_image_dim,
                    )
                })
                .await
                {
                    Ok(result) => result,
                    Err(e) => AnalysisResult {
                        file_path: abs_path.clone(),
                        file_name,
                        success: false,
                        error: Some(format!("分析任务执行失败: {}", e)),
                        data: None,
                        reasoning: None,
                    },
                }
            }
        } else {
            AnalysisResult {
                file_path: abs_path,
                file_name,
                success: false,
                error: Some("文件不存在".to_string()),
                data: None,
                reasoning: None,
            }
        };

        all_results.push(result);
        if delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        }
    }

    if let Some(job) = state.get_analysis_job(&job_id) {
        if job.status == "canceled" {
            state.add_results(all_results.clone());
            state.update_analysis_job(
                &job_id,
                AnalysisJobUpdate {
                    status: Some("canceled".to_string()),
                    progress: Some(all_results.len()),
                    current_file: None,
                    results: Some(all_results),
                    finished_at: Some(chrono::Utc::now().to_rfc3339()),
                },
            );
            return;
        }
    }

    state.add_results(all_results.clone());
    state.update_analysis_job(
        &job_id,
        AnalysisJobUpdate {
            status: Some("completed".to_string()),
            progress: Some(paths.len()),
            current_file: None,
            results: Some(all_results),
            finished_at: Some(chrono::Utc::now().to_rfc3339()),
        },
    );
}
