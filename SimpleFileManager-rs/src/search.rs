use crate::error::{AppError, AppResult};
use crate::models::{AuthUser, SearchItem, SearchResult};
use crate::permissions::{can_access, AccessMode};
use crate::state::AppState;
use crate::util::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const CHUNK_CHARS: usize = 1200;
const CHUNK_OVERLAP: usize = 200;
const MAX_TEXT_BYTES: u64 = 512 * 1024;
const MAX_FILENAME_SCAN: usize = 50_000;

pub fn chunk_text(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let end = (start + CHUNK_CHARS).min(chars.len());
        out.push(chars[start..end].iter().collect());
        if end == chars.len() {
            break;
        }
        start = end.saturating_sub(CHUNK_OVERLAP);
        if start == 0 {
            break;
        }
    }
    out
}

fn vector_to_blob(vector: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vector.len() * 4);
    for value in vector {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

fn blob_to_vector(blob: &[u8]) -> Vec<f32> {
    blob.chunks_exact(4)
        .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect()
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for i in 0..n {
        dot += a[i] * b[i];
        na += a[i] * a[i];
        nb += b[i] * b[i];
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

pub fn is_indexable(path: &Path) -> bool {
    let ext = extension(path);
    is_text_extension(&ext) || crate::doc_extract::is_document(path)
}

pub async fn index_file(state: &AppState, path: &Path) -> AppResult<bool> {
    if !path.is_file() || is_system_dir(path) || !is_indexable(path) {
        return Ok(false);
    }
    let meta = path.metadata()?;
    if meta.len() > crate::doc_extract::MAX_DOCUMENT_BYTES {
        return Ok(false);
    }
    let content = if crate::doc_extract::is_document(path) {
        match crate::doc_extract::extract_text(path) {
            Ok(text) => text,
            Err(_) => return Ok(false),
        }
    } else {
        if meta.len() > MAX_TEXT_BYTES {
            return Ok(false);
        }
        let raw = std::fs::read(path)?;
        String::from_utf8_lossy(&raw).to_string()
    };
    if content.trim().is_empty() {
        return Ok(false);
    }
    let chunks = chunk_text(&content);
    if chunks.is_empty() {
        return Ok(false);
    }
    let abs = path.to_string_lossy().to_string();
    // The index is filed under the key, not the host path: a data
    // directory copied to another machine keeps its vectors, and
    // re-embedding every file costs money.
    let rel = file_key(&state.cfg.storage_root, path);
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let size = meta.len() as i64;
    let chunk_count = chunks.len() as i64;

    let rel_for_db = rel.clone();
    let name_for_db = name.clone();
    let chunks_for_db = chunks.clone();
    state.search_db.call_sync(move |conn| {
        conn.execute("DELETE FROM fts_files WHERE path = ?1", [&rel_for_db])?;
        for (idx, chunk) in chunks_for_db.iter().enumerate() {
            conn.execute(
                "INSERT INTO fts_files (path, name, content, chunk_idx) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![rel_for_db, name_for_db, chunk, idx as i64],
            )?;
        }
        Ok(())
    })?;

    let rel_for_db = rel.clone();
    state.index_db.call_sync(move |conn| {
        conn.execute(
            "INSERT INTO file_index (path, mtime, size, indexed_at, chunk_count)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(path) DO UPDATE SET mtime = excluded.mtime, size = excluded.size,
             indexed_at = excluded.indexed_at, chunk_count = excluded.chunk_count, skip_reason = NULL",
            rusqlite::params![rel_for_db, mtime, size, now_secs(), chunk_count],
        )?;
        Ok(())
    })?;

    // Vectors are best-effort: a search index that still works with
    // keywords is better than a scan that stops because the embedding
    // service is down.
    if state.index_embedding_config()?.is_some() {
        let rel_for_db = rel.clone();
        state.db.call_sync(move |conn| {
            conn.execute(
                "DELETE FROM file_vectors WHERE file_path = ?1",
                [&rel_for_db],
            )?;
            Ok(())
        })?;
        for (batch_no, batch) in chunks.chunks(12).enumerate() {
            match crate::ai::embed_texts(state, batch).await {
                Ok(vectors) => {
                    let rel_for_db = rel.clone();
                    let batch_owned: Vec<String> = batch.to_vec();
                    let base_index = batch_no * 12;
                    state.db.call_sync(move |conn| {
                        for (offset, (chunk, vector)) in
                            batch_owned.iter().zip(vectors.iter()).enumerate()
                        {
                            let idx = base_index + offset;
                            let id = format!("{}#{}", sha256_hex(rel_for_db.as_bytes()), idx);
                            conn.execute(
                                "INSERT OR REPLACE INTO file_vectors (id, file_path, chunk_idx, content, vector)
                                 VALUES (?1, ?2, ?3, ?4, ?5)",
                                rusqlite::params![
                                    id,
                                    rel_for_db,
                                    idx as i64,
                                    chunk,
                                    vector_to_blob(vector)
                                ],
                            )?;
                        }
                        Ok(())
                    })?;
                }
                Err(e) => {
                    tracing::warn!("embedding failed for {}: {e}", abs);
                    break;
                }
            }
        }
    }
    Ok(true)
}

pub async fn scan_once(state: &AppState) -> AppResult<usize> {
    // A disk that is not plugged in is not an empty netdisk, and
    // scanning it would take every index row with it.  So the scan
    // waits for the disk.
    let storage_status = crate::storage::status(state);
    if !storage_status.is_ready() {
        return Ok(0);
    }
    if state
        .scan
        .running
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        )
        .is_err()
    {
        return Ok(0);
    }
    let result = scan_inner(state).await;
    state
        .scan
        .running
        .store(false, std::sync::atomic::Ordering::SeqCst);
    result
}

async fn scan_inner(state: &AppState) -> AppResult<usize> {
    let root = state.cfg.storage_root.clone();
    let excluded = excluded_paths(&root, &state.settings.get().index_exclude_dirs);
    let candidates = tokio::task::spawn_blocking(move || collect_candidates(&root, &excluded))
        .await
        .map_err(AppError::internal)?;
    let total = candidates.len();
    *state.scan.progress.lock() = (0.0, None);
    let mut indexed = 0usize;
    for (idx, path) in candidates.iter().enumerate() {
        if state.scan.is_paused() {
            break;
        }
        let meta = match path.metadata() {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        let abs = path.to_string_lossy().to_string();
        let rel = file_key(&state.cfg.storage_root, path);
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let size = meta.len() as i64;
        let known: Option<(f64, i64)> = state.index_db.call_sync(|conn| {
            let row = conn
                .query_row(
                    "SELECT mtime, size FROM file_index WHERE path = ?1",
                    [&rel],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .ok();
            Ok(row)
        })?;
        if let Some((known_mtime, known_size)) = known {
            if (known_mtime - mtime).abs() < 0.001 && known_size == size {
                *state.scan.progress.lock() =
                    ((idx + 1) as f64 / total.max(1) as f64, Some(abs.clone()));
                continue;
            }
        }
        match index_file(state, path).await {
            Ok(true) => indexed += 1,
            Ok(false) => {
                let _ = state
                    .scan
                    .skipped
                    .lock()
                    .insert(abs.clone(), "不支持或没有文字".into());
            }
            Err(e) => {
                let _ = state.scan.skipped.lock().insert(abs.clone(), e.to_string());
            }
        }
        *state.scan.progress.lock() = ((idx + 1) as f64 / total.max(1) as f64, Some(abs));
    }
    remove_missing(state)?;
    state
        .scan
        .last_scan_time
        .lock()
        .replace(chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string());
    state
        .scan
        .last_scan_files
        .store(total as u64, std::sync::atomic::Ordering::SeqCst);
    *state.scan.progress.lock() = (1.0, None);
    Ok(indexed)
}

fn collect_candidates(root: &Path, excluded: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            // A directory that is not to be indexed is not even
            // entered: walking it would read every file in it.
            if is_excluded(e.path(), excluded) {
                return false;
            }
            !is_system_dir(e.path()) && !is_hidden(e.path())
        })
        .filter_map(Result::ok)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        if is_indexable(entry.path()) {
            out.push(entry.path().to_path_buf());
        }
        if out.len() >= 200_000 {
            break;
        }
    }
    out
}

/// The directories under the storage root that are not to be indexed.
///
/// The paths are given relative to the root, the way the page shows
/// them: `未归档`.
fn excluded_paths(root: &Path, dirs: &[String]) -> Vec<PathBuf> {
    dirs.iter()
        .filter_map(|raw| {
            let trimmed = raw.trim().trim_start_matches('/');
            if trimmed.is_empty() {
                return None;
            }
            Some(root.join(trimmed))
        })
        .collect()
}

fn is_excluded(path: &Path, excluded: &[PathBuf]) -> bool {
    excluded.iter().any(|dir| path.starts_with(dir))
}

/// Whether this path is kept out of the index, and which rule says so.
///
/// The exclusion is written down as a directory relative to the root
/// -- `未归档` -- and everything under it is kept out.  The rule that
/// covers a path is the deepest one: a path under two of them is
/// excluded by the more specific one.
pub fn exclusion_of(root: &Path, path: &Path, dirs: &[String]) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    for raw in dirs {
        let trimmed = raw.trim().trim_start_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        let dir = root.join(trimmed);
        if !path.starts_with(&dir) {
            continue;
        }
        let depth = trimmed.matches('/').count() + 1;
        if best.as_ref().map(|(d, _)| depth >= *d).unwrap_or(true) {
            best = Some((depth, trimmed.to_string()));
        }
    }
    best.map(|(_, path)| path)
}

/// What the index knows about one path.
///
/// Three things are asked at once, because a person looking at a
/// folder wants to know all three: whether it will be indexed, whether
/// it has been, and why not if it has not.
pub struct IndexState {
    /// Whether the indexer will read this path at all.
    pub will_index: bool,
    /// The rule that keeps it out, if one does.
    pub excluded_by: Option<String>,
    /// Whether the file's own type is one the indexer reads.
    pub supported_type: bool,
    /// Whether it is in the index right now.
    pub indexed: bool,
    /// How many files under it are in the index.
    pub indexed_files: u64,
}

pub fn index_state(state: &AppState, path: &Path) -> IndexState {
    let root = &state.cfg.storage_root;
    let excluded_by = exclusion_of(root, path, &state.settings.get().index_exclude_dirs);
    let supported_type = if path.is_dir() {
        // A directory is not read itself; what matters is what is
        // under it, and that is counted separately.
        true
    } else {
        is_indexable(path)
    };
    let indexed = path.is_file() && indexed_file(state, path);
    let indexed_files = if path.is_dir() {
        indexed_files_under(state, path)
    } else {
        u64::from(indexed)
    };
    IndexState {
        will_index: excluded_by.is_none() && supported_type,
        excluded_by,
        supported_type,
        indexed,
        indexed_files,
    }
}

/// Whether this file is in the index.
fn indexed_file(state: &AppState, path: &Path) -> bool {
    let key = crate::util::file_key(&state.cfg.storage_root, path);
    state
        .index_db
        .call_sync(|conn| {
            Ok(conn
                .query_row(
                    "SELECT COUNT(*) FROM file_index WHERE path = ?1",
                    [&key],
                    |row| row.get::<_, i64>(0),
                )
                .unwrap_or(0)
                > 0)
        })
        .unwrap_or(false)
}

/// How many files under a directory are in the index.
///
/// The count is of the rows whose path starts with the directory's
/// key: the index holds one row per file it has read.
fn indexed_files_under(state: &AppState, path: &Path) -> u64 {
    let key = crate::util::file_key(&state.cfg.storage_root, path);
    if key.is_empty() {
        return state
            .index_db
            .call_sync(|conn| {
                Ok(conn.query_row("SELECT COUNT(*) FROM file_index", [], |row| {
                    row.get::<_, i64>(0)
                }).unwrap_or(0) as u64)
            })
            .unwrap_or(0);
    }
    // The prefix is a path, and a path may hold a `_` or a `%` --
    // both of which are wildcards in LIKE.  They are escaped, so the
    // count is of the files under this directory and not of the ones
    // whose name happens to look like it.
    let prefix = format!("{key}/");
    let escaped = prefix
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    state
        .index_db
        .call_sync(|conn| {
            Ok(conn
                .query_row(
                    "SELECT COUNT(*) FROM file_index WHERE path LIKE ?1 ESCAPE '\\'",
                    [format!("{escaped}%")],
                    |row| row.get::<_, i64>(0),
                )
                .unwrap_or(0) as u64)
        })
        .unwrap_or(0)
}

/// Write down the index rows whose files are not there.
///
/// The rows are not thrown away: a file that comes back -- because the
/// disk was plugged in again, or because somebody undid a deletion --
/// should be found again without being indexed from scratch.  What is
/// written down is the list, so that the administrator can see it and
/// decide.
fn remove_missing(state: &AppState) -> AppResult<()> {
    let known: Vec<String> = state.index_db.call_sync(|conn| {
        let mut stmt = conn.prepare("SELECT path FROM file_index")?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;
    let now = crate::util::now_secs();
    let excluded = excluded_paths(&state.cfg.storage_root, &state.settings.get().index_exclude_dirs);
    for path in known {
        // The key is resolved against the current root: the file is
        // here or it is not, whatever machine the index was built on.
        let abs = key_to_path(&state.cfg.storage_root, &path);
        if is_excluded(&abs, &excluded) {
            // The file is there, it is just not to be indexed.  Its
            // rows go away entirely -- unlike a file that is
            // missing, it is not waiting to come back.
            let _ = state.search_db.call_sync(|conn| {
                conn.execute("DELETE FROM fts_files WHERE path = ?1", [&path])?;
                Ok(())
            });
            let _ = state.db.call_sync(|conn| {
                conn.execute("DELETE FROM file_vectors WHERE file_path = ?1", [&path])?;
                Ok(())
            });
            let _ = state.index_db.call_sync(|conn| {
                conn.execute("DELETE FROM file_index WHERE path = ?1", [&path])?;
                Ok(())
            });
            continue;
        }
        if !abs.exists() {
            // The text of a file that is not there should not be
            // searchable: the words in it are not in the netdisk
            // either.  The index row stays, so that the file is
            // recognised when it comes back.
            let _ = state.search_db.call_sync(|conn| {
                conn.execute("DELETE FROM fts_files WHERE path = ?1", [&path])?;
                Ok(())
            });
            let _ = state.db.call_sync(|conn| {
                conn.execute("DELETE FROM file_vectors WHERE file_path = ?1", [&path])?;
                Ok(())
            });
            let _ = state.index_db.call_sync(|conn| {
                conn.execute(
                    "INSERT INTO missing_index (path, first_seen, last_seen)
                     VALUES (?1, ?2, ?2)
                     ON CONFLICT(path) DO UPDATE SET last_seen = ?2",
                    rusqlite::params![path, now],
                )?;
                Ok(())
            });
        }
    }
    Ok(())
}

pub async fn stats(state: &AppState) -> crate::models::IndexStats {
    let root = state.cfg.storage_root.clone();
    let excluded = excluded_paths(&root, &state.settings.get().index_exclude_dirs);
    // The walk reads every file in the tree, which on a disk full of
    // archives takes seconds.  It happens on a blocking thread, so it
    // does not hold up the other requests while it runs -- and the
    // directories that are not indexed are not walked at all.
    let (total_files, total_dirs, storage_used) = tokio::task::spawn_blocking(move || {
        walk_counts(&root, &excluded)
    })
    .await
    .unwrap_or((0, 0, 0));
    let indexed_files = state
        .index_db
        .call_sync(|conn| {
            conn.query_row("SELECT COUNT(*) FROM file_index", [], |row| {
                row.get::<_, i64>(0)
            })
        })
        .unwrap_or(0) as u64;
    let skipped = state.scan.skipped.lock();
    let unsupported_count = skipped
        .values()
        .filter(|reason| reason.contains("不支持"))
        .count() as u64;
    let failed_count = skipped.len() as u64 - unsupported_count;
    drop(skipped);
    let last_scan = state.scan.last_scan_time.lock().clone();
    crate::models::IndexStats {
        total_files,
        total_dirs,
        indexed_files,
        indexed_dirs: 0,
        storage_used,
        last_index_time: last_scan.clone(),
        last_scan_time: last_scan,
        unsupported_count,
        failed_count,
    }
}

fn walk_counts(root: &Path, excluded: &[PathBuf]) -> (u64, u64, u64) {
    let mut files = 0u64;
    let mut dirs = 0u64;
    let mut size = 0u64;
    for entry in walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            if is_excluded(e.path(), excluded) {
                return false;
            }
            !is_system_dir(e.path()) && !is_hidden(e.path())
        })
        .filter_map(Result::ok)
    {
        if entry.file_type().is_dir() {
            dirs += 1;
        } else if entry.file_type().is_file() {
            files += 1;
            size += entry.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    (files, dirs, size)
}

pub fn auto_index_status(state: &AppState) -> crate::models::AutoIndexStatus {
    let settings = state.settings.get();
    let indexed_files = state
        .index_db
        .call_sync(|conn| {
            conn.query_row("SELECT COUNT(*) FROM file_index", [], |row| {
                row.get::<_, i64>(0)
            })
        })
        .unwrap_or(0) as u64;
    crate::models::AutoIndexStatus {
        enabled: settings.auto_index_enabled,
        running: state.scan.running.load(std::sync::atomic::Ordering::SeqCst),
        interval: settings.index_interval,
        debounce_seconds: settings.index_debounce_seconds,
        last_scan_time: state.scan.last_scan_time.lock().clone(),
        last_scan_files: state
            .scan
            .last_scan_files
            .load(std::sync::atomic::Ordering::SeqCst),
        indexed_files,
        pending_changes: 0,
        pending_vector_files: 0,
        yielded_for_interaction: false,
        paused_remaining: state.scan.remaining(),
        paused_indefinitely: false,
        active_hours: settings.index_active_hours.clone(),
        in_active_hours: crate::settings::active_hours_contains(
            &settings.index_active_hours,
            chrono::Local::now().time(),
        ),
        watcher: None,
    }
}

// ---- searching -------------------------------------------------------

pub fn search_filenames(
    state: &AppState,
    user: &AuthUser,
    query: &str,
    path_filter: &str,
    limit: usize,
) -> AppResult<SearchResult> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(SearchResult {
            items: Vec::new(),
            total: 0,
            query: query.to_string(),
            truncated: None,
        });
    }
    let root = state.cfg.storage_root.clone();
    let filter = if path_filter.trim().is_empty() {
        None
    } else {
        Some(resolve_under_root(&root, path_filter)?)
    };
    let needle = query.to_lowercase();
    let mut items = Vec::new();
    let mut scanned = 0usize;
    let mut truncated = false;
    for entry in walkdir::WalkDir::new(&root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || (!is_system_dir(e.path()) && !is_hidden(e.path())))
        .filter_map(Result::ok)
    {
        if scanned >= MAX_FILENAME_SCAN {
            truncated = true;
            break;
        }
        if !entry.file_type().is_file() && !entry.file_type().is_dir() {
            continue;
        }
        if let Some(filter) = &filter {
            if !entry.path().starts_with(filter) {
                continue;
            }
        }
        scanned += 1;
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if !name.contains(&needle) {
            continue;
        }
        if !can_access(state, user, entry.path(), AccessMode::Read) {
            continue;
        }
        if let Ok(node) = crate::files::file_node(state, entry.path()) {
            items.push(SearchItem {
                node,
                score: None,
                snippet: None,
            });
        }
        if items.len() >= limit {
            truncated = true;
            break;
        }
    }
    let total = items.len();
    Ok(SearchResult {
        items,
        total,
        query: query.to_string(),
        truncated: Some(truncated),
    })
}

/// Is a filed key inside the scope a search was limited to?
///
/// The scope is a folder: everything under it, and nothing beside it.
/// "docs" matches "docs/a.md" but not "docs-old/a.md".
fn in_scope(key: &str, scope: &str) -> bool {
    if scope.is_empty() {
        return true;
    }
    key == scope || key.starts_with(&format!("{scope}/"))
}

pub async fn hybrid_search(
    state: &AppState,
    user: &AuthUser,
    query: &str,
    mode: &str,
    path_filter: &str,
    top_k: usize,
) -> AppResult<Value> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(json!({"items": [], "total": 0, "query": query}));
    }
    let top_k = top_k.clamp(1, 50);
    // The scope is given as a netdisk path ("/docs") and the index is
    // filed under keys ("docs/a.md"), so the scope is turned into the
    // same shape before anything is compared.
    let scope = path_filter
        .trim()
        .trim_start_matches('/')
        .trim_end_matches('/')
        .to_string();
    let mut by_path: std::collections::HashMap<String, (f64, Option<String>, usize)> =
        std::collections::HashMap::new();
    let mut keyword_paths: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut semantic_paths: std::collections::HashSet<String> = std::collections::HashSet::new();

    if mode == "hybrid" || mode == "keyword" {
        let fts_query = format!("\"{}\"", query.replace('"', "\"\""));
        let rows: Vec<(String, f64, String)> = state.search_db.call_sync({
            let fts_query = fts_query.clone();
            let scope = scope.clone();
            move |conn| {
                let mut stmt = conn.prepare(
                    "SELECT path, bm25(fts_files) AS score,
                            snippet(fts_files, 2, '…', '…', '…', 24) AS snip
                     FROM fts_files WHERE fts_files MATCH ?1
                     ORDER BY score LIMIT ?2",
                )?;
                let rows = stmt
                    .query_map(rusqlite::params![fts_query, (top_k * 4) as i64], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, f64>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    })?
                    .filter_map(Result::ok)
                    .filter(|(path, _, _)| in_scope(path, &scope))
                    .collect();
                Ok(rows)
            }
        })?;
        for (rank, (path, bm25, snippet)) in rows.into_iter().enumerate() {
            let score = 1.0 / (1.0 + bm25.max(0.0));
            keyword_paths.insert(path.clone());
            let entry = by_path.entry(path).or_insert((0.0, None, usize::MAX));
            entry.0 += score;
            if entry.1.is_none() {
                entry.1 = Some(snippet);
            }
            entry.2 = entry.2.min(rank);
        }

        // The trigram tokenizer needs three characters. A two-character
        // Chinese word is a perfectly ordinary search, so fall back to a
        // substring scan rather than telling the user nothing was found.
        if by_path.is_empty() {
            let like = format!("%{}%", query);
            let scope = scope.clone();
            let rows: Vec<(String, String)> = state.search_db.call_sync(move |conn| {
                let mut stmt = conn.prepare(
                    "SELECT path, content FROM fts_files
                     WHERE content LIKE ?1 OR name LIKE ?1 LIMIT 200",
                )?;
                let rows = stmt
                    .query_map([like], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                    })?
                    .filter_map(Result::ok)
                    .filter(|(path, _)| in_scope(path, &scope))
                    .collect();
                Ok(rows)
            })?;
            for (rank, (path, content)) in rows.into_iter().enumerate() {
                let snippet = content.chars().take(160).collect::<String>();
                keyword_paths.insert(path.clone());
                by_path.entry(path).or_insert((1.0, Some(snippet), rank));
            }
        }
    }

    // The semantic channel is optional infrastructure. When it is
    // missing, or when it cannot be reached, the keyword channel still
    // has something to offer, so "hybrid" carries on with a note rather
    // than failing -- but "semantic" was the whole request, and
    // answering it with an empty list would read as "nothing matched".
    let wants_semantic = mode == "hybrid" || mode == "semantic";
    let mut semantic_error: Option<String> = None;
    if wants_semantic {
        match state.search_embedding_config() {
            Ok(Some(_)) => match crate::ai::embed_query(state, query).await {
                Ok(vector) => {
                    let rows: Vec<(String, Vec<u8>, String)> = state.db.call_sync(|conn| {
                        let mut stmt =
                            conn.prepare("SELECT file_path, vector, content FROM file_vectors")?;
                        let rows = stmt
                            .query_map([], |row| {
                                Ok((
                                    row.get::<_, String>(0)?,
                                    row.get::<_, Vec<u8>>(1)?,
                                    row.get::<_, String>(2)?,
                                ))
                            })?
                            .filter_map(Result::ok)
                            .collect();
                        Ok(rows)
                    })?;
                    let mut scored: Vec<(String, f32, String)> = rows
                        .into_iter()
                        .map(|(path, blob, content)| {
                            let score = cosine(&vector, &blob_to_vector(&blob));
                            (path, score, content)
                        })
                        .filter(|(path, _, _)| in_scope(path, &scope))
                        .collect();
                    scored
                        .sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
                    scored.truncate(top_k * 4);
                    let _ = &scored;
                    for (rank, (path, score, content)) in scored.into_iter().enumerate() {
                        semantic_paths.insert(path.clone());
                        let entry = by_path.entry(path).or_insert((0.0, None, usize::MAX));
                        entry.0 += score as f64;
                        if entry.1.is_none() {
                            entry.1 = Some(content.chars().take(160).collect());
                        }
                        entry.2 = entry.2.min(rank);
                    }
                }
                // The service is configured but did not answer. The
                // keyword half of a hybrid search is still worth having;
                // a semantic-only search has nothing left.
                Err(e) => semantic_error = Some(e.to_string()),
            },
            Ok(None) => {
                semantic_error = Some("还没有配置向量服务，语义搜索没有运行".into());
            }
            Err(e) => semantic_error = Some(e.to_string()),
        }
    }
    if mode == "semantic" {
        if let Some(reason) = &semantic_error {
            return Err(AppError::ServiceUnavailable(format!(
                "{reason}。可以在「设置 → 模型服务」里添加向量服务，或者改用「混合」/「仅关键词」。"
            )));
        }
    }

    let mut ranked: Vec<(String, f64, Option<String>, usize)> = by_path
        .into_iter()
        .map(|(path, (score, snippet, rank))| (path, score, snippet, rank))
        .collect();
    ranked.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.3.cmp(&b.3))
    });
    ranked.truncate(top_k);

    let mut results = Vec::new();
    // The counts are what the caller may see, not what was found: a
    // number that says how much is in a folder the caller may not see
    // is a small leak of its own.
    let mut keyword_hits = 0usize;
    let mut semantic_hits = 0usize;
    for (path, score, snippet, _) in ranked {
        // The index holds a key; the file is found by resolving it
        // against the root this installation is running on.
        let target = key_to_path(&state.cfg.storage_root, &path);
        if !target.exists() || !can_access(state, user, &target, AccessMode::Read) {
            continue;
        }
        if let Ok(node) = crate::files::file_node(state, &target) {
            let preview = snippet.unwrap_or_default();
            let mut sources = Vec::new();
            if keyword_paths.contains(&path) {
                sources.push("keyword");
                keyword_hits += 1;
            }
            if semantic_paths.contains(&path) {
                sources.push("semantic");
                semantic_hits += 1;
            }
            results.push(json!({
                "path": node.path,
                "name": node.name,
                "preview": preview,
                "score": score,
                "sources": sources,
                "chunk_idx": 0,
                "text_len": preview.chars().count(),
            }));
        }
    }
    Ok(json!({
        "results": results,
        "keyword_count": keyword_hits,
        "semantic_count": semantic_hits,
        // Said out loud, so the page can show that the semantic half did
        // not run instead of a silent "0 路".
        "semantic_error": semantic_error,
        "query": query,
    }))
}

/// The index rows whose files are not there.
///
/// They are not thrown away: a file that comes back should be found
/// again.  But somebody has to be able to see them and say "these are
/// gone for good", so they are listed here and can be cleared.
pub fn missing_index(state: &AppState) -> AppResult<Vec<Value>> {
    let rows: Vec<(String, i64, i64)> = state.index_db.call_sync(|conn| {
        let mut stmt = conn.prepare(
            "SELECT path, first_seen, last_seen FROM missing_index ORDER BY last_seen DESC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;
    Ok(rows
        .into_iter()
        .map(|(path, first_seen, last_seen)| {
            json!({
                "path": virtual_from_key(&path),
                "first_seen": first_seen,
                "last_seen": last_seen,
            })
        })
        .collect())
}

/// Forget the index rows whose files are not there.
///
/// This is the administrator saying "these are gone for good": the
/// rows are dropped, and the text that was indexed with them.
pub fn clear_missing_index(state: &AppState) -> AppResult<usize> {
    let paths: Vec<String> = state.index_db.call_sync(|conn| {
        let mut stmt = conn.prepare("SELECT path FROM missing_index")?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;
    let count = paths.len();
    for path in &paths {
        let _ = state.index_db.call_sync(|conn| {
            conn.execute("DELETE FROM file_index WHERE path = ?1", [path])?;
            conn.execute("DELETE FROM missing_index WHERE path = ?1", [path])?;
            Ok(())
        });
        let _ = state.search_db.call_sync(|conn| {
            conn.execute("DELETE FROM fts_files WHERE path = ?1", [path])?;
            Ok(())
        });
        let _ = state.db.call_sync(|conn| {
            conn.execute("DELETE FROM file_vectors WHERE file_path = ?1", [path])?;
            Ok(())
        });
    }
    Ok(count)
}

/// How many index rows point at files that are not there.
pub fn missing_count(state: &AppState) -> i64 {
    state
        .index_db
        .call_sync(|conn| {
            let total: i64 =
                conn.query_row("SELECT COUNT(*) FROM missing_index", [], |row| row.get(0))?;
            Ok(total)
        })
        .unwrap_or(0)
}

/// The files that have vectors, and how far along each one is.
///
/// The vectors live in the main database and the chunk counts live in
/// the index database, so the two are joined here rather than in SQL.
/// The path handed out is the netdisk one: a host path tells the reader
/// more about the machine than they need to know, and the delete button
/// wants the same shape back.
/// The files that have vectors, as far as the caller may see them.
///
/// The list is a list of the whole netdisk, and each row carries a
/// piece of the text of the file.  A file the caller may not read is
/// not in it, preview and all.
pub fn indexed_files(
    state: &AppState,
    user: &crate::models::AuthUser,
) -> AppResult<Vec<Value>> {
    let embedded: Vec<(String, i64, String)> = state.db.call_sync(|conn| {
        let mut stmt = conn.prepare(
            "SELECT file_path, COUNT(*), MIN(content)
             FROM file_vectors GROUP BY file_path ORDER BY file_path",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;

    // How many chunks each file was split into, whether or not all of
    // them made it into the vector store.
    let planned: std::collections::HashMap<String, i64> = state.index_db.call_sync(|conn| {
        let mut stmt = conn.prepare("SELECT path, chunk_count FROM file_index")?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;

    Ok(embedded
        .into_iter()
        .filter(|(key, _, _)| {
            let path = crate::util::key_to_path(&state.cfg.storage_root, key);
            crate::permissions::can_access(
                state,
                user,
                &path,
                crate::permissions::AccessMode::Read,
            )
        })
        .map(|(key, chunks, preview)| {
            let total = planned.get(&key).copied().unwrap_or(chunks);
            let percent = if total > 0 {
                ((chunks * 100) / total).clamp(0, 100)
            } else {
                0
            };
            json!({
                "id": sha256_hex(key.as_bytes()),
                "file_path": virtual_from_key(&key),
                "chunk_count": chunks,
                "total_chunks": total,
                "percent": percent,
                "content_preview": preview.chars().take(200).collect::<String>(),
            })
        })
        .collect())
}

/// How much of the index has been turned into vectors.
///
/// Three numbers, because they answer three different questions: how
/// many files the index knows, how many chunks have a vector, and how
/// many chunks there were to begin with.
pub struct IndexTotals {
    pub files: i64,
    pub vectors: i64,
    pub chunks: i64,
}

impl IndexTotals {
    /// The share of the index that can be searched by meaning.
    pub fn semantic_percent(&self) -> i64 {
        if self.chunks <= 0 {
            0
        } else {
            ((self.vectors * 100) / self.chunks).clamp(0, 100)
        }
    }
}

pub fn index_totals(state: &AppState) -> IndexTotals {
    let vectors = state
        .db
        .call_sync(|conn| {
            conn.query_row("SELECT COUNT(*) FROM file_vectors", [], |row| {
                row.get::<_, i64>(0)
            })
        })
        .unwrap_or(0);
    let files = state
        .db
        .call_sync(|conn| {
            conn.query_row("SELECT COUNT(DISTINCT file_path) FROM file_vectors", [], |row| {
                row.get::<_, i64>(0)
            })
        })
        .unwrap_or(0);
    let chunks = state
        .index_db
        .call_sync(|conn| {
            conn.query_row(
                "SELECT COALESCE(SUM(chunk_count), 0) FROM file_index",
                [],
                |row| row.get::<_, i64>(0),
            )
        })
        .unwrap_or(0);
    IndexTotals {
        files,
        vectors,
        chunks,
    }
}

pub fn clear(state: &AppState) -> AppResult<()> {
    state.search_db.call_sync(|conn| {
        conn.execute("DELETE FROM fts_files", [])?;
        Ok(())
    })?;
    state.index_db.call_sync(|conn| {
        conn.execute("DELETE FROM file_index", [])?;
        Ok(())
    })?;
    state.db.call_sync(|conn| {
        conn.execute("DELETE FROM file_vectors", [])?;
        Ok(())
    })?;
    Ok(())
}

pub fn remove_file(state: &AppState, path: &Path) -> AppResult<()> {
    let key = file_key(&state.cfg.storage_root, path);
    state.search_db.call_sync(|conn| {
        conn.execute("DELETE FROM fts_files WHERE path = ?1", [&key])?;
        Ok(())
    })?;
    state.index_db.call_sync(|conn| {
        conn.execute("DELETE FROM file_index WHERE path = ?1", [&key])?;
        Ok(())
    })?;
    state.db.call_sync(|conn| {
        conn.execute("DELETE FROM file_vectors WHERE file_path = ?1", [&key])?;
        Ok(())
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_under_an_excluded_directory_is_excluded() {
        let root = Path::new("/srv/sda/netdisk");
        let dirs = vec!["未归档".to_string()];
        assert_eq!(
            exclusion_of(root, Path::new("/srv/sda/netdisk/未归档/PPTs/a.pptx"), &dirs),
            Some("未归档".to_string())
        );
        assert_eq!(
            exclusion_of(root, Path::new("/srv/sda/netdisk/健康档案"), &dirs),
            None
        );
    }

    #[test]
    fn a_directory_with_the_same_start_is_not_excluded() {
        let root = Path::new("/srv/sda/netdisk");
        let dirs = vec!["doc".to_string()];
        // "doc-old" is not under "doc".
        assert_eq!(
            exclusion_of(root, Path::new("/srv/sda/netdisk/doc-old/a.txt"), &dirs),
            None
        );
        assert_eq!(
            exclusion_of(root, Path::new("/srv/sda/netdisk/doc/a.txt"), &dirs),
            Some("doc".to_string())
        );
    }

    #[test]
    fn the_deepest_exclusion_is_the_one_that_is_named() {
        let root = Path::new("/srv/sda/netdisk");
        let dirs = vec!["a".to_string(), "a/b".to_string()];
        assert_eq!(
            exclusion_of(root, Path::new("/srv/sda/netdisk/a/b/c.txt"), &dirs),
            Some("a/b".to_string())
        );
        assert_eq!(
            exclusion_of(root, Path::new("/srv/sda/netdisk/a/x.txt"), &dirs),
            Some("a".to_string())
        );
    }
}
