use crate::error::{AppError, AppResult};
use crate::models::{AuthUser, FileNode, SearchItem, SearchResult};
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

fn is_system_dir(path: &Path) -> bool {
    path.components().any(|c| {
        let part = c.as_os_str().to_string_lossy();
        matches!(
            part.as_ref(),
            ".simplefilemanager" | ".trash" | ".uploads" | ".versions"
        )
    })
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

    let abs_for_db = abs.clone();
    let name_for_db = name.clone();
    let chunks_for_db = chunks.clone();
    state.search_db.call_sync(move |conn| {
        conn.execute("DELETE FROM fts_files WHERE path = ?1", [&abs_for_db])?;
        for (idx, chunk) in chunks_for_db.iter().enumerate() {
            conn.execute(
                "INSERT INTO fts_files (path, name, content, chunk_idx) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![abs_for_db, name_for_db, chunk, idx as i64],
            )?;
        }
        Ok(())
    })?;

    let abs_for_db = abs.clone();
    state.index_db.call_sync(move |conn| {
        conn.execute(
            "INSERT INTO file_index (path, mtime, size, indexed_at, chunk_count)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(path) DO UPDATE SET mtime = excluded.mtime, size = excluded.size,
             indexed_at = excluded.indexed_at, chunk_count = excluded.chunk_count, skip_reason = NULL",
            rusqlite::params![abs_for_db, mtime, size, now_secs(), chunk_count],
        )?;
        Ok(())
    })?;

    // Vectors are best-effort: a search index that still works with
    // keywords is better than a scan that stops because the embedding
    // service is down.
    if state.current_embedding_config()?.is_some() {
        let abs_for_db = abs.clone();
        state.db.call_sync(move |conn| {
            conn.execute(
                "DELETE FROM file_vectors WHERE file_path = ?1",
                [&abs_for_db],
            )?;
            Ok(())
        })?;
        for (batch_no, batch) in chunks.chunks(12).enumerate() {
            match crate::ai::embed_texts(state, batch).await {
                Ok(vectors) => {
                    let abs_for_db = abs.clone();
                    let batch_owned: Vec<String> = batch.to_vec();
                    let base_index = batch_no * 12;
                    state.db.call_sync(move |conn| {
                        for (offset, (chunk, vector)) in
                            batch_owned.iter().zip(vectors.iter()).enumerate()
                        {
                            let idx = base_index + offset;
                            let id = format!(
                                "{}#{}",
                                sha256_hex(abs_for_db.as_bytes()),
                                idx
                            );
                            conn.execute(
                                "INSERT OR REPLACE INTO file_vectors (id, file_path, chunk_idx, content, vector)
                                 VALUES (?1, ?2, ?3, ?4, ?5)",
                                rusqlite::params![
                                    id,
                                    abs_for_db,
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
    let candidates = tokio::task::spawn_blocking(move || collect_candidates(&root))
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
                    [&abs],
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

fn collect_candidates(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || (!is_system_dir(e.path()) && !is_hidden(e.path())))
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

fn remove_missing(state: &AppState) -> AppResult<()> {
    let known: Vec<String> = state.index_db.call_sync(|conn| {
        let mut stmt = conn.prepare("SELECT path FROM file_index")?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;
    for path in known {
        if !Path::new(&path).exists() {
            let _ = state.index_db.call_sync(|conn| {
                conn.execute("DELETE FROM file_index WHERE path = ?1", [&path])?;
                Ok(())
            });
            let _ = state.search_db.call_sync(|conn| {
                conn.execute("DELETE FROM fts_files WHERE path = ?1", [&path])?;
                Ok(())
            });
            let _ = state.db.call_sync(|conn| {
                conn.execute("DELETE FROM file_vectors WHERE file_path = ?1", [&path])?;
                Ok(())
            });
        }
    }
    Ok(())
}

pub fn status(state: &AppState) -> crate::models::IndexStatus {
    let (progress, current) = state.scan.progress.lock().clone();
    let indexed = state
        .index_db
        .call_sync(|conn| {
            conn.query_row("SELECT COUNT(*) FROM file_index", [], |row| {
                row.get::<_, i64>(0)
            })
        })
        .unwrap_or(0);
    crate::models::IndexStatus {
        is_indexing: state.scan.running.load(std::sync::atomic::Ordering::SeqCst),
        progress,
        current_path: current,
        total_files: state
            .scan
            .last_scan_files
            .load(std::sync::atomic::Ordering::SeqCst),
        indexed_files: indexed as u64,
    }
}

pub fn stats(state: &AppState) -> crate::models::IndexStats {
    let (total_files, total_dirs, storage_used) = walk_counts(&state.cfg.storage_root);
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

fn walk_counts(root: &Path) -> (u64, u64, u64) {
    let mut files = 0u64;
    let mut dirs = 0u64;
    let mut size = 0u64;
    for entry in walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || (!is_system_dir(e.path()) && !is_hidden(e.path())))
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
    let mut by_path: std::collections::HashMap<String, (f64, Option<String>, usize)> =
        std::collections::HashMap::new();
    let mut keyword_paths: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut semantic_paths: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut keyword_hits = 0usize;
    let mut semantic_hits = 0usize;

    if mode == "hybrid" || mode == "keyword" {
        let fts_query = format!("\"{}\"", query.replace('"', "\"\""));
        let rows: Vec<(String, f64, String)> = state.search_db.call_sync({
            let fts_query = fts_query.clone();
            let path_filter = path_filter.to_string();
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
                    .filter(|(path, _, _)| {
                        path_filter.trim().is_empty() || path.starts_with(&path_filter)
                    })
                    .collect();
                Ok(rows)
            }
        })?;
        keyword_hits = rows.len();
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
            let path_filter = path_filter.to_string();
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
                    .filter(|(path, _)| {
                        path_filter.trim().is_empty() || path.starts_with(&path_filter)
                    })
                    .collect();
                Ok(rows)
            })?;
            keyword_hits = rows.len();
            for (rank, (path, content)) in rows.into_iter().enumerate() {
                let snippet = content.chars().take(160).collect::<String>();
                keyword_paths.insert(path.clone());
                by_path.entry(path).or_insert((1.0, Some(snippet), rank));
            }
        }
    }

    if mode == "hybrid" || mode == "semantic" {
        if state.current_embedding_config()?.is_some() {
            if let Ok(vector) = crate::ai::embed_text(state, query).await {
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
                    .filter(|(path, _, _)| {
                        path_filter.trim().is_empty() || path.starts_with(path_filter)
                    })
                    .collect();
                scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
                scored.truncate(top_k * 4);
                semantic_hits = scored.len();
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
    for (path, score, snippet, _) in ranked {
        let target = Path::new(&path);
        if !target.exists() || !can_access(state, user, target, AccessMode::Read) {
            continue;
        }
        if let Ok(node) = crate::files::file_node(state, target) {
            let preview = snippet.unwrap_or_default();
            let mut sources = Vec::new();
            if keyword_paths.contains(&path) {
                sources.push("keyword");
            }
            if semantic_paths.contains(&path) {
                sources.push("semantic");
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
        "query": query,
    }))
}

pub fn indexed_files(state: &AppState) -> AppResult<Vec<Value>> {
    state.db.call_sync(|conn| {
        let mut stmt = conn.prepare(
            "SELECT file_path, MIN(chunk_idx), COUNT(*), MIN(content)
             FROM file_vectors GROUP BY file_path ORDER BY file_path",
        )?;
        let rows = stmt
            .query_map([], |row| {
                let path: String = row.get(0)?;
                let chunks: i64 = row.get(2)?;
                let preview: String = row.get(3)?;
                let snippet: String = preview.chars().take(200).collect();
                Ok(json!({
                    "file_path": path,
                    "chunk_count": chunks,
                    "content_preview": snippet,
                }))
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })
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
    let abs = path.to_string_lossy().to_string();
    state.search_db.call_sync(|conn| {
        conn.execute("DELETE FROM fts_files WHERE path = ?1", [&abs])?;
        Ok(())
    })?;
    state.index_db.call_sync(|conn| {
        conn.execute("DELETE FROM file_index WHERE path = ?1", [&abs])?;
        Ok(())
    })?;
    state.db.call_sync(|conn| {
        conn.execute("DELETE FROM file_vectors WHERE file_path = ?1", [&abs])?;
        Ok(())
    })?;
    Ok(())
}

pub fn file_node_for(path: &Path) -> Option<FileNode> {
    let meta = path.metadata().ok()?;
    let modified = meta.modified().ok()?;
    Some(FileNode {
        name: path.file_name()?.to_str()?.to_string(),
        path: path.to_string_lossy().to_string(),
        is_dir: meta.is_dir(),
        size: if meta.is_dir() { 0 } else { meta.len() },
        modified: format_iso(modified),
        created: format_iso(meta.created().unwrap_or(modified)),
        extension: extension(path),
        mime_type: mime_type(path),
    })
}
