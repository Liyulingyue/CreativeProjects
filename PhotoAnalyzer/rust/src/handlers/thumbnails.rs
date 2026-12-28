use axum::{
    body::Bytes,
    extract::{Path as AxumPath, Query},
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use image::imageops::FilterType;
use once_cell::sync::Lazy;
use parking_lot::RwLock;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use tokio::sync::RwLock as AsyncRwLock;
use crate::models::ThumbnailJob;
use crate::paths::thumbs_dir;

static THUMB_CACHE: Lazy<RwLock<HashMap<String, String>>> =
    Lazy::new(|| RwLock::new(HashMap::new()));

static THUMB_JOBS: Lazy<AsyncRwLock<HashMap<String, ThumbnailJob>>> =
    Lazy::new(|| AsyncRwLock::new(HashMap::new()));

/// 默认缩略图边长（列表/网格用）。
const THUMBNAIL_SIZE: u32 = 200;
/// 允许请求的最大边长。
///
/// 对比视图需要看清画质，200px 放大会糊；但也不能直接给原图 ——
/// 6960×4640 的照片浏览器解码一张约 129MB，一个 21 张的组会到 2.7GB，
/// 标签页必崩。所以给一个「够看清又不炸」的中间尺寸。
const MAX_THUMBNAIL_SIZE: u32 = 2400;

/// 缩略图缓存文件名。
///
/// **必须带尺寸后缀** —— 同一个文件可能要缓存 200px（列表）和 1600px
/// （对比视图）两种尺寸，不带后缀会互相覆盖。
///
/// 写入端（批量任务）和读取端（`get_thumbnail`）必须用同一个函数，
/// 否则两边名字对不上，生成的缩略图永远读不出来。
fn thumb_file_name(stem: &str, file_size: u64, target_size: u32) -> String {
    format!("{}_{}_{}.jpg", stem, file_size, target_size)
}

/// 旧版缩略图文件名（没有尺寸后缀）。
///
/// 只在只缓存 200px 的老版本里出现过，读取端做兼容回退用。
fn legacy_thumb_file_name(stem: &str, file_size: u64) -> String {
    format!("{}_{}.jpg", stem, file_size)
}

/// 在缓存目录里找某个尺寸的缩略图文件。
///
/// 写入端和读取端**必须**共用这个查找逻辑 —— 之前写入端写
/// `{stem}_{size}.jpg`、读取端找 `{stem}_{size}_{target}.jpg`，
/// 两边对不上，缩略图生成了也读不出来，界面上只剩占位符。
///
/// 找不到时返回新命名（批量任务该写到这个名字）。
fn resolve_thumbnail_file(
    thumb_dir: &Path,
    path: &Path,
    target_size: u32,
) -> (PathBuf, Option<PathBuf>) {
    let file_size = path.metadata().map(|m| m.len()).unwrap_or(0);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("thumb")
        .to_string();

    let current = thumb_dir.join(thumb_file_name(&stem, file_size, target_size));
    if current.exists() {
        return (current.clone(), Some(current));
    }

    // 回退到旧版命名的缓存文件。老版本只缓存 200px 一种尺寸，
    // 所以只对默认尺寸回退 —— 拿 200px 的图冒充 1600px 会糊得没法看。
    if target_size == THUMBNAIL_SIZE {
        let legacy = thumb_dir.join(legacy_thumb_file_name(&stem, file_size));
        if legacy.exists() {
            return (legacy.clone(), Some(legacy));
        }
    }

    (current, None)
}

pub async fn get_thumbnail(
    Query(params): Query<ThumbnailQuery>,
) -> Result<impl IntoResponse, impl IntoResponse> {
    let path = Path::new(&params.path);

    if !path.exists() || !path.is_file() {
        return Err((StatusCode::NOT_FOUND, "文件不存在"));
    }

    if !is_supported_image(path) {
        return Err((StatusCode::BAD_REQUEST, "不支持的图片格式"));
    }

    if params
        .full
        .as_deref()
        .map(is_truthy_flag)
        .unwrap_or(false)
    {
        let content_type = image_media_type(path);
        return read_file_response(path, content_type)
            .ok_or((StatusCode::INTERNAL_SERVER_ERROR, "读取原图失败"));
    }

    // 请求的边长，夹在 [1, MAX] 之间
    let target_size = params
        .size
        .unwrap_or(THUMBNAIL_SIZE)
        .clamp(1, MAX_THUMBNAIL_SIZE);

    // 缓存键要带上尺寸 —— 不同尺寸是不同文件，不能互相覆盖
    let cache_key = format!("thumb_{}_{}", &params.path, target_size);
    if let Some(cached_path) = THUMB_CACHE.read().get(&cache_key).cloned() {
        let cached = PathBuf::from(cached_path);
        if cached.exists() {
            if let Some(resp) = read_file_response(&cached, "image/jpeg") {
                return Ok(resp);
            }
        }
    }

    let thumb_dir = thumbs_dir();
    let _ = std::fs::create_dir_all(&thumb_dir);

    // 找已缓存的缩略图（找不到就返回该写到的路径）
    let (thumb_path, cached) = resolve_thumbnail_file(&thumb_dir, path, target_size);
    if let Some(cached) = cached {
        THUMB_CACHE
            .write()
            .insert(cache_key, cached.to_string_lossy().to_string());
        return read_file_response(&cached, "image/jpeg")
            .ok_or((StatusCode::INTERNAL_SERVER_ERROR, "读取缓存缩略图失败"));
    }

    // 大尺寸是按需的（对比视图点开才要），直接同步生成。
    // 200px 的默认尺寸保持原有行为：没生成过就返回 204，让前端走批量任务。
    if target_size != THUMBNAIL_SIZE {
        // 解码 32MP 原图 + 缩放 + 编码要几秒，是 CPU 密集型阻塞操作。
        // 绝不能直接跑在 tokio worker 上（会阻塞整个运行时，
        // 并发请求一多服务就卡住）—— 丢到阻塞线程池。
        let src = path.to_path_buf();
        let dst = thumb_path.clone();
        let size = target_size;
        let generated = tokio::task::spawn_blocking(move || {
            generate_thumbnail_sync(&src, &dst, size)
        })
        .await;

        match generated {
            Ok(Ok(())) => {
                THUMB_CACHE
                    .write()
                    .insert(cache_key, thumb_path.to_string_lossy().to_string());
                return read_file_response(&thumb_path, "image/jpeg")
                    .ok_or((StatusCode::INTERNAL_SERVER_ERROR, "读取缩略图失败"));
            }
            _ => return Err((StatusCode::INTERNAL_SERVER_ERROR, "生成大图失败")),
        }
    }

    Ok(Response::builder()
        .status(StatusCode::NO_CONTENT)
        .body(axum::body::Body::empty())
        .unwrap())
}

#[derive(serde::Deserialize)]
pub struct ThumbnailQuery {
    path: String,
    full: Option<String>,
    /// 缩略图长边像素。不传则用默认的 200。
    size: Option<u32>,
}

#[derive(serde::Deserialize)]
pub struct StartThumbnailBatchRequest {
    paths: Vec<String>,
}

pub async fn start_thumbnail_batch(
    Json(req): Json<StartThumbnailBatchRequest>,
) -> Result<Json<ThumbnailJob>, (StatusCode, &'static str)> {
    let valid_paths: Vec<String> = req
        .paths
        .into_iter()
        .filter(|p| Path::new(p).exists() && is_supported_image(Path::new(p)))
        .collect();

    if valid_paths.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "没有有效的图片路径"));
    }

    let job_id = uuid::Uuid::new_v4().to_string();
    let job = ThumbnailJob {
        job_id: job_id.clone(),
        status: "pending".to_string(),
        total: valid_paths.len(),
        progress: 0,
        completed: 0,
        failed: 0,
        current_file: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        finished_at: None,
    };

    {
        let mut jobs = THUMB_JOBS.write().await;
        jobs.insert(job_id.clone(), job.clone());
    }

    let job_id_clone = job_id.clone();
    tokio::spawn(async move {
        run_thumbnail_batch(job_id_clone, valid_paths).await;
    });

    Ok(Json(job))
}

async fn run_thumbnail_batch(job_id: String, paths: Vec<String>) {
    {
        let mut jobs = THUMB_JOBS.write().await;
        if let Some(job) = jobs.get_mut(&job_id) {
            job.status = "running".to_string();
        }
    }

    let thumb_dir = thumbs_dir();
    let _ = std::fs::create_dir_all(&thumb_dir);

    for (i, p) in paths.iter().enumerate() {
        {
            let jobs = THUMB_JOBS.read().await;
            if let Some(job) = jobs.get(&job_id) {
                if job.status == "canceled" {
                    break;
                }
            }
        }

        {
            let mut jobs = THUMB_JOBS.write().await;
            if let Some(job) = jobs.get_mut(&job_id) {
                job.progress = i;
                job.current_file = Some(Path::new(p).file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default());
            }
        }

        let img_path = Path::new(p);
        // 用读取端那套查找逻辑取路径，保证「写出来的名字」和
        // 「读的时候找的名字」永远是同一个 —— 这俩对不上过一次，
        // 缩略图全部生成了也读不出来。
        let (thumb_path, cached) = resolve_thumbnail_file(&thumb_dir, img_path, THUMBNAIL_SIZE);
        let thumb_path = match cached {
            Some(existing) => {
                // 已经有缓存了（可能还是旧命名的），直接用
                THUMB_CACHE.write().insert(
                    format!("thumb_{}_{}", p, THUMBNAIL_SIZE),
                    existing.to_string_lossy().to_string(),
                );
                existing
            }
            None => thumb_path,
        };
        // 内存缓存的键也要和读取端一致（读取端是 `thumb_{path}_{size}`）
        let cache_key = format!("thumb_{}_{}", p, THUMBNAIL_SIZE);

        match generate_thumbnail_sync(img_path, &thumb_path, THUMBNAIL_SIZE) {
            Ok(_) => {
                THUMB_CACHE
                    .write()
                    .insert(cache_key, thumb_path.to_string_lossy().to_string());
                let mut jobs = THUMB_JOBS.write().await;
                if let Some(job) = jobs.get_mut(&job_id) {
                    job.completed += 1;
                }
            }
            Err(_) => {
                let mut jobs = THUMB_JOBS.write().await;
                if let Some(job) = jobs.get_mut(&job_id) {
                    job.failed += 1;
                }
            }
        }
    }

    let mut jobs = THUMB_JOBS.write().await;
    if let Some(job) = jobs.get_mut(&job_id) {
        job.status = "completed".to_string();
        job.finished_at = Some(chrono::Utc::now().to_rfc3339());
    }
}

fn generate_thumbnail_sync(path: &Path, thumb_path: &Path, target_size: u32) -> Result<(), String> {
    if thumb_path.exists() {
        return Ok(());
    }

    let img = image::open(path).map_err(|_| "无法打开图片")?;
    let thumbnail = img.resize(target_size, target_size, FilterType::Triangle);

    let mut bytes = Vec::new();
    let mut cursor = Cursor::new(&mut bytes);
    thumbnail
        .write_to(&mut cursor, image::ImageFormat::Jpeg)
        .map_err(|_| "生成缩略图失败")?;

    std::fs::write(thumb_path, &bytes).map_err(|_| "保存缩略图失败")?;
    Ok(())
}

pub async fn get_thumbnail_job(
    AxumPath(job_id): AxumPath<String>,
) -> Result<Json<ThumbnailJob>, (StatusCode, &'static str)> {
    let jobs = THUMB_JOBS.read().await;
    jobs.get(&job_id)
        .cloned()
        .map(Json)
        .ok_or((StatusCode::NOT_FOUND, "任务不存在"))
}

pub async fn cancel_thumbnail_job(
    AxumPath(job_id): AxumPath<String>,
) -> Result<Json<ThumbnailJob>, (StatusCode, &'static str)> {
    let mut jobs = THUMB_JOBS.write().await;
    if let Some(job) = jobs.get_mut(&job_id) {
        job.status = "canceled".to_string();
        job.finished_at = Some(chrono::Utc::now().to_rfc3339());
        Ok(Json(job.clone()))
    } else {
        Err((StatusCode::NOT_FOUND, "任务不存在"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumb_file_name_includes_size() {
        let a = thumb_file_name("IMG_1234", 999, THUMBNAIL_SIZE);
        let b = thumb_file_name("IMG_1234", 999, 1600);
        assert_ne!(a, b, "不同尺寸必须是不同的文件，否则会互相覆盖");
        assert!(a.ends_with("_200.jpg"));
    }

    #[test]
    fn resolve_finds_new_and_legacy_names() {
        let base = std::env::temp_dir().join("photoanalyzer_thumb_resolve_test");
        let _ = std::fs::remove_dir_all(&base);
        let thumb_dir = base.join("thumbs");
        std::fs::create_dir_all(&thumb_dir).unwrap();

        let src_dir = base.join("src");
        std::fs::create_dir_all(&src_dir).unwrap();
        let src = src_dir.join("IMG_1.JPG");
        std::fs::write(&src, b"0123456789").unwrap();
        let size = src.metadata().unwrap().len();

        // 1) 新命名的文件能找到
        let new_name = thumb_dir.join(thumb_file_name("IMG_1", size, THUMBNAIL_SIZE));
        std::fs::write(&new_name, b"x").unwrap();
        let (_, found) = resolve_thumbnail_file(&thumb_dir, &src, THUMBNAIL_SIZE);
        assert_eq!(found, Some(new_name.clone()));

        // 2) 旧命名的文件也能找到（兼容老缓存）
        std::fs::remove_file(&new_name).unwrap();
        let legacy = thumb_dir.join(legacy_thumb_file_name("IMG_1", size));
        std::fs::write(&legacy, b"x").unwrap();
        let (_, found) = resolve_thumbnail_file(&thumb_dir, &src, THUMBNAIL_SIZE);
        assert_eq!(found, Some(legacy.clone()));

        // 3) 旧文件不能冒充大尺寸
        assert!(resolve_thumbnail_file(&thumb_dir, &src, 1600).1.is_none());

        // 4) 没有缓存时，返回的应该是该写到的路径（新命名）
        std::fs::remove_file(&legacy).unwrap();
        let (target, found) = resolve_thumbnail_file(&thumb_dir, &src, THUMBNAIL_SIZE);
        assert!(found.is_none());
        assert_eq!(target, thumb_dir.join(thumb_file_name("IMG_1", size, THUMBNAIL_SIZE)));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn is_truthy_flag_parsing() {
        assert!(is_truthy_flag("1"));
        assert!(is_truthy_flag("TRUE"));
        assert!(!is_truthy_flag("0"));
        assert!(!is_truthy_flag(""));
    }
}

fn is_truthy_flag(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "t" | "yes" | "y" | "on"
    )
}

fn read_file_response(path: &Path, content_type: &str) -> Option<Response> {
    let bytes = std::fs::read(path).ok()?;
    let mut resp = Response::new(Bytes::from(bytes).into());
    let header_value = HeaderValue::from_str(content_type).ok()?;
    resp.headers_mut().insert(header::CONTENT_TYPE, header_value);
    Some(resp)
}

fn is_supported_image(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tiff"
    )
}

fn image_media_type(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "webp" => "image/webp",
        "tiff" => "image/tiff",
        _ => "application/octet-stream",
    }
}