use crate::error::{AppError, AppResult};
use crate::models::{AuthUser, DuplicateFile, DuplicateGroup};
use crate::permissions::{can_access, AccessMode};
use crate::state::AppState;
use crate::util::{hash_file, is_hidden, virtual_path};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn is_system_dir(path: &Path) -> bool {
    path.components().any(|c| {
        matches!(
            c.as_os_str().to_string_lossy().as_ref(),
            ".simplefilemanager" | ".trash" | ".uploads" | ".versions"
        )
    })
}

fn collect_files(root: &Path) -> Vec<PathBuf> {
    walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || (!is_system_dir(e.path()) && !is_hidden(e.path())))
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .map(|e| e.path().to_path_buf())
        .collect()
}

pub fn find(state: &AppState, user: &AuthUser, limit: usize) -> AppResult<Vec<DuplicateGroup>> {
    let files = collect_files(&state.cfg.storage_root);
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    for path in files {
        if !can_access(state, user, &path, AccessMode::Read) {
            continue;
        }
        if let Ok(meta) = path.metadata() {
            if meta.len() > 0 {
                by_size.entry(meta.len()).or_default().push(path);
            }
        }
    }
    let mut groups = Vec::new();
    for (size, paths) in by_size {
        if paths.len() < 2 {
            continue;
        }
        let mut by_hash: HashMap<String, Vec<PathBuf>> = HashMap::new();
        for path in paths {
            if let Ok(hash) = hash_file(&path) {
                by_hash.entry(hash).or_default().push(path);
            }
        }
        for (hash, paths) in by_hash {
            if paths.len() < 2 {
                continue;
            }
            let copies = paths.len();
            let wasted = size.saturating_mul((copies - 1) as u64);
            let files = paths
                .into_iter()
                .map(|path| DuplicateFile {
                    name: path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("")
                        .to_string(),
                    path: virtual_path(&state.cfg.storage_root, &path),
                    size,
                })
                .collect();
            groups.push(DuplicateGroup {
                hash,
                size,
                copies,
                wasted,
                files,
            });
            if groups.len() >= limit {
                groups.sort_by(|a, b| b.wasted.cmp(&a.wasted));
                return Ok(groups);
            }
        }
    }
    groups.sort_by(|a, b| b.wasted.cmp(&a.wasted));
    Ok(groups)
}

pub fn scan(state: &AppState, user: &AuthUser) -> AppResult<usize> {
    let files = collect_files(&state.cfg.storage_root);
    let mut hashed = 0;
    for path in files {
        if !can_access(state, user, &path, AccessMode::Read) {
            continue;
        }
        let Ok(digest) = hash_file(&path) else {
            continue;
        };
        let meta = match path.metadata() {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        let key = crate::util::file_key(&state.cfg.storage_root, &path);
        let key = key.clone();
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let size = meta.len() as i64;
        state.index_db.call_sync(move |conn| {
            conn.execute(
                "INSERT INTO file_index (path, mtime, size, content_hash, indexed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(path) DO UPDATE SET content_hash = excluded.content_hash",
                rusqlite::params![key, mtime, size, digest, crate::util::now_secs()],
            )?;
            Ok(())
        })?;
        hashed += 1;
    }
    Ok(hashed)
}

pub fn clean(state: &AppState, user: &AuthUser, hash: &str, keep: &str) -> AppResult<Value> {
    let groups = find(state, user, 10_000)?;
    let group = groups
        .into_iter()
        .find(|g| g.hash == hash)
        .ok_or_else(|| AppError::NotFound("找不到这组重复文件".into()))?;
    let keep_path = if keep.is_empty() {
        group
            .files
            .first()
            .map(|f| f.path.clone())
            .ok_or_else(|| AppError::NotFound("这一组是空的".into()))?
    } else {
        let virtual_keep = crate::util::resolve_under_root(&state.cfg.storage_root, keep)
            .map(|p| virtual_path(&state.cfg.storage_root, &p))
            .unwrap_or_else(|_| keep.to_string());
        if !group.files.iter().any(|f| f.path == virtual_keep) {
            return Err(AppError::BadRequest("要保留的文件不在这组里".into()));
        }
        virtual_keep
    };

    let mut trashed = Vec::new();
    let mut failed = Vec::new();
    for file in &group.files {
        if file.path == keep_path {
            continue;
        }
        match crate::files::delete_path(state, user, &file.path, false) {
            Ok(_) => trashed.push(file.path.clone()),
            Err(e) => failed.push(json!({"path": file.path, "error": e.to_string()})),
        }
    }
    Ok(json!({
        "kept": keep_path,
        "trashed": trashed,
        "failed": failed,
        "wasted": group.wasted,
    }))
}
