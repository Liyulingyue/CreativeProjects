use crate::error::{AppError, AppResult};
use crate::models::{AuthUser, TrashEntry, TrashListing};
use crate::state::AppState;
use crate::util::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub fn trash_root(state: &AppState) -> PathBuf {
    state.cfg.storage_root.join(".trash")
}

/// Put a file in the bin. `owner` is the account that deleted it, so
/// that the bin can later show each person their own deletions: it is
/// one shared folder, and without this it cannot tell whose file is
/// whose.
pub fn trash(state: &AppState, user: &AuthUser, target: &Path) -> AppResult<Value> {
    let root = trash_root(state);
    if target.starts_with(&root) {
        return Err(AppError::BadRequest("回收站里的东西不能再次删除".into()));
    }
    std::fs::create_dir_all(&root)?;
    let id = format!(
        "{}-{}",
        chrono::Local::now().format("%Y%m%d-%H%M%S"),
        random_hex(3)
    );
    let entry_dir = root.join(&id);
    let data_dir = entry_dir.join("data");
    std::fs::create_dir_all(&data_dir)?;
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("item")
        .to_string();
    let was_dir = target.is_dir();
    let dest = data_dir.join(&name);
    std::fs::rename(target, &dest).or_else(|_| {
        if was_dir {
            copy_dir(target, &dest)?;
            std::fs::remove_dir_all(target)
        } else {
            std::fs::copy(target, &dest)?;
            std::fs::remove_file(target)
        }
    })?;
    let size = dir_size(&dest);
    // The bin remembers where the file came from as a key, not as a
    // host path: a restore has to work on the machine the bin was
    // copied to, not the one it was emptied on.
    let rel_path = relative_to_root(&state.cfg.storage_root, target).unwrap_or_default();
    let meta = json!({
        "id": id,
        "owner": user.username,
        "name": name,
        "original_path": rel_path,
        "rel_path": rel_path,
        "deleted_at": now_secs(),
        "deleted_at_human": format_epoch_human(now_secs()),
        "is_dir": was_dir,
        "size": size,
    });
    let _ = std::fs::write(
        entry_dir.join("meta.json"),
        serde_json::to_string_pretty(&meta).unwrap_or_default(),
    );
    Ok(meta)
}

fn copy_dir(src: &Path, dest: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dest)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &dest.join(entry.file_name()))?;
        } else {
            std::fs::copy(&path, dest.join(entry.file_name()))?;
        }
    }
    Ok(())
}

fn read_meta(entry_dir: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(entry_dir.join("meta.json")).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn list(state: &AppState, user: &AuthUser, retention_days: i64) -> Vec<TrashEntry> {
    let root = trash_root(state);
    let Ok(entries) = std::fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let meta = read_meta(&path).unwrap_or_else(|| {
            let data = path.join("data");
            let inner = std::fs::read_dir(&data)
                .ok()
                .and_then(|rd| rd.filter_map(Result::ok).next());
            let (name, is_dir, size) = match inner {
                Some(item) => (
                    item.file_name().to_string_lossy().to_string(),
                    item.path().is_dir(),
                    dir_size(&item.path()),
                ),
                None => (
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string(),
                    false,
                    0,
                ),
            };
            json!({
                "id": path.file_name().unwrap_or_default().to_string_lossy(),
                "name": name,
                "original_path": "",
                "rel_path": "",
                "deleted_at": path.metadata().and_then(|m| m.modified()).ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs()).unwrap_or(0),
                "is_dir": is_dir,
                "size": size,
                "incomplete": true,
            })
        });
        let id = meta
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let name = meta
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let original_path = meta
            .get("original_path")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let original_path = if original_path.is_empty() {
            original_path
        } else {
            // A key from the bin; an entry written before the move
            // still carries a host path, and that one is already
            // relative to nothing -- so it is shown as it was stored.
            crate::util::virtual_from_key(&original_path)
        };
        let rel_path = meta
            .get("rel_path")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let deleted_at = meta.get("deleted_at").and_then(|v| v.as_i64()).unwrap_or(0);
        let is_dir = meta
            .get("is_dir")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let size = meta.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
        let incomplete = meta.get("incomplete").and_then(|v| v.as_bool());
        let owner = meta
            .get("owner")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        // Not theirs, not listed: the bin is one folder for everybody,
        // and one person's deleted files are no business of another's.
        if !owns_entry(user, owner.as_deref()) {
            continue;
        }
        // And a file the caller may not read is not listed either, even
        // when the caller deleted it: the name of a file in a folder
        // they cannot see is still the name of a file they cannot see.
        let entry_path = entry_original_path(state, &meta);
        // An entry whose place in the netdisk cannot be worked out is
        // not listed: it might be a name from anywhere, and a name is
        // what is being kept out.
        if let Some(entry_path) = entry_path {
            if !crate::permissions::can_access(
                state,
                user,
                &entry_path,
                crate::permissions::AccessMode::Read,
            ) {
                continue;
            }
        } else if !user.is_admin_session() {
            continue;
        }
        let expires_in_days = if retention_days > 0 {
            let expires = deleted_at + retention_days * 86400;
            Some(((expires - now_secs()).max(0)) / 86400)
        } else {
            None
        };
        out.push(TrashEntry {
            id,
            owner,
            name,
            original_path,
            rel_path,
            deleted_at,
            deleted_at_human: format_epoch_human(deleted_at),
            is_dir,
            size,
            incomplete,
            expires_in_days,
        });
    }
    out.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at));
    out
}

pub fn listing(state: &AppState, user: &AuthUser, retention_days: i64) -> TrashListing {
    let entries = list(state, user, retention_days);
    let size = entries.iter().map(|e| e.size).sum();
    TrashListing {
        count: entries.len(),
        entries,
        size,
        retention_days,
    }
}

/// Whether `user` may see or touch a bin entry deleted by `owner`.
///
/// The administrator tends the whole bin. Everybody else sees what they
/// deleted themselves. An entry with no owner predates the bin keeping
/// track, and nobody can say whose it was, so it is the administrator's
/// to deal with -- the alternative is letting a person claim a file
/// they may never have deleted.
///
/// TODO(未决)：普通账号之间要不要也按路径权限隔离。
///
/// 这里只问「是不是你删的」。key 还要再看一眼路径（`may_touch`），
/// 因为一把 key 是别人递出去的委托，可见范围比账号窄得多。普通账号
/// 走的是另一条路：账号的路径限制管的是网盘本身，回收站按「谁删的」
/// 隔离。于是一个看不见某个文件夹的普通账号，仍可能在回收站里看见
/// 从那儿删掉的文件名。
///
/// 要不要收这一层，2026-12-29 记下时决定「先不动」。等一句话：
/// 收，就把路径判断加在这里；不收，就把这段注释删掉。
/// 细节见 `docs/todo.md`。
fn owns_entry(user: &AuthUser, owner: Option<&str>) -> bool {
    if user.is_admin_session() {
        return true;
    }
    matches!(owner, Some(owner) if owner == user.username)
}

/// Where the file of a bin entry came from.
///
/// The bin remembers the place as a key, so it means the same place on
/// another machine.  An entry whose place cannot be worked out says
/// nothing about where it was -- and a place that cannot be worked out
/// is also a place nobody may be checked against, so such an entry is
/// the administrator's to deal with.
fn entry_original_path(state: &AppState, meta: &Value) -> Option<PathBuf> {
    let root = &state.cfg.storage_root;
    let rel = meta
        .get("rel_path")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .trim();
    if !rel.is_empty() {
        // A key with a `..` in it names somewhere else, and the root is
        // readable by everybody -- so such a key is not trusted and the
        // entry is left to the administrator.
        if rel.split('/').any(|part| part == "..") {
            return None;
        }
        return Some(crate::util::key_to_path(root, rel));
    }
    // An entry written before the move still carries a host path.
    let original = meta
        .get("original_path")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .trim();
    if original.is_empty() {
        return None;
    }
    crate::util::resolve_under_root(root, original).ok()
}

/// Whether `user` may restore or purge the entry `entry_id`.
///
/// Two things have to line up.  The entry has to be theirs (or the
/// administrator's to tend).  And they have to be allowed at the place
/// the file came from: a key that may only see one folder must not be
/// able to put back -- or destroy -- something from a folder it may
/// not see, even when it deleted the thing itself.  The trash is one
/// bin for everybody, so "I deleted it" is not on its own a licence.
fn may_touch(
    state: &AppState,
    user: &AuthUser,
    entry_id: &str,
    mode: crate::permissions::AccessMode,
) -> AppResult<bool> {
    let dir = entry_dir(state, entry_id)?;
    // A folder without a readable meta.json is from the earliest days;
    // like an entry with no owner, it is the administrator's.
    let meta = read_meta(&dir).unwrap_or(Value::Null);
    let owner = meta
        .get("owner")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    if !owns_entry(user, owner.as_deref()) {
        return Ok(false);
    }
    match entry_original_path(state, &meta) {
        Some(path) => Ok(crate::permissions::can_access(state, user, &path, mode)),
        // A place that is not known is the administrator's: there is
        // nothing to check the caller against.
        None => Ok(user.is_admin_session()),
    }
}

/// Where one trash entry lives, for an id that came in from a request.
///
/// The id is a path segment: joined unchecked, `..` turns into the
/// storage root itself, and purge would then remove_dir_all the whole
/// netdisk. Only the shape the service itself generates is accepted.
fn entry_dir(state: &AppState, entry_id: &str) -> AppResult<PathBuf> {
    let root = trash_root(state);
    let dir = safe_entry_dir(&root, entry_id)?;
    // Belt and braces: the shape check already keeps this inside, but a
    // symlink planted inside the trash should not be able to lead out.
    let root_canon = root.canonicalize().unwrap_or(root.clone());
    let dir_canon = dir.canonicalize().unwrap_or(dir.clone());
    if !dir_canon.starts_with(&root_canon) {
        return Err(AppError::Forbidden("回收站条目在回收站之外".into()));
    }
    Ok(dir)
}

/// `root/entry_id` for an id that came in from a request.
///
/// The id is one path segment of a URL. Joined unchecked, `..` names
/// the storage root itself, and purge would then remove_dir_all the
/// whole netdisk. Only the shape the service writes is accepted.
fn safe_entry_dir(root: &Path, entry_id: &str) -> AppResult<PathBuf> {
    let well_formed = !entry_id.is_empty()
        && entry_id.len() <= 64
        && entry_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !well_formed {
        return Err(AppError::BadRequest("回收站条目 id 不合法".into()));
    }
    Ok(root.join(entry_id))
}

pub fn restore(state: &AppState, user: &AuthUser, entry_id: &str) -> AppResult<Value> {
    // Putting a file back is writing to the place it came from, so it
    // takes the right to write there.
    if !may_touch(state, user, entry_id, crate::permissions::AccessMode::Write)? {
        return Err(AppError::NotFound("回收站里没有这一项".into()));
    }
    let entry_dir = entry_dir(state, entry_id)?;
    if !entry_dir.exists() {
        return Err(AppError::NotFound("回收站里没有这一项".into()));
    }
    let meta = read_meta(&entry_dir).unwrap_or(Value::Null);
    let data_dir = entry_dir.join("data");
    let mut inner = std::fs::read_dir(&data_dir)
        .map_err(|_| AppError::NotFound("回收站里这一项没有内容".into()))?
        .filter_map(Result::ok);
    let source = inner
        .next()
        .ok_or_else(|| AppError::NotFound("回收站里这一项没有内容".into()))?
        .path();

    let root = &state.cfg.storage_root;
    // Where it goes back to: the place it came from.  It is the same
    // place the caller was checked against a moment ago, so a file can
    // never be put back somewhere the check did not cover.
    let recorded = ["rel_path", "original_path"].iter().any(|field| {
        !meta
            .get(*field)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .is_empty()
    });
    let mut dest = match entry_original_path(state, &meta) {
        Some(path) => {
            // Both sides canonicalised, or the comparison is between
            // two spellings of one directory: on Windows a canonical
            // path carries the `\\?\` prefix and never starts with the
            // plain form of its own root, so every restore was refused.
            let root_canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
            let path = path.canonicalize().unwrap_or(path);
            if !path.starts_with(&root_canon) {
                return Err(AppError::BadRequest("原路径不在存储根目录内".into()));
            }
            path
        }
        // A place was written down but cannot be made sense of: the
        // file is not put back at the root, where nobody would find
        // it and where it does not belong.
        None if recorded => {
            return Err(AppError::BadRequest(
                "这个条目的原路径认不出来，还原不了".into(),
            ))
        }
        // Nothing was ever written down: it goes back to the root, under
        // the name it has in the bin.
        None => root.join(source.file_name().unwrap_or_default()),
    };
    if dest.exists() {
        let stem = dest
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("file")
            .to_string();
        let ext = dest
            .extension()
            .and_then(|s| s.to_str())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        for n in 1..10_000 {
            let candidate = dest.with_file_name(format!("{stem}(恢复{n}){ext}"));
            if !candidate.exists() {
                dest = candidate;
                break;
            }
        }
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(&source, &dest).or_else(|_| {
        if source.is_dir() {
            copy_dir(&source, &dest)?;
            std::fs::remove_dir_all(&source)
        } else {
            std::fs::copy(&source, &dest)?;
            std::fs::remove_file(&source)
        }
    })?;
    let _ = std::fs::remove_dir_all(&entry_dir);
    Ok(json!({
        "success": true,
        "id": entry_id,
        // The place as the netdisk knows it, not as the server does: a
        // host path says where the files live on this machine, and
        // that is nobody else's business.
        "path": crate::util::virtual_path(root, &dest),
        "renamed": meta.get("name").and_then(|v| v.as_str())
            != dest.file_name().and_then(|n| n.to_str()),
    }))
}

pub fn purge(state: &AppState, user: &AuthUser, entry_id: &str) -> AppResult<Value> {
    if !state.auth.may_delete_permanently(user) {
        return Err(AppError::Forbidden(
            "这把 key 不允许永久删除，回收站里的东西要管理员来清".into(),
        ));
    }
    // Destroying the copy in the bin does not touch the netdisk, but
    // the caller still has to be allowed to see what it is destroying.
    if !may_touch(state, user, entry_id, crate::permissions::AccessMode::Read)? {
        return Err(AppError::NotFound("回收站里没有这一项".into()));
    }
    let entry_dir = entry_dir(state, entry_id)?;
    if !entry_dir.exists() {
        return Err(AppError::NotFound("回收站里没有这一项".into()));
    }
    purge_dir(state, &entry_dir, entry_id)
}

/// Remove one bin entry that has already been located and authorised.
/// The retention sweep calls this directly: it walks the bin itself,
/// so there is no id to check and no person to check it against.
fn purge_dir(state: &AppState, entry_dir: &Path, entry_id: &str) -> AppResult<Value> {
    let meta = read_meta(entry_dir).unwrap_or(Value::Null);
    if let Some(original) = meta.get("original_path").and_then(|v| v.as_str()) {
        if !original.is_empty() {
            crate::files::forget_path(state, Path::new(original));
        }
    }
    std::fs::remove_dir_all(entry_dir)?;
    Ok(json!({
        "success": true,
        "id": entry_id,
        "name": meta.get("name").and_then(|v| v.as_str()).unwrap_or(""),
    }))
}

pub fn empty(state: &AppState) -> AppResult<Value> {
    let root = trash_root(state);
    if !root.exists() {
        return Ok(json!({"success": true, "removed": 0}));
    }
    let mut removed = 0;
    for entry in std::fs::read_dir(&root)?.flatten() {
        if entry.path().is_dir() {
            let _ = std::fs::remove_dir_all(entry.path());
            removed += 1;
        }
    }
    Ok(json!({"success": true, "removed": removed}))
}

pub fn purge_expired(state: &AppState, retention_days: i64) -> AppResult<Vec<Value>> {
    if retention_days <= 0 {
        return Ok(Vec::new());
    }
    let cutoff = now_secs() - retention_days * 86400;
    let root = trash_root(state);
    let Ok(entries) = std::fs::read_dir(&root) else {
        return Ok(Vec::new());
    };
    let mut removed = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let meta = read_meta(&path).unwrap_or(Value::Null);
        let deleted_at = meta.get("deleted_at").and_then(|v| v.as_i64()).unwrap_or(0);
        if deleted_at >= cutoff {
            continue;
        }
        let id = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let _ = record_log(state, &id, &meta, "超过保留期自动清理");
        // The entry is past its retention, so it goes whatever its name
        // is. One entry that will not delete must not stop the sweep:
        // the rest are just as expired.
        match purge_dir(state, &path, &id) {
            Ok(_) => {}
            Err(e) => tracing::warn!("回收站条目 {id} 过期但清理失败：{e}"),
        }
        removed.push(json!({
            "id": id,
            "name": meta.get("name").and_then(|v| v.as_str()).unwrap_or(""),
            "rel_path": meta.get("rel_path").and_then(|v| v.as_str()).unwrap_or(""),
            "size": meta.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
        }));
    }
    Ok(removed)
}

fn record_log(state: &AppState, entry_id: &str, meta: &Value, reason: &str) -> AppResult<()> {
    let name = meta.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let rel = meta.get("rel_path").and_then(|v| v.as_str()).unwrap_or("");
    let size = meta.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
    let ts = now_secs();
    state.db.call_sync(|conn| {
        conn.execute(
            "INSERT INTO trash_log (ts, entry_id, name, rel_path, size, reason)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![ts, entry_id, name, rel, size as i64, reason],
        )?;
        Ok(())
    })
}

/// The record of what was deleted, as far as the caller may see it.
///
/// The log is the same thing as the bin in a thinner form: it names
/// files and where they were.  A file in a folder the caller may not
/// read is not in it.
pub fn log(
    state: &AppState,
    user: &AuthUser,
) -> AppResult<Vec<crate::models::TrashLogEntry>> {
    let rows: Vec<crate::models::TrashLogEntry> = state.db.call_sync(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, ts, entry_id, name, rel_path, size, reason FROM trash_log
             ORDER BY ts DESC LIMIT 200",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok(crate::models::TrashLogEntry {
                    id: row.get(0)?,
                    ts: row.get(1)?,
                    entry_id: row.get(2)?,
                    name: row.get(3)?,
                    rel_path: row.get(4)?,
                    size: row.get::<_, i64>(5)? as u64,
                    reason: row.get(6)?,
                })
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;
    Ok(rows
        .into_iter()
        .filter(|entry| {
            if entry.rel_path.is_empty() {
                return true;
            }
            let path = crate::util::key_to_path(&state.cfg.storage_root, &entry.rel_path);
            crate::permissions::can_access(state, user, &path, crate::permissions::AccessMode::Read)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use std::sync::Arc;

    /// A state of its own in a fresh directory.
    fn state_at(root: PathBuf) -> Arc<AppState> {
        let cfg = Config {
            storage_root: root.clone(),
            data_dir: root.join(".simplefilemanager"),
            backup_root: None,
            bind: String::new(),
            init_password: String::new(),
            allow_insecure_no_auth: true,
            llm_base_url: String::new(),
            llm_model: String::new(),
            llm_api_key: String::new(),
            embedding_base_url: String::new(),
            embedding_model: String::new(),
            embedding_api_key: String::new(),
            ocr_base_url: String::new(),
            ocr_api_key: String::new(),
            image_embedding_base_url: String::new(),
            max_chunk_bytes: 0,
        };
        std::fs::create_dir_all(&cfg.data_dir).unwrap();
        AppState::new(cfg).unwrap()
    }

    /// The administrator, and a key that may only write in one folder.
    ///
    /// This is the shape of the question "I gave somebody the key to
    /// one folder -- may they touch the rest?": the key belongs to the
    /// same account that deleted the files, so ownership alone would
    /// let it through, and only the path rules say otherwise.
    fn admin_and_key(state: &AppState, folder: &str) -> (AuthUser, AuthUser) {
        let created = state
            .auth
            .create_user("admin", "password123", "admin")
            .unwrap();
        let admin = AuthUser {
            id: created.id.clone(),
            username: created.username.clone(),
            role: created.role.clone(),
            scopes: None,
            token_id: None,
            default_mode: None,
            max_mode: None,
            sandbox: None,
        };
        let (info, token) = state
            .auth
            .create_api_token(
                &admin,
                "只看一个文件夹",
                &["write".to_string()],
                0,
                "none",
                "write",
                false,
                true,
            )
            .unwrap();
        state
            .auth
            .set_token_rule(&info.id, folder, "write")
            .unwrap();
        let key = state.auth.user_for_api_token(&token).unwrap().unwrap();
        (admin, key)
    }

    #[test]
    fn a_key_only_sees_the_folders_it_was_given() {
        let dir = tempfile::tempdir().unwrap();
        // A canonical root: the paths the permissions are worked out
        // from are canonical, and a temp directory that is not one
        // would make every check fail.
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("健康档案")).unwrap();
        std::fs::create_dir_all(root.join("隐私信息")).unwrap();
        std::fs::write(root.join("健康档案/笔记.txt"), b"a").unwrap();
        std::fs::write(root.join("隐私信息/证书.txt"), b"b").unwrap();
        let state = state_at(root.clone());
        let (admin, key) = admin_and_key(&state, "健康档案");

        trash(&state, &admin, &root.join("健康档案/笔记.txt")).unwrap();
        trash(&state, &admin, &root.join("隐私信息/证书.txt")).unwrap();

        let seen = list(&state, &key, 0);
        let names: Vec<&str> = seen.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["笔记.txt"], "the key saw {names:?}");
    }

    #[test]
    fn a_key_cannot_put_back_what_it_may_not_see() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("健康档案")).unwrap();
        std::fs::create_dir_all(root.join("隐私信息")).unwrap();
        std::fs::write(root.join("健康档案/笔记.txt"), b"a").unwrap();
        std::fs::write(root.join("隐私信息/证书.txt"), b"b").unwrap();
        let state = state_at(root.clone());
        let (admin, key) = admin_and_key(&state, "健康档案");

        let mine = trash(&state, &admin, &root.join("健康档案/笔记.txt")).unwrap();
        let theirs = trash(&state, &admin, &root.join("隐私信息/证书.txt")).unwrap();
        let mine_id = mine["id"].as_str().unwrap().to_string();
        let theirs_id = theirs["id"].as_str().unwrap().to_string();

        // The key deleted neither, but it belongs to the same account
        // that did -- so ownership alone would let it through.  Only
        // the path rules say otherwise.
        let err = restore(&state, &key, &theirs_id).unwrap_err();
        assert!(matches!(err, AppError::NotFound(_)), "got {err:?}");
        // And nothing came back.
        assert!(!root.join("隐私信息/证书.txt").exists());

        // The folder it may write in, it may put back.
        restore(&state, &key, &mine_id).unwrap();
        assert!(root.join("健康档案/笔记.txt").exists());
    }

    #[test]
    fn a_key_cannot_destroy_what_it_may_not_see() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("健康档案")).unwrap();
        std::fs::create_dir_all(root.join("隐私信息")).unwrap();
        std::fs::write(root.join("健康档案/笔记.txt"), b"a").unwrap();
        std::fs::write(root.join("隐私信息/证书.txt"), b"b").unwrap();
        let state = state_at(root.clone());
        let (admin, key) = admin_and_key(&state, "健康档案");

        let theirs = trash(&state, &admin, &root.join("隐私信息/证书.txt")).unwrap();
        let theirs_id = theirs["id"].as_str().unwrap().to_string();

        // Destroying for good is the administrator's, and a key that
        // may not see the thing may not destroy it either.
        let err = purge(&state, &key, &theirs_id).unwrap_err();
        assert!(matches!(err, AppError::Forbidden(_)), "got {err:?}");
        assert!(trash_root(&state).join(&theirs_id).exists());
    }

    #[test]
    fn a_trash_id_cannot_name_anything_but_an_entry() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(".trash");
        std::fs::create_dir_all(&root).unwrap();

        // The service's own ids pass, and stay inside the trash.
        let ok = safe_entry_dir(&root, "20260101-120000-abc123").unwrap();
        assert!(ok.starts_with(&root));

        // `..` joined to the trash root is the storage root: purging it
        // would delete every file in the netdisk.
        for bad in [
            "..",
            "../..",
            ".",
            "",
            "a/b",
            r"a\b",
            "/etc",
            r"C:\Windows",
            "ok%2F..%2F..",
            "with space",
            "with.dot",
        ] {
            assert!(
                safe_entry_dir(&root, bad).is_err(),
                "should refuse {bad:?}"
            );
        }
        let long = "a".repeat(65);
        assert!(safe_entry_dir(&root, &long).is_err());
    }

    fn person(username: &str, role: &str) -> AuthUser {
        AuthUser {
            id: String::new(),
            username: username.into(),
            role: role.into(),
            scopes: None,
            token_id: None,
            default_mode: None,
            max_mode: None,
            sandbox: None,
        }
    }

    #[test]
    fn the_bin_shows_each_person_their_own_deletions() {
        let alice = person("alice", "user");
        let bob = person("bob", "user");
        let admin = AuthUser::anonymous_admin();

        // Your own deletion is yours to see and to restore.
        assert!(owns_entry(&alice, Some("alice")));
        assert!(!owns_entry(&alice, Some("bob")));
        assert!(!owns_entry(&bob, Some("alice")));
        // A username that merely contains another's is a different person.
        assert!(!owns_entry(&alice, Some("alice2")));
        assert!(!owns_entry(&alice, Some("al")));
        // The administrator tends the whole bin, including entries that
        // predate the bin recording who deleted what.
        assert!(owns_entry(&admin, Some("alice")));
        assert!(owns_entry(&admin, Some("bob")));
        assert!(owns_entry(&admin, None));
        // An entry with no owner cannot be claimed by anybody else.
        assert!(!owns_entry(&alice, None));
        assert!(!owns_entry(&bob, None));
    }
}
