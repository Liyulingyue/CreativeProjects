use crate::error::{AppError, AppResult};
use crate::models::AuthUser;
use crate::state::AppState;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AccessMode {
    Read,
    Write,
}

pub fn effective_restriction(
    relative_path: &str,
    restrictions: &[(String, String)],
) -> Option<String> {
    let rel = relative_path.trim().trim_matches('/');
    let mut best: Option<&str> = None;
    let mut best_depth: i64 = -1;
    for (path, restriction) in restrictions {
        let g = path.trim().trim_matches('/');
        let matches = if g.is_empty() {
            true
        } else {
            rel == g || rel.starts_with(&format!("{g}/"))
        };
        if !matches {
            continue;
        }
        let depth = g.len() as i64;
        if depth >= best_depth {
            best = Some(restriction);
            best_depth = depth;
        }
    }
    best.map(|s| s.to_string())
}

pub fn check_access(
    state: &AppState,
    user: &AuthUser,
    target: &Path,
    mode: AccessMode,
) -> AppResult<()> {
    if !user.has_scope("read") {
        return Err(AppError::Forbidden("这个 token 没有读权限".into()));
    }
    if mode == AccessMode::Write && !user.has_scope("write") {
        return Err(AppError::Forbidden("这个 token 没有写权限".into()));
    }
    if user.is_admin() {
        return Ok(());
    }
    let root = state
        .cfg
        .storage_root
        .canonicalize()
        .unwrap_or_else(|_| state.cfg.storage_root.clone());
    let canonical = target
        .canonicalize()
        .unwrap_or_else(|_| target.to_path_buf());
    let relative = canonical
        .strip_prefix(&root)
        .map(|p| {
            p.components()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .collect::<Vec<_>>()
                .join("/")
        })
        .map_err(|_| AppError::Forbidden("没有访问这个位置的权限".into()))?;

    let restrictions = state.auth.restrictions_for(&user.id)?;
    match effective_restriction(&relative, &restrictions).as_deref() {
        None => Ok(()),
        Some("none") => Err(AppError::Forbidden("没有访问这个位置的权限".into())),
        Some("read") if mode == AccessMode::Write => {
            Err(AppError::Forbidden("这个位置是只读的".into()))
        }
        _ => Ok(()),
    }
}

pub fn can_access(state: &AppState, user: &AuthUser, target: &Path, mode: AccessMode) -> bool {
    check_access(state, user, target, mode).is_ok()
}

pub fn visible_children<'a>(
    state: &AppState,
    user: &AuthUser,
    entries: &'a [std::path::PathBuf],
) -> Vec<&'a std::path::PathBuf> {
    if user.is_admin() {
        return entries.iter().collect();
    }
    entries
        .iter()
        .filter(|entry| can_access(state, user, entry, AccessMode::Read))
        .collect()
}
