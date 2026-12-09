use crate::error::{AppError, AppResult};
use crate::models::{AuthUser, FavoriteEntry};
use crate::permissions::{can_access, AccessMode};
use crate::state::AppState;
use crate::util::{now_secs, relative_to_root, resolve_under_root, virtual_path};
use serde_json::{json, Value};
use std::path::Path;

pub fn add(
    state: &AppState,
    user: &AuthUser,
    requested: &str,
    name: &str,
    is_dir: bool,
) -> AppResult<Value> {
    let target = resolve_under_root(&state.cfg.storage_root, requested)?;
    if !target.exists() {
        return Err(AppError::NotFound("找不到这个文件".into()));
    }
    let rel = relative_to_root(&state.cfg.storage_root, &target)
        .ok_or_else(|| AppError::BadRequest("路径在存储根目录之外".into()))?;
    let display = if name.trim().is_empty() {
        target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string()
    } else {
        name.to_string()
    };
    let user_id = user.id.clone();
    let created_at = now_secs();
    let display_for_db = display.clone();
    state.db.call_sync(move |conn| {
        conn.execute(
            "INSERT INTO favorites (path, user_id, name, is_dir, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(path, user_id) DO UPDATE SET name = excluded.name, is_dir = excluded.is_dir",
            rusqlite::params![rel, user_id, display_for_db, if is_dir { 1 } else { 0 }, created_at],
        )?;
        Ok(())
    })?;
    Ok(
        json!({"path": virtual_path(&state.cfg.storage_root, &target), "name": display, "is_dir": is_dir}),
    )
}

pub fn remove(state: &AppState, user: &AuthUser, requested: &str) -> AppResult<bool> {
    let target = resolve_under_root(&state.cfg.storage_root, requested)?;
    let rel = relative_to_root(&state.cfg.storage_root, &target)
        .ok_or_else(|| AppError::BadRequest("路径在存储根目录之外".into()))?;
    let user_id = user.id.clone();
    state.db.call_sync(move |conn| {
        let changed = conn.execute(
            "DELETE FROM favorites WHERE path = ?1 AND user_id = ?2",
            rusqlite::params![rel, user_id],
        )?;
        Ok(changed > 0)
    })
}

pub fn check(state: &AppState, user: &AuthUser, requested: &str) -> AppResult<bool> {
    let target = resolve_under_root(&state.cfg.storage_root, requested)?;
    let rel = relative_to_root(&state.cfg.storage_root, &target)
        .ok_or_else(|| AppError::BadRequest("路径在存储根目录之外".into()))?;
    let user_id = user.id.clone();
    state.db.call_sync(move |conn| {
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM favorites WHERE path = ?1 AND user_id = ?2",
            rusqlite::params![rel, user_id],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    })
}

pub fn list(state: &AppState, user: &AuthUser) -> AppResult<Value> {
    let user_id = user.id.clone();
    let entries: Vec<(String, String, bool, i64)> = state.db.call_sync(move |conn| {
        let mut stmt = conn.prepare(
            "SELECT path, name, is_dir, created_at FROM favorites
             WHERE user_id = ?1 ORDER BY created_at DESC",
        )?;
        let rows = stmt
            .query_map([user_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)? != 0,
                    row.get::<_, i64>(3)?,
                ))
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;

    let mut visible = Vec::new();
    for (rel, name, is_dir, created_at) in entries {
        let target = state.cfg.storage_root.join(&rel);
        if !target.exists() {
            continue;
        }
        if !can_access(state, user, &target, AccessMode::Read) {
            continue;
        }
        let meta = target.metadata()?;
        visible.push(FavoriteEntry {
            path: virtual_path(&state.cfg.storage_root, &target),
            name,
            is_dir,
            size: if is_dir { 0 } else { meta.len() },
            modified: meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0),
            created_at,
        });
    }
    let count = visible.len();
    Ok(json!({"favorites": visible, "count": count, "total": count}))
}

pub fn is_dir_target(path: &Path) -> bool {
    path.is_dir()
}
