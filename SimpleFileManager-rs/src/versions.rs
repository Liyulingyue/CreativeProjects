use crate::error::{AppError, AppResult};
use crate::models::VersionEntry;
use crate::state::AppState;
use crate::util::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const MAX_VERSIONS_PER_FILE: i64 = 20;
const MAX_VERSION_FILE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_VERSION_TOTAL_BYTES: i64 = 1024 * 1024 * 1024;

pub fn blobs_dir(state: &AppState) -> PathBuf {
    state.cfg.storage_root.join(".versions").join("blobs")
}

pub fn snapshot(state: &AppState, path: &Path, note: &str) -> AppResult<Option<Value>> {
    if !path.is_file() {
        return Ok(None);
    }
    let meta = path.metadata()?;
    if meta.len() > MAX_VERSION_FILE_BYTES {
        return Ok(None);
    }
    let digest = match hash_file(path) {
        Ok(digest) => digest,
        Err(_) => return Ok(None),
    };
    let blobs = blobs_dir(state);
    std::fs::create_dir_all(&blobs)?;
    let blob = blobs.join(&digest);
    if !blob.exists() {
        let tmp = blobs.join(format!(".{digest}.tmp"));
        if std::fs::copy(path, &tmp).is_ok() {
            let _ = std::fs::rename(&tmp, &blob);
        } else {
            let _ = std::fs::remove_file(&tmp);
        }
    }
    let size = meta.len() as i64;
    let created_at = now_secs();
    // The history is filed under the key, not the host path: the
    // versions of a file have to still be there after the data moves.
    let path_string = file_key(&state.cfg.storage_root, path);
    let id = state.db.call_sync(|conn| {
        conn.execute(
            "INSERT INTO versions (path, blob, size, created_at, note) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![path_string, digest, size, created_at, note],
        )?;
        Ok(conn.last_insert_rowid())
    })?;
    prune(state, &path_string)?;
    Ok(Some(json!({
        "id": id,
        "path": virtual_from_key(&path_string),
        "size": size,
        "created_at": created_at,
        "note": note,
    })))
}

fn prune(state: &AppState, path: &str) -> AppResult<()> {
    state.db.call_sync(|conn| {
        conn.execute(
            "DELETE FROM versions WHERE path = ?1 AND id NOT IN (
                SELECT id FROM versions WHERE path = ?1 ORDER BY created_at DESC LIMIT ?2
             )",
            rusqlite::params![path, MAX_VERSIONS_PER_FILE],
        )?;
        let total: i64 =
            conn.query_row("SELECT COALESCE(SUM(size), 0) FROM versions", [], |row| {
                row.get(0)
            })?;
        if total > MAX_VERSION_TOTAL_BYTES {
            let mut stmt = conn.prepare("SELECT id, size FROM versions ORDER BY created_at ASC")?;
            let rows: Vec<(i64, i64)> = stmt
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .filter_map(Result::ok)
                .collect();
            let mut remaining = total;
            for (id, size) in rows {
                if remaining <= MAX_VERSION_TOTAL_BYTES {
                    break;
                }
                conn.execute("DELETE FROM versions WHERE id = ?1", [id])?;
                remaining -= size;
            }
        }
        Ok(())
    })?;
    collect_blobs(state);
    Ok(())
}

fn collect_blobs(state: &AppState) {
    let blobs = blobs_dir(state);
    let referenced: std::collections::HashSet<String> = state
        .db
        .call_sync(|conn| {
            let mut stmt = conn.prepare("SELECT DISTINCT blob FROM versions")?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))?
                .filter_map(Result::ok)
                .collect();
            Ok(rows)
        })
        .unwrap_or_default();
    if let Ok(entries) = std::fs::read_dir(&blobs) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            if !referenced.contains(&name) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

pub fn list(state: &AppState, path: &Path) -> AppResult<Vec<VersionEntry>> {
    let path_string = file_key(&state.cfg.storage_root, path);
    state.db.call_sync(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, path, size, created_at, note FROM versions
             WHERE path = ?1 ORDER BY created_at DESC",
        )?;
        let rows = stmt
            .query_map([path_string], |row| {
                let created_at: i64 = row.get(3)?;
                let path: String = row.get(1)?;
                Ok(VersionEntry {
                    id: row.get(0)?,
                    path: virtual_from_key(&path),
                    size: row.get(2)?,
                    created_at,
                    note: row.get(4)?,
                    human: format_epoch_human(created_at),
                })
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })
}

pub fn get(state: &AppState, id: i64) -> AppResult<Option<(String, String, i64)>> {
    state.db.call_sync(|conn| {
        let row = conn
            .query_row(
                "SELECT path, blob, size FROM versions WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .ok();
        Ok(row)
    })
}

pub fn restore(state: &AppState, id: i64, target: Option<&Path>) -> AppResult<Value> {
    let Some((stored_path, blob, size)) = get(state, id)? else {
        return Err(AppError::NotFound("找不到这个版本".into()));
    };
    let blob_path = blobs_dir(state).join(&blob);
    if !blob_path.exists() {
        return Err(AppError::NotFound("这个版本的内容已经不在了".into()));
    }
    let path = match target {
        Some(path) => path.to_path_buf(),
        // The stored path is a key; the file it names is found by
        // resolving it against the root this installation runs on.
        None => key_to_path(&state.cfg.storage_root, &stored_path),
    };
    if path.exists() {
        snapshot(state, &path, "还原前的内容")?;
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_file_name(format!(
        ".{}.{}.restoring",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
        random_hex(6)
    ));
    std::fs::copy(&blob_path, &tmp)?;
    std::fs::rename(&tmp, &path)?;
    Ok(json!({
        "success": true,
        "path": virtual_path(&state.cfg.storage_root, &path),
        "size": size,
    }))
}

pub fn delete(state: &AppState, id: i64) -> AppResult<bool> {
    let removed = state.db.call_sync(|conn| {
        let changed = conn.execute("DELETE FROM versions WHERE id = ?1", [id])?;
        Ok(changed > 0)
    })?;
    if removed {
        collect_blobs(state);
    }
    Ok(removed)
}

pub fn forget(state: &AppState, path: &Path) {
    let target = file_key(&state.cfg.storage_root, path);
    let _ = state.db.call_sync(|conn| {
        conn.execute(
            "DELETE FROM versions WHERE path = ?1 OR path LIKE ?2",
            rusqlite::params![target, format!("{target}/%")],
        )?;
        Ok(())
    });
    collect_blobs(state);
}
