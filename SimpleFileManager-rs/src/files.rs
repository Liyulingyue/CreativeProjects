use crate::error::{AppError, AppResult};
use crate::models::*;
use crate::permissions::{check_access, AccessMode};
use crate::state::AppState;
use crate::util::*;
use axum::body::Body;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

pub fn file_node(state: &AppState, path: &Path) -> AppResult<FileNode> {
    file_node_with(state, path, true)
}

/// The size of a directory is the sum of everything under it, which
/// means walking the whole tree.  A listing that does not show the
/// size should not pay for it, so it asks for the node without it.
pub fn file_node_with(
    state: &AppState,
    path: &Path,
    dir_size: bool,
) -> AppResult<FileNode> {
    let meta = path.metadata()?;
    let is_dir = meta.is_dir();
    let size = if is_dir {
        if dir_size {
            state.dir_size(path)
        } else {
            0
        }
    } else {
        meta.len()
    };
    let modified = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
    let created = meta.created().unwrap_or(modified);
    Ok(FileNode {
        name: path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string(),
        path: virtual_path(&state.cfg.storage_root, path),
        is_dir,
        size,
        modified: format_iso(modified),
        created: format_iso(created),
        extension: extension(path),
        mime_type: mime_type(path),
    })
}

pub fn browse(
    state: &AppState,
    user: &crate::models::AuthUser,
    requested: Option<&str>,
) -> AppResult<BrowseResult> {
    let root = &state.cfg.storage_root;
    let target = match requested {
        Some(p) if !p.trim().is_empty() => resolve_under_root(root, p)?,
        _ => root.clone(),
    };
    check_access(state, user, &target, AccessMode::Read)?;
    if !target.exists() {
        return Err(AppError::NotFound("找不到这个路径".into()));
    }
    if !target.is_dir() {
        return Err(AppError::BadRequest("这个路径不是一个目录".into()));
    }

    let mut entries: Vec<PathBuf> = std::fs::read_dir(&target)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| !is_hidden(p))
        .collect();
    entries.sort_by(|a, b| {
        let ad = a.is_dir();
        let bd = b.is_dir();
        bd.cmp(&ad).then_with(|| {
            a.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_lowercase()
                .cmp(
                    &b.file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("")
                        .to_lowercase(),
                )
        })
    });

    let visible = crate::permissions::visible_children(state, user, &entries);
    let favorites = favorites_for(state, user)?;
    let mut items = Vec::new();
    let mut favorite_paths = Vec::new();
    let mut dirs_count = 0;
    let mut files_count = 0;
    for entry in visible {
        if let Ok(node) = file_node_with(state, entry, false) {
            if node.is_dir {
                dirs_count += 1;
            } else {
                files_count += 1;
            }
            if relative_to_root(root, entry)
                .map(|rel| favorites.contains(&rel))
                .unwrap_or(false)
            {
                favorite_paths.push(node.path.clone());
            }
            items.push(node);
        }
    }

    let token = state
        .auth
        .issue_directory_token(&target.to_string_lossy(), 600)
        .0;
    let parent = if target == *root {
        None
    } else {
        target.parent().map(|p| virtual_path(root, p))
    };

    Ok(BrowseResult {
        current_path: virtual_path(root, &target),
        parent_path: parent,
        total_count: items.len(),
        dirs_count,
        files_count,
        items,
        disk: Some(disk_info(root)),
        thumbnail_token: Some(token),
        favorite_paths,
    })
}

fn favorites_for(
    state: &AppState,
    user: &AuthUser,
) -> AppResult<std::collections::HashSet<String>> {
    let user_id = user.id.clone();
    state.db.call_sync(|conn| {
        let mut stmt = conn.prepare("SELECT path FROM favorites WHERE user_id = ?1")?;
        let rows = stmt
            .query_map([user_id], |row| row.get::<_, String>(0))?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })
}

pub fn tree(
    state: &AppState,
    user: &AuthUser,
    requested: Option<&str>,
    depth: usize,
) -> AppResult<TreeNode> {
    let root = &state.cfg.storage_root;
    let target = match requested {
        Some(p) if !p.trim().is_empty() => resolve_under_root(root, p)?,
        _ => root.clone(),
    };
    check_access(state, user, &target, AccessMode::Read)?;
    if !target.exists() || !target.is_dir() {
        return Err(AppError::NotFound("找不到这个目录".into()));
    }
    Ok(build_tree(state, user, &target, depth))
}

fn build_tree(state: &AppState, user: &AuthUser, path: &Path, depth: usize) -> TreeNode {
    let meta = path.metadata().ok();
    let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
    let is_root = path == state.cfg.storage_root;
    let display_name = if is_root {
        "/".to_string()
    } else {
        path.file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string())
    };
    let mut node = TreeNode {
        name: display_name,
        path: virtual_path(&state.cfg.storage_root, path),
        is_dir,
        size: if is_dir {
            None
        } else {
            meta.as_ref().map(|m| m.len())
        },
        modified: meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .map(format_iso),
        children: None,
    };
    if is_dir && depth > 0 {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(path)
            .map(|rd| {
                rd.filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| !is_hidden(p))
                    .collect()
            })
            .unwrap_or_default();
        entries.sort_by(|a, b| {
            b.is_dir().cmp(&a.is_dir()).then_with(|| {
                a.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_lowercase()
                    .cmp(
                        &b.file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("")
                            .to_lowercase(),
                    )
            })
        });
        let children = crate::permissions::visible_children(state, user, &entries)
            .into_iter()
            .map(|entry| build_tree(state, user, entry, depth - 1))
            .collect();
        node.children = Some(children);
    }
    node
}

pub fn read_content(
    state: &AppState,
    user: &AuthUser,
    requested: &str,
    offset: usize,
    limit: usize,
) -> AppResult<Value> {
    let target = resolve_under_root(&state.cfg.storage_root, requested)?;
    check_access(state, user, &target, AccessMode::Read)?;
    if !target.is_file() {
        return Err(AppError::NotFound("找不到这个文件".into()));
    }
    let meta = target.metadata()?;
    // The viewer pages through text by character offset, which means
    // the whole file has to be decoded to know where a given character
    // starts. That is fine for a document and not fine for a 500 MB
    // one, where every open would hold a copy of the file in memory
    // twice over. Files past this line are downloaded, not read.
    const MAX_VIEWER_BYTES: u64 = 32 * 1024 * 1024;
    if meta.len() > MAX_VIEWER_BYTES {
        return Err(AppError::PayloadTooLarge(
            "文件太大，不能在这里查看，请下载后打开".into(),
        ));
    }
    // A bounded read rather than trusting the size taken a moment ago,
    // in case the file grows in between.
    let raw = read_prefix(&target, MAX_VIEWER_BYTES as usize + 1)?;
    if raw.len() as u64 > MAX_VIEWER_BYTES {
        return Err(AppError::PayloadTooLarge(
            "文件太大，不能在这里查看，请下载后打开".into(),
        ));
    }
    let text = String::from_utf8_lossy(&raw);
    let total_chars = text.chars().count();
    // The caller asks for a page; a page is never the whole file, so
    // the size of one answer stays bounded however large the file is.
    let limit = limit.clamp(1, 200_000);
    let offset = offset.min(total_chars);
    let segment: String = text.chars().skip(offset).take(limit).collect();
    let end = offset + segment.chars().count();
    Ok(json!({
        "path": virtual_path(&state.cfg.storage_root, &target),
        "name": target.file_name().and_then(|n| n.to_str()).unwrap_or(""),
        "content": segment,
        "offset": offset,
        "next_offset": if end < total_chars { Some(end) } else { None },
        "total_chars": total_chars,
        "size": meta.len(),
        // The hash of the file as it is now.  A caller that wants to
        // change the file sends it back, and the change is refused if
        // the file has moved on since.
        "hash": sha256_hex(&raw),
        "mime_type": mime_type(&target),
    }))
}

/// Read at most `max` bytes from the start of a file.
fn read_prefix(path: &Path, max: usize) -> AppResult<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    let mut buf = Vec::with_capacity(max.min(64 * 1024));
    file.take(max as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

pub fn preview(state: &AppState, user: &AuthUser, requested: &str) -> AppResult<Value> {
    let target = resolve_under_root(&state.cfg.storage_root, requested)?;
    check_access(state, user, &target, AccessMode::Read)?;
    if !target.is_file() {
        return Err(AppError::NotFound("找不到这个文件".into()));
    }
    let meta = target.metadata()?;
    if meta.len() > 64 * 1024 * 1024 {
        return Err(AppError::PayloadTooLarge("文件太大，无法预览".into()));
    }
    let ext = extension(&target);
    let mut kind = "text";
    let mut rows: Option<Vec<Vec<String>>> = None;
    let content = if matches!(ext.as_str(), ".pdf" | ".docx" | ".xlsx" | ".pptx") {
        kind = "document";
        if ext == ".xlsx" {
            match crate::doc_extract::extract_xlsx(&target) {
                Ok((text, grid)) => {
                    rows = Some(grid);
                    text
                }
                Err(e) => return Err(AppError::Unsupported(e)),
            }
        } else {
            crate::doc_extract::extract_text(&target).map_err(AppError::Unsupported)?
        }
    } else {
        let raw = std::fs::read(&target)?;
        let slice = &raw[..raw.len().min(512 * 1024)];
        String::from_utf8_lossy(slice).to_string()
    };
    let truncated = content.len() >= 512 * 1024;
    Ok(json!({
        "name": target.file_name().and_then(|n| n.to_str()).unwrap_or(""),
        "kind": kind,
        "content": content,
        "truncated": truncated,
        "rows": rows,
    }))
}

// ---- mutations -------------------------------------------------------

pub fn create_folder(
    state: &AppState,
    user: &AuthUser,
    parent: &str,
    name: &str,
) -> AppResult<FileOperation> {
    let Some(name) = safe_filename(name) else {
        return Err(AppError::BadRequest("文件夹名不合法".into()));
    };
    // A disk that is not plugged in is not an empty netdisk: writing
    // here would scatter the files over the system disk.
    crate::storage::ensure_writable(state)?;
    let parent_path = resolve_under_root(&state.cfg.storage_root, parent)?;
    let target = parent_path.join(&name);
    let target = resolve_under_root(&state.cfg.storage_root, &target.to_string_lossy())?;
    check_access(state, user, &target, AccessMode::Write)?;
    if target.exists() {
        return Err(AppError::Conflict("这个文件夹已经在了".into()));
    }
    crate::storage::ensure_no_case_conflict(state, &parent_path, &name)?;
    std::fs::create_dir_all(&target)?;
    state.invalidate_size(&parent_path);
    crate::audit::record(
        state,
        user,
        "file.created",
        &virtual_path(&state.cfg.storage_root, &target),
        "新建了文件夹",
    );
    Ok(FileOperation::ok(
        "文件夹已创建",
        Some(virtual_path(&state.cfg.storage_root, &target)),
    ))
}

pub fn move_path(
    state: &AppState,
    user: &AuthUser,
    src: &str,
    dest: &str,
    overwrite: &str,
) -> AppResult<FileOperation> {
    crate::storage::ensure_writable(state)?;
    let src_path = resolve_under_root(&state.cfg.storage_root, src)?;
    let mut dest_path = resolve_under_root(&state.cfg.storage_root, dest)?;
    check_access(state, user, &src_path, AccessMode::Write)?;
    check_access(state, user, &dest_path, AccessMode::Write)?;
    if !src_path.exists() {
        return Err(AppError::NotFound("文件不存在".into()));
    }
    // A move that lands next to a name it only differs from by upper
    // case would overwrite it on a disk that cannot tell them apart.
    if let Some(name) = dest_path.file_name().and_then(|n| n.to_str()) {
        if let Some(parent) = dest_path.parent() {
            crate::storage::ensure_no_case_conflict(state, parent, name)?;
        }
    }
    // A mode nobody knows is a mistake in the request, and it is caught
    // whether or not the destination happens to be there. Left inside the
    // branch below it was only noticed when the destination existed,
    // and then it was noticed by the caller as a conflict.
    if !matches!(overwrite, "never" | "rename" | "replace") {
        return Err(AppError::BadRequest(format!(
            "不认识的覆盖方式：{overwrite}"
        )));
    }
    if dest_path.exists() {
        // The same three answers the copy gives: refuse, pick another
        // name, or take the place of what is there. A move that quietly
        // ignored this left the caller with a 409 it could not explain
        // -- the field was accepted by the request and then dropped.
        match overwrite {
            "never" | "" => {
                let st = dest_path.metadata()?;
                let existing = json!({
                    "name": dest_path.file_name().and_then(|n| n.to_str()).unwrap_or(""),
                    "size": st.len(),
                    "is_dir": st.is_dir(),
                    "modified": st.modified().ok().map(format_human).unwrap_or_default(),
                });
                return Err(AppError::Conflict(format!(
                    "{} 已经存在: {}",
                    dest_path.file_name().and_then(|n| n.to_str()).unwrap_or(""),
                    existing
                )));
            }
            "rename" => {
                let parent = dest_path.parent().unwrap_or(&state.cfg.storage_root);
                let name = dest_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file");
                dest_path = free_name(parent, name);
            }
            "replace" => {
                // A folder is not replaced by a file: the old tree would
                // be gone with nothing to restore it from.
                if dest_path.is_dir() {
                    return Err(AppError::Conflict(
                        "目标是一个文件夹，不能用文件替换".into(),
                    ));
                }
                crate::versions::snapshot(state, &dest_path, "被移动的新文件覆盖")?;
                std::fs::remove_file(&dest_path)?;
            }
            other => {
                return Err(AppError::BadRequest(format!("不认识的覆盖方式：{other}")));
            }
        }
    }
    if src_path.is_dir() && dest_path.starts_with(&src_path) {
        return Err(AppError::BadRequest("不能把文件夹移进它自己里面".into()));
    }
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(&src_path, &dest_path).or_else(|_| {
        copy_recursive(&src_path, &dest_path)?;
        remove_recursive(&src_path)
    })?;
    state.invalidate_size(&src_path);
    state.invalidate_size(&dest_path);
    follow_move(state, &src_path, &dest_path);
    crate::audit::record(
        state,
        user,
        "file.moved",
        &virtual_path(&state.cfg.storage_root, &dest_path),
        &format!("原本在 {}", virtual_path(&state.cfg.storage_root, &src_path)),
    );
    Ok(FileOperation::ok(
        "已移动",
        Some(virtual_path(&state.cfg.storage_root, &dest_path)),
    ))
}

pub fn copy_path(
    state: &AppState,
    user: &AuthUser,
    src: &str,
    dest: &str,
    overwrite: &str,
) -> AppResult<FileOperation> {
    crate::storage::ensure_writable(state)?;
    let src_path = resolve_under_root(&state.cfg.storage_root, src)?;
    let mut dest_path = resolve_under_root(&state.cfg.storage_root, dest)?;
    check_access(state, user, &src_path, AccessMode::Read)?;
    check_access(state, user, &dest_path, AccessMode::Write)?;
    if !src_path.exists() {
        return Err(AppError::NotFound("文件不存在".into()));
    }
    if let Some(name) = dest_path.file_name().and_then(|n| n.to_str()) {
        if let Some(parent) = dest_path.parent() {
            crate::storage::ensure_no_case_conflict(state, parent, name)?;
        }
    }
    if dest_path.exists() {
        match overwrite {
            "never" | "" => {
                return Err(AppError::Conflict("目标已经存在".into()));
            }
            "rename" => {
                let parent = dest_path.parent().unwrap_or(&state.cfg.storage_root);
                let name = dest_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file");
                dest_path = free_name(parent, name);
            }
            "replace" => {
                if dest_path.is_dir() {
                    return Err(AppError::Conflict(
                        "目标是一个文件夹，不能用文件替换".into(),
                    ));
                }
                crate::versions::snapshot(state, &dest_path, "被复制的新文件覆盖")?;
            }
            other => {
                return Err(AppError::BadRequest(format!("不认识的覆盖方式：{other}")));
            }
        }
    }
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    copy_recursive(&src_path, &dest_path)?;
    state.invalidate_size(&dest_path);
    crate::audit::record(
        state,
        user,
        "file.copied",
        &virtual_path(&state.cfg.storage_root, &dest_path),
        &format!("原本是 {}", virtual_path(&state.cfg.storage_root, &src_path)),
    );
    Ok(FileOperation::ok(
        "已复制",
        Some(virtual_path(&state.cfg.storage_root, &dest_path)),
    ))
}

fn copy_recursive(src: &Path, dest: &Path) -> std::io::Result<()> {
    if src.is_dir() {
        std::fs::create_dir_all(dest)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            let path = entry.path();
            copy_recursive(&path, &dest.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(src, dest).map(|_| ())
    }
}

fn remove_recursive(path: &Path) -> std::io::Result<()> {
    if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

fn follow_move(state: &AppState, old: &Path, new: &Path) {
    let root = &state.cfg.storage_root;
    let (Some(old_rel), Some(new_rel)) = (relative_to_root(root, old), relative_to_root(root, new))
    else {
        return;
    };
    let _ = state.db.call_sync(|conn| {
        conn.execute(
            "UPDATE favorites SET path = ?1 || SUBSTR(path, ?2)
             WHERE path = ?3 OR path LIKE ?4",
            rusqlite::params![new_rel, old_rel.len() + 1, old_rel, format!("{old_rel}/%")],
        )?;
        Ok(())
    });
    let _ = state.db.call_sync(|conn| {
        conn.execute(
            "UPDATE versions SET path = ?1 || SUBSTR(path, ?2)
             WHERE path = ?3 OR path LIKE ?4",
            rusqlite::params![new_rel, old_rel.len() + 1, old_rel, format!("{old_rel}/%")],
        )?;
        Ok(())
    });
    let _ = state.db.call_sync(|conn| {
        conn.execute(
            "UPDATE shares SET path = ?1 || SUBSTR(path, ?2)
             WHERE path = ?3 OR path LIKE ?4",
            rusqlite::params![new_rel, old_rel.len() + 1, old_rel, format!("{old_rel}/%")],
        )?;
        conn.execute(
            "UPDATE file_vectors SET file_path = ?1 || SUBSTR(file_path, ?2)
             WHERE file_path = ?3 OR file_path LIKE ?4",
            rusqlite::params![new_rel, old_rel.len() + 1, old_rel, format!("{old_rel}/%")],
        )?;
        conn.execute(
            "UPDATE image_vectors SET file_path = ?1 || SUBSTR(file_path, ?2)
             WHERE file_path = ?3 OR file_path LIKE ?4",
            rusqlite::params![new_rel, old_rel.len() + 1, old_rel, format!("{old_rel}/%")],
        )?;
        Ok(())
    });
    let _ = state.search_db.call_sync(|conn| {
        conn.execute(
            "UPDATE fts_files SET path = ?1 || SUBSTR(path, ?2)
             WHERE path = ?3 OR path LIKE ?4",
            rusqlite::params![new_rel, old_rel.len() + 1, old_rel, format!("{old_rel}/%")],
        )?;
        Ok(())
    });
    let _ = state.index_db.call_sync(|conn| {
        conn.execute(
            "UPDATE file_index SET path = ?1 || SUBSTR(path, ?2)
             WHERE path = ?3 OR path LIKE ?4",
            rusqlite::params![new_rel, old_rel.len() + 1, old_rel, format!("{old_rel}/%")],
        )?;
        Ok(())
    });
}

pub fn delete_path(
    state: &AppState,
    user: &AuthUser,
    requested: &str,
    permanent: bool,
) -> AppResult<FileOperation> {
    crate::storage::ensure_writable(state)?;
    let target = resolve_under_root(&state.cfg.storage_root, requested)?;
    check_access(state, user, &target, AccessMode::Write)?;
    if permanent && !state.auth.may_delete_permanently(user) {
        return Err(AppError::Forbidden(
            "这把 key 不允许永久删除，文件只能先进回收站".into(),
        ));
    }
    if !target.exists() {
        return Err(AppError::NotFound("找不到这个路径".into()));
    }
    if target == state.cfg.storage_root {
        return Err(AppError::Forbidden("不能删除存储根目录".into()));
    }
    if permanent {
        remove_recursive(&target)?;
        forget_path(state, &target);
        state.invalidate_size(&target);
        crate::audit::record(
            state,
            user,
            "file.deleted",
            &virtual_path(&state.cfg.storage_root, &target),
            "彻底删除",
        );
        Ok(FileOperation::ok("已彻底删除", None))
    } else {
        let entry = crate::trash::trash(state, user, &target)?;
        forget_path(state, &target);
        state.invalidate_size(&target);
        crate::audit::record(
            state,
            user,
            "file.deleted",
            &virtual_path(&state.cfg.storage_root, &target),
            "移入回收站",
        );
        Ok(FileOperation::ok(
            "已移入回收站",
            Some(
                entry
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            ),
        ))
    }
}

pub fn forget_path(state: &AppState, path: &Path) {
    let rel = relative_to_root(&state.cfg.storage_root, path).unwrap_or_default();
    let _ = state.index_db.call_sync(|conn| {
        conn.execute("DELETE FROM file_index WHERE path = ?1", [&rel])?;
        Ok(())
    });
    let _ = state.search_db.call_sync(|conn| {
        conn.execute("DELETE FROM fts_files WHERE path = ?1", [&rel])?;
        Ok(())
    });
    let _ = state.db.call_sync(|conn| {
        conn.execute("DELETE FROM file_vectors WHERE file_path = ?1", [&rel])?;
        conn.execute("DELETE FROM image_vectors WHERE file_path = ?1", [&rel])?;
        conn.execute(
            "DELETE FROM favorites WHERE path = ?1 OR path LIKE ?2",
            rusqlite::params![rel, format!("{rel}/%")],
        )?;
        Ok(())
    });
    crate::versions::forget(state, path);
}

pub fn batch(
    state: &AppState,
    user: &AuthUser,
    action: &str,
    paths: &[String],
    dest: &str,
) -> AppResult<Value> {
    let mut results = Vec::new();
    let mut succeeded = 0usize;
    for path in paths {
        let result = match action {
            "delete" => delete_path(state, user, path, false).map(|_| ()),
            "move" => {
                let name = Path::new(path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("");
                let target = Path::new(dest).join(name);
                // The same answer the copy below gives.
                move_path(state, user, path, &target.to_string_lossy(), "rename").map(|_| ())
            }
            "copy" => {
                let name = Path::new(path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("");
                let target = Path::new(dest).join(name);
                copy_path(state, user, path, &target.to_string_lossy(), "rename").map(|_| ())
            }
            other => {
                return Err(AppError::BadRequest(format!("不认识的操作：{other}")));
            }
        };
        match result {
            Ok(()) => {
                succeeded += 1;
                results.push(json!({"path": path, "ok": true}));
            }
            Err(e) => results.push(json!({"path": path, "ok": false, "error": e.to_string()})),
        }
    }
    Ok(json!({
        "success": succeeded == paths.len(),
        "succeeded": succeeded,
        "total": paths.len(),
        "results": results,
    }))
}

// ---- download --------------------------------------------------------

/// How the browser is told to treat the bytes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Disposition {
    /// Save it to disk.
    Attachment,
    /// Show it on the screen.
    Inline,
}

pub async fn download_response(
    state: &AppState,
    user: &AuthUser,
    requested: &str,
    range: Option<&str>,
) -> AppResult<Response> {
    file_response(state, user, requested, range, Disposition::Attachment).await
}

/// The same file, but served so the browser shows it instead of
/// saving it.
///
/// A preview is not a download.  The bytes are the same and the
/// permission is the same; the difference is the one header that says
/// what to do with them.  A PDF sent with "attachment" is saved to
/// disk even when it is put in an iframe, and the page shows nothing.
pub async fn inline_response(
    state: &AppState,
    user: &AuthUser,
    requested: &str,
    range: Option<&str>,
) -> AppResult<Response> {
    file_response(state, user, requested, range, Disposition::Inline).await
}

async fn file_response(
    state: &AppState,
    user: &AuthUser,
    requested: &str,
    range: Option<&str>,
    disposition_kind: Disposition,
) -> AppResult<Response> {
    let target = resolve_under_root(&state.cfg.storage_root, requested)?;
    check_access(state, user, &target, AccessMode::Read)?;
    if !target.is_file() {
        return Err(AppError::NotFound("找不到这个文件".into()));
    }
    let meta = target.metadata()?;
    let size = meta.len();
    let mime = mime_type(&target);
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("download");
    let disposition = match disposition_kind {
        Disposition::Attachment => content_disposition(name),
        Disposition::Inline => inline_disposition(name),
    };

    let (start, end, status) = match range.and_then(parse_range) {
        Some((start, end)) if start < size => {
            let end = end.unwrap_or(size - 1).min(size - 1);
            (start, end, StatusCode::PARTIAL_CONTENT)
        }
        Some(_) => {
            return Ok((
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{size}"))],
            )
                .into_response());
        }
        None => (0, size.saturating_sub(1), StatusCode::OK),
    };
    let length = if size == 0 { 0 } else { end - start + 1 };

    let mut file = tokio::fs::File::open(&target).await?;
    if start > 0 {
        file.seek(std::io::SeekFrom::Start(start)).await?;
    }
    let stream = ReaderStream::new(file.take(length));
    let body = Body::from_stream(stream);

    let mut response = Response::new(body);
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&mime)
            .unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&length.to_string()).unwrap(),
    );
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&disposition).unwrap_or(HeaderValue::from_static("attachment")),
    );
    if status == StatusCode::PARTIAL_CONTENT {
        headers.insert(
            header::CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes {start}-{end}/{size}")).unwrap(),
        );
    }
    Ok(response)
}

fn content_disposition(name: &str) -> String {
    disposition_with_kind("attachment", name)
}

/// The same header, but saying "show it" instead of "save it".
fn inline_disposition(name: &str) -> String {
    disposition_with_kind("inline", name)
}

fn disposition_with_kind(kind: &str, name: &str) -> String {
    let ascii: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || " ._-()[]".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let encoded = percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC);
    format!("{kind}; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

fn parse_range(value: &str) -> Option<(u64, Option<u64>)> {
    let value = value.trim();
    let rest = value.strip_prefix("bytes=")?;
    let (start, end) = rest.split_once('-')?;
    let start = start.trim().parse::<u64>().ok()?;
    let end = end.trim();
    let end = if end.is_empty() {
        None
    } else {
        Some(end.parse::<u64>().ok()?)
    };
    Some((start, end))
}

/// A file response without a permission check. Used by the public side of
/// a share, where the share itself is the permission.
pub async fn public_file_response(target: &Path, range: Option<&str>) -> AppResult<Response> {
    if !target.is_file() {
        return Err(AppError::NotFound("找不到这个文件".into()));
    }
    let meta = target.metadata()?;
    let size = meta.len();
    let mime = mime_type(target);
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("download");
    let disposition = content_disposition(name);

    let (start, end, status) = match range.and_then(parse_range) {
        Some((start, end)) if start < size => {
            let end = end.unwrap_or(size - 1).min(size - 1);
            (start, end, StatusCode::PARTIAL_CONTENT)
        }
        Some(_) => {
            return Ok((
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{size}"))],
            )
                .into_response());
        }
        None => (0, size.saturating_sub(1), StatusCode::OK),
    };
    let length = if size == 0 { 0 } else { end - start + 1 };
    let mut file = tokio::fs::File::open(target).await?;
    if start > 0 {
        file.seek(std::io::SeekFrom::Start(start)).await?;
    }
    let stream = ReaderStream::new(file.take(length));
    let mut response = Response::new(Body::from_stream(stream));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&mime)
            .unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&length.to_string()).unwrap(),
    );
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&disposition).unwrap_or(HeaderValue::from_static("attachment")),
    );
    if status == StatusCode::PARTIAL_CONTENT {
        headers.insert(
            header::CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes {start}-{end}/{size}")).unwrap(),
        );
    }
    Ok(response)
}

pub async fn download_zip_response(
    state: &std::sync::Arc<AppState>,
    user: &AuthUser,
    requested: &str,
) -> AppResult<Response> {
    let target = resolve_under_root(&state.cfg.storage_root, requested)?;
    check_access(state, user, &target, AccessMode::Read)?;
    if !target.is_dir() {
        return Err(AppError::BadRequest("不是一个目录".into()));
    }
    let tmp_dir = state.cfg.data_dir.join("tmp");
    std::fs::create_dir_all(&tmp_dir)?;
    let zip_path = tmp_dir.join(format!("{}.zip", random_hex(8)));
    let zip_for_task = zip_path.clone();
    let target_for_task = target.clone();
    let state_for_task = state.clone();
    let user_for_task = user.clone();
    tokio::task::spawn_blocking(move || {
        build_zip(&state_for_task, &user_for_task, &target_for_task, &zip_for_task)
    })
    .await
    .map_err(AppError::internal)??;

    let file = tokio::fs::File::open(&zip_path).await?;
    let size = file.metadata().await?.len();
    let stream = ReaderStream::new(file);
    let name = format!(
        "{}.zip",
        target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("archive")
    );
    let cleanup_path = zip_path.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
        let _ = tokio::fs::remove_file(cleanup_path).await;
    });

    let mut response = Response::new(Body::from_stream(stream));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&size.to_string()).unwrap(),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&content_disposition(&name))
            .unwrap_or(HeaderValue::from_static("attachment")),
    );
    Ok(response)
}

/// Pack a directory up.
///
/// What goes in is what the caller may see.  A folder the caller may
/// not see is not in the archive at all, and neither is anything under
/// it: without that, a key that can list a directory could pack the
/// whole of it up and take the parts it was not allowed to read.
fn build_zip(
    state: &AppState,
    user: &crate::models::AuthUser,
    root: &Path,
    zip_path: &Path,
) -> AppResult<()> {
    let file = std::fs::File::create(zip_path)?;
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o644);
    let dir_options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
    let base = root.parent().unwrap_or(root);
    for entry in walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            entry.depth() == 0
                || crate::permissions::can_access(
                    state,
                    user,
                    entry.path(),
                    crate::permissions::AccessMode::Read,
                )
        })
        .filter_map(Result::ok)
    {
        let path = entry.path();
        if path == root {
            continue;
        }
        let rel = path.strip_prefix(base).unwrap_or(path);
        let name = rel.to_string_lossy().replace('\\', "/");
        if name
            .split('/')
            .any(|p| matches!(p, ".simplefilemanager" | ".trash" | ".uploads"))
        {
            continue;
        }
        if entry.file_type().is_dir() {
            writer.add_directory(format!("{name}/"), dir_options)?;
        } else if entry.file_type().is_file() {
            writer.start_file(name, options)?;
            let mut src = std::fs::File::open(path)?;
            std::io::copy(&mut src, &mut writer)?;
        }
    }
    writer.finish()?;
    Ok(())
}

// ---- thumbnails ------------------------------------------------------

pub async fn thumbnail(
    state: &AppState,
    user: &AuthUser,
    requested: &str,
    size: u32,
) -> AppResult<Vec<u8>> {
    let target = resolve_under_root(&state.cfg.storage_root, requested)?;
    check_access(state, user, &target, AccessMode::Read)?;
    if !target.is_file() {
        return Err(AppError::NotFound("找不到这个文件".into()));
    }
    let size = size.clamp(32, 1024);
    let meta = target.metadata()?;
    let stamp = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let key = sha256_hex(format!("{}:{}:{}", target.to_string_lossy(), stamp, size).as_bytes());
    let cache_path = state.cfg.thumbnails_dir().join(format!("{key}.jpg"));
    if let Ok(bytes) = std::fs::read(&cache_path) {
        return Ok(bytes);
    }
    let target_for_task = target.clone();
    let cache_for_task = cache_path.clone();
    let bytes = tokio::task::spawn_blocking(move || {
        make_thumbnail(&target_for_task, size, &cache_for_task)
    })
    .await
    .map_err(AppError::internal)??;
    Ok(bytes)
}

fn make_thumbnail(path: &Path, size: u32, cache: &Path) -> AppResult<Vec<u8>> {
    let img = image::ImageReader::open(path)
        .map_err(|e| AppError::Unsupported(format!("打不开这张图片：{e}")))?
        .with_guessed_format()
        .map_err(|e| AppError::Unsupported(format!("认不出图片格式：{e}")))?
        .decode()
        .map_err(|e| AppError::Unsupported(format!("解不了这张图片：{e}")))?;
    let thumb = img.thumbnail(size, size);
    let mut buf = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 82);
    encoder
        .encode_image(&thumb)
        .map_err(|e| AppError::Unsupported(format!("生成缩略图失败：{e}")))?;
    if let Some(parent) = cache.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(cache, &buf);
    Ok(buf)
}

// ---- chunked uploads -------------------------------------------------

/// Whether `id` is shaped like an id the service hands out: exactly 32
/// hex characters and nothing else.
fn is_upload_id(id: &str) -> bool {
    id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit())
}

pub struct UploadManager {
    root: PathBuf,
    max_chunk: usize,
}

impl UploadManager {
    pub fn new(state: &AppState) -> Self {
        Self {
            root: state.cfg.uploads_dir(),
            max_chunk: state.cfg.max_chunk_bytes,
        }
    }

    /// The id is generated by the service as 32 hex characters. It comes
    /// back in a query string and is joined into a path, so anything
    /// else -- `..`, a slash, an absolute path -- is not an upload and
    /// is refused before it can name a directory outside the uploads
    /// folder. `abandon` removes the directory, which makes this a
    /// delete-anything hole rather than a read one.
    fn dir(&self, id: &str) -> AppResult<PathBuf> {
        if !is_upload_id(id) {
            return Err(AppError::BadRequest("upload_id 不合法".into()));
        }
        Ok(self.root.join(id))
    }

    fn meta_path(&self, id: &str) -> AppResult<PathBuf> {
        Ok(self.dir(id)?.join("meta.json"))
    }

    fn read_meta(&self, id: &str) -> AppResult<Value> {
        let text = std::fs::read_to_string(self.meta_path(id)?)
            .map_err(|_| AppError::NotFound("找不到这个上传".into()))?;
        serde_json::from_str(&text).map_err(|_| AppError::BadRequest("上传信息损坏".into()))
    }

    fn write_meta(&self, id: &str, meta: &Value) -> AppResult<()> {
        let text = serde_json::to_string_pretty(meta).map_err(AppError::internal)?;
        std::fs::write(self.meta_path(id)?, text)?;
        Ok(())
    }

    fn received(&self, id: &str) -> Vec<u32> {
        let mut out = Vec::new();
        // A malformed id has no directory, so it has no chunks either.
        let Ok(dir) = self.dir(id) else {
            return out;
        };
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if let Some(stem) = name.strip_suffix(".part") {
                    if let Ok(index) = stem.parse::<u32>() {
                        out.push(index);
                    }
                }
            }
        }
        out.sort_unstable();
        out
    }

        // Uploading a file needs the target, the name, the size, the
        // type, the fingerprint and the totals: a struct would only
        // move the same eight values around.
        #[allow(clippy::too_many_arguments)]
    pub fn init(
        &self,
        target_dir: &Path,
        name: &str,
        size: u64,
        total_chunks: u32,
        rel_dir: &str,
        owner: &str,
        fingerprint: &str,
    ) -> AppResult<Value> {
        self.sweep_stale();
        std::fs::create_dir_all(&self.root)?;
        let sub = safe_subdir(target_dir, rel_dir)?;
        let mut made_dir = false;
        if !rel_dir.trim().is_empty() && !sub.exists() {
            std::fs::create_dir_all(&sub)?;
            made_dir = true;
        }
        let dest = sub.join(name);
        let existing = if dest.exists() {
            let st = dest.metadata()?;
            Some(json!({
                "name": name,
                "size": st.len(),
                "is_dir": st.is_dir(),
                "modified": st.modified().ok().map(format_human).unwrap_or_default(),
            }))
        } else {
            None
        };

        if let Some(waiting) = self.find_waiting(&sub, name, size, total_chunks, owner, fingerprint)
        {
            let mut meta = self.read_meta(&waiting)?;
            if let Some(obj) = meta.as_object_mut() {
                obj.insert("resumed".into(), json!(true));
            }
            let received = self.received(&waiting);
            let mut response = meta;
            if let Some(obj) = response.as_object_mut() {
                obj.insert("upload_id".into(), json!(waiting));
                obj.insert("existing".into(), existing.unwrap_or(Value::Null));
                obj.insert("received".into(), json!(received));
            }
            return Ok(response);
        }

        let id = random_hex(16);
        let meta = json!({
            "id": id,
            "name": name,
            "target_dir": sub.to_string_lossy(),
            "rel_dir": rel_dir,
            "size": size,
            "total_chunks": total_chunks,
            "made_dir": made_dir,
            "owner": owner,
            "fingerprint": fingerprint,
            "created_at": now_secs(),
        });
        std::fs::create_dir_all(self.dir(&id)?)?;
        self.write_meta(&id, &meta)?;
        Ok(json!({
            "upload_id": id,
            "existing": existing,
            "received": [],
            "id": id,
            "name": name,
            "target_dir": sub.to_string_lossy(),
            "rel_dir": rel_dir,
            "size": size,
            "total_chunks": total_chunks,
            "made_dir": made_dir,
            "owner": owner,
            "fingerprint": fingerprint,
            "created_at": now_secs(),
        }))
    }

    fn find_waiting(
        &self,
        target_dir: &Path,
        name: &str,
        size: u64,
        total_chunks: u32,
        owner: &str,
        fingerprint: &str,
    ) -> Option<String> {
        let entries = std::fs::read_dir(&self.root).ok()?;
        for entry in entries.flatten() {
            let id = entry.file_name().to_string_lossy().to_string();
            let Ok(text) = std::fs::read_to_string(entry.path().join("meta.json")) else {
                continue;
            };
            let Ok(meta) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let same = meta.get("name").and_then(|v| v.as_str()) == Some(name)
                && meta.get("size").and_then(|v| v.as_u64()) == Some(size)
                && meta.get("total_chunks").and_then(|v| v.as_u64()) == Some(total_chunks as u64)
                && meta.get("owner").and_then(|v| v.as_str()) == Some(owner)
                && meta.get("fingerprint").and_then(|v| v.as_str()) == Some(fingerprint)
                && meta.get("target_dir").and_then(|v| v.as_str())
                    == Some(target_dir.to_string_lossy().as_ref());
            if same {
                let received = self.received(&id).len() as u32;
                if received < total_chunks {
                    return Some(id);
                }
            }
        }
        None
    }

    /// Where a finished upload will land.
    ///
    /// The target directory and the file name are read back from
    /// meta.json in the upload's own folder. That file is written by
    /// the service, but the folder is inside the storage root, so an
    /// upload whose chosen name is `meta.json` can replace a sibling
    /// upload's metadata and point it anywhere on the host. The values
    /// are therefore not trusted: the directory is resolved under the
    /// storage root again, and the name is reduced to a bare file name.
    fn destination(&self, state: &AppState, meta: &Value) -> AppResult<PathBuf> {
        let target_dir = meta
            .get("target_dir")
            .and_then(|v| v.as_str())
            .ok_or_else(|| AppError::BadRequest("上传信息损坏".into()))?;
        let name = meta
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| AppError::BadRequest("上传信息损坏".into()))?;
        let dir = resolve_under_root(&state.cfg.storage_root, target_dir)?;
        let name = safe_filename(name)
            .ok_or_else(|| AppError::BadRequest("文件名不合法".into()))?;
        Ok(dir.join(name))
    }

    pub fn target_path(&self, state: &AppState, id: &str) -> AppResult<PathBuf> {
        let meta = self.read_meta(id)?;
        self.destination(state, &meta)
    }

    pub fn write_chunk(&self, id: &str, index: u32, data: &[u8]) -> AppResult<Value> {
        let meta = self.read_meta(id)?;
        let total = meta
            .get("total_chunks")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;
        if index >= total {
            return Err(AppError::BadRequest("分片编号不合法".into()));
        }
        if data.len() > self.max_chunk {
            return Err(AppError::PayloadTooLarge(format!(
                "块大小超过 {} MB",
                self.max_chunk / 1024 / 1024
            )));
        }
        let path = self.dir(id)?.join(format!("{index:06}.part"));
        std::fs::write(path, data)?;
        Ok(json!({
            "received": self.received(id),
            "index": index,
            "size": data.len(),
        }))
    }

    pub fn status(&self, id: &str) -> AppResult<Value> {
        let meta = self.read_meta(id)?;
        let mut response = meta;
        if let Some(obj) = response.as_object_mut() {
            obj.insert("received".into(), json!(self.received(id)));
            obj.insert("upload_id".into(), json!(id));
        }
        Ok(response)
    }

    pub fn complete(&self, state: &AppState, id: &str, overwrite: &str) -> AppResult<Value> {
        let meta = self.read_meta(id)?;
        let destination = self.destination(state, &meta)?;
        // Both are the cleaned values that came out of `destination`,
        // not the raw strings from meta.json.
        let target_dir = destination
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| state.cfg.storage_root.clone());
        let name = destination
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("upload")
            .to_string();
        let total = meta
            .get("total_chunks")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;
        let expected_size = meta.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
        let received = self.received(id);
        let missing: Vec<u32> = (0..total).filter(|i| !received.contains(i)).collect();
        if !missing.is_empty() {
            return Err(AppError::BadRequest(format!(
                "还有 {} 个分片没有上传",
                missing.len()
            )));
        }

        let mut dest = destination;
        if dest.exists() && dest.is_dir() {
            return Err(AppError::Conflict(format!(
                "{name} 是一个文件夹，不能用文件替换"
            )));
        }
        if dest.exists() {
            match overwrite {
                "never" | "" => {
                    let st = dest.metadata()?;
                    let existing = json!({
                        "name": name,
                        "size": st.len(),
                        "is_dir": st.is_dir(),
                        "modified": st.modified().ok().map(format_human).unwrap_or_default(),
                    });
                    return Err(AppError::Conflict(format!("{name} 已经存在: {}", existing)));
                }
                "rename" => dest = free_name(&target_dir, &name),
                "replace" => {
                    crate::versions::snapshot(state, &dest, "被上传的新文件覆盖")?;
                }
                other => {
                    return Err(AppError::BadRequest(format!("不认识的覆盖方式：{other}")));
                }
            }
        }

        let tmp = temp_name_for(&dest);
        let mut out = std::fs::File::create(&tmp)?;
        let mut total_bytes = 0u64;
        for index in 0..total {
            let part = self.dir(id)?.join(format!("{index:06}.part"));
            let mut src = std::fs::File::open(&part)?;
            total_bytes += std::io::copy(&mut src, &mut out)?;
        }
        out.flush()?;
        drop(out);
        if expected_size > 0 && total_bytes != expected_size {
            let _ = std::fs::remove_file(&tmp);
            return Err(AppError::BadRequest(format!(
                "文件大小不符：预期 {expected_size} 字节，实际 {total_bytes} 字节"
            )));
        }
        move_into_place(&tmp, &dest, overwrite == "replace").map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            AppError::internal(e)
        })?;
        let _ = self.dir(id).and_then(|d| std::fs::remove_dir_all(&d).map_err(AppError::from));
        state.invalidate_size(&dest);
        crate::upload_log::record(state, None, &dest, total_bytes);
        Ok(json!({
            "success": true,
            "name": dest.file_name().and_then(|n| n.to_str()).unwrap_or(""),
            "path": virtual_path(&state.cfg.storage_root, &dest),
            "size": total_bytes,
            "replaced": overwrite == "replace",
        }))
    }

    pub fn abandon(&self, id: &str) -> AppResult<Value> {
        let dir = self.dir(id)?;
        if dir.exists() {
            std::fs::remove_dir_all(dir)?;
        }
        Ok(json!({"success": true}))
    }

    pub fn sweep_stale(&self) {
        let cutoff = now_secs() - 24 * 3600;
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let stale = std::fs::read_to_string(path.join("meta.json"))
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .and_then(|meta| meta.get("created_at").and_then(|v| v.as_i64()))
                .map(|created| created < cutoff)
                .unwrap_or(false);
            if stale {
                let _ = std::fs::remove_dir_all(path);
            }
        }
    }
}

pub fn safe_subdir(target_dir: &Path, rel_dir: &str) -> AppResult<PathBuf> {
    // target_dir has already been resolved by resolve_under_root; joining
    // lexically keeps the normal (non-verbatim) Windows path the API
    // speaks in.
    let target = target_dir.to_path_buf();
    let mut out = target.clone();
    for part in rel_dir.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err(AppError::BadRequest("目录不能跳出目标位置".into()));
        }
        out.push(part);
    }
    if !out.starts_with(&target) {
        return Err(AppError::BadRequest("目录不能跳出目标位置".into()));
    }
    Ok(out)
}

#[cfg(test)]
mod upload_tests {
    use super::*;

    #[test]
    fn an_upload_id_is_32_hex_characters_and_nothing_else() {
        assert!(is_upload_id("0123456789abcdef0123456789abcdef"));
        assert!(is_upload_id("ABCDEF0123456789ABCDEF0123456789"));
        // The id names a directory that `abandon` removes. Each of
        // these would name something outside the uploads folder.
        for bad in [
            "",
            "0123456789abcdef0123456789abcde",  // one short
            "0123456789abcdef0123456789abcdef0", // one long
            "../../../../../probe-dir",
            "..",
            "/etc/passwd",
            "0123456789abcdef0123456789abcd f",
            "0123456789abcdef0123456789abcd-f",
            "０１２３４５６７８９０１２３４５６７８９０１２３４５",
        ] {
            assert!(!is_upload_id(bad), "should refuse {bad:?}");
        }
    }
}

#[cfg(test)]
mod move_tests {
    use super::*;
    use crate::config::Config;
    use crate::state::AppState;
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

    fn admin() -> AuthUser {
        AuthUser {
            id: "u1".into(),
            username: "admin".into(),
            role: "admin".into(),
            scopes: None,
            token_id: None,
            default_mode: None,
            max_mode: None,
            sandbox: None,
        }
    }

    #[test]
    fn a_move_refuses_a_name_that_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.txt"), b"a").unwrap();
        std::fs::write(root.join("b.txt"), b"b").unwrap();
        let state = state_at(root.clone());

        let err = move_path(&state, &admin(), "/a.txt", "/b.txt", "never").unwrap_err();
        assert!(matches!(err, AppError::Conflict(_)), "got {err:?}");
        // Nothing moved.
        assert!(root.join("a.txt").exists());
        assert_eq!(std::fs::read(root.join("b.txt")).unwrap(), b"b");
    }

    #[test]
    fn a_move_can_pick_another_name() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.txt"), b"a").unwrap();
        std::fs::write(root.join("b.txt"), b"b").unwrap();
        let state = state_at(root.clone());

        move_path(&state, &admin(), "/a.txt", "/b.txt", "rename").unwrap();
        assert!(!root.join("a.txt").exists());
        assert_eq!(std::fs::read(root.join("b.txt")).unwrap(), b"b");
        assert_eq!(std::fs::read(root.join("b (1).txt")).unwrap(), b"a");
    }

    #[test]
    fn a_move_can_take_the_place_of_what_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.txt"), b"a").unwrap();
        std::fs::write(root.join("b.txt"), b"b").unwrap();
        let state = state_at(root.clone());

        move_path(&state, &admin(), "/a.txt", "/b.txt", "replace").unwrap();
        assert!(!root.join("a.txt").exists());
        assert_eq!(std::fs::read(root.join("b.txt")).unwrap(), b"a");
    }

    #[test]
    fn a_move_does_not_replace_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.txt"), b"a").unwrap();
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("docs/keep.txt"), b"keep").unwrap();
        let state = state_at(root.clone());

        let err = move_path(&state, &admin(), "/a.txt", "/docs", "replace").unwrap_err();
        assert!(matches!(err, AppError::Conflict(_)), "got {err:?}");
        // The folder and what is in it are still there.
        assert_eq!(std::fs::read(root.join("docs/keep.txt")).unwrap(), b"keep");
        assert!(root.join("a.txt").exists());
    }

    #[test]
    fn a_move_refuses_an_overwrite_mode_it_does_not_know() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.txt"), b"a").unwrap();
        let state = state_at(root.clone());

        // Before, this was accepted and then quietly ignored: the move
        // went through and the caller never learned that its instruction
        // had been dropped.
        let err = move_path(&state, &admin(), "/a.txt", "/b.txt", "garbage").unwrap_err();
        assert!(matches!(err, AppError::BadRequest(_)), "got {err:?}");
        assert!(root.join("a.txt").exists());
        assert!(!root.join("b.txt").exists());
    }

    #[test]
    fn a_key_that_may_not_delete_for_good_is_sent_to_the_trash() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.txt"), b"a").unwrap();
        let state = state_at(root.clone());
        let key = AuthUser {
            id: "u1".into(),
            username: "admin".into(),
            role: "admin".into(),
            scopes: Some(vec!["write".into()]),
            token_id: Some("k1".into()),
            default_mode: None,
            max_mode: None,
            sandbox: None,
        };

        let err = delete_path(&state, &key, "/a.txt", true).unwrap_err();
        assert!(matches!(err, AppError::Forbidden(_)), "got {err:?}");
        assert!(root.join("a.txt").exists(), "nothing was removed");

        // The same key may still move it to the trash, which is the
        // whole point of the rule.
        delete_path(&state, &key, "/a.txt", false).unwrap();
        assert!(!root.join("a.txt").exists());

        // A person at the keyboard keeps the power to delete for good.
        std::fs::write(root.join("b.txt"), b"b").unwrap();
        delete_path(&state, &admin(), "/b.txt", true).unwrap();
        assert!(!root.join("b.txt").exists());
    }
}

#[cfg(test)]
mod inline_tests {
    use super::*;
    use crate::config::Config;
    use crate::state::AppState;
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

    fn admin() -> AuthUser {
        AuthUser {
            id: "u1".into(),
            username: "admin".into(),
            role: "admin".into(),
            scopes: None,
            token_id: None,
            default_mode: None,
            max_mode: None,
            sandbox: None,
        }
    }

    /// The disposition header of a reply.
    fn disposition(response: &Response) -> String {
        response
            .headers()
            .get(axum::http::header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string()
    }

    #[tokio::test]
    async fn a_download_says_save_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.pdf"), b"%PDF-1.4\n").unwrap();
        let state = state_at(root.clone());

        let response = download_response(&state, &admin(), "/a.pdf", None)
            .await
            .unwrap();
        assert!(
            disposition(&response).starts_with("attachment"),
            "got {:?}",
            disposition(&response)
        );
    }

    #[tokio::test]
    async fn a_preview_says_show_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.pdf"), b"%PDF-1.4\n").unwrap();
        let state = state_at(root.clone());

        // A PDF put in an iframe is saved to disk when the server says
        // "attachment", and the page comes up blank. This is the header
        // that makes the preview work.
        let response = inline_response(&state, &admin(), "/a.pdf", None)
            .await
            .unwrap();
        assert!(
            disposition(&response).starts_with("inline"),
            "got {:?}",
            disposition(&response)
        );
    }

    #[tokio::test]
    async fn a_preview_serves_the_same_bytes_as_a_download() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let body = b"%PDF-1.4 hello\n";
        std::fs::write(root.join("a.pdf"), body).unwrap();
        let state = state_at(root.clone());

        let response = inline_response(&state, &admin(), "/a.pdf", None)
            .await
            .unwrap();
        let bytes = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        assert_eq!(bytes.as_ref(), body);
    }
}
