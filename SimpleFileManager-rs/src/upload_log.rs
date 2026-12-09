use crate::error::AppResult;
use crate::models::{AuthUser, UploadLogEntry};
use crate::state::AppState;
use crate::util::{now_secs, virtual_path};
use std::path::Path;

pub fn record(state: &AppState, user: Option<&AuthUser>, path: &Path, size: u64) {
    let (user_id, username) = match user {
        Some(user) => (user.id.clone(), user.username.clone()),
        None => (String::new(), String::new()),
    };
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
    let rel = crate::util::relative_to_root(&state.cfg.storage_root, path).unwrap_or_default();
    let rel_dir = Path::new(&rel)
        .parent()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    let _ = state.db.call_sync(|conn| {
        conn.execute(
            "INSERT INTO upload_log (at, user_id, username, path, name, size, rel_dir)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                now_secs() as f64,
                user_id,
                username,
                path.to_string_lossy(),
                name,
                size as i64,
                rel_dir
            ],
        )?;
        Ok(())
    });
}

pub fn list(state: &AppState, limit: i64) -> AppResult<Vec<UploadLogEntry>> {
    state.db.call_sync(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, at, user_id, username, path, name, size, rel_dir
             FROM upload_log ORDER BY at DESC LIMIT ?1",
        )?;
        let mut rows: Vec<UploadLogEntry> = stmt
            .query_map([limit], |row| {
                Ok(UploadLogEntry {
                    id: row.get(0)?,
                    at: row.get(1)?,
                    user_id: row.get(2)?,
                    username: row.get(3)?,
                    path: row.get(4)?,
                    name: row.get(5)?,
                    size: row.get(6)?,
                    rel_dir: row.get(7)?,
                })
            })?
            .filter_map(Result::ok)
            .collect();
        for entry in &mut rows {
            entry.path = virtual_path(&state.cfg.storage_root, Path::new(&entry.path));
        }
        Ok(rows)
    })
}

pub fn clear(state: &AppState) -> AppResult<usize> {
    state.db.call_sync(|conn| {
        let changed = conn.execute("DELETE FROM upload_log", [])?;
        Ok(changed)
    })
}
