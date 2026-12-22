//! Moving the data directory from one place to another.
//!
//! Everything the databases file is now a key: the path relative to
//! the storage root. A key means the same file on every machine, so a
//! copy of the data directory is a working installation wherever it is
//! unpacked.
//!
//! Earlier versions filed some things under the host path -- the
//! absolute path of the file on the machine that wrote the row. Those
//! rows are still in the databases of anyone who has already run this
//! version, and they name a place that no longer exists. This module
//! rewrites them: once, at startup, and only the rows that still hold
//! an absolute path.
//!
//! The rewrite is deliberately conservative. A row whose path does
//! not start with the storage root is left alone: it was never one of
//! ours, and guessing where it belongs would be worse than leaving it.

use crate::error::AppResult;
use crate::state::AppState;
use rusqlite::{params, Connection};

/// What one rewrite changed, for the log line.
#[derive(Default, Debug)]
pub struct Rewritten {
    pub rows: usize,
}

/// Rewrite the rows that hold a host path into keys.
///
/// The keyword index is an FTS table, so its rows are updated with an
/// UPDATE rather than a DELETE and INSERT: the content of a row is
/// not something to rebuild by hand.
pub fn rewrite_paths(state: &AppState) -> AppResult<Rewritten> {
    let root = state.cfg.storage_root.clone();
    let root_text = root.to_string_lossy().to_string();
    let mut total = Rewritten::default();

    // app.db: the shares, the version history and the recognised text.
    let mut app_total = 0usize;
    state.db.call_sync(|conn| {
        for (table, column) in [
            ("shares", "path"),
            ("versions", "path"),
            ("ocr_text", "path"),
            ("ocr_pages", "path"),
        ] {
            app_total += rewrite_column(conn, table, column, &root_text)?;
        }
        Ok(())
    })?;
    total.rows += app_total;

    // file_index.db: the file list.
    let mut index_total = 0usize;
    state.index_db.call_sync(|conn| {
        index_total += rewrite_column(conn, "file_index", "path", &root_text)?;
        Ok(())
    })?;
    total.rows += index_total;

    // search.db: the keyword index.
    let mut search_total = 0usize;
    state.search_db.call_sync(|conn| {
        search_total += rewrite_column(conn, "fts_files", "path", &root_text)?;
        Ok(())
    })?;
    total.rows += search_total;

    // app.db again: the vectors, whose id is derived from the path.
    let mut vector_total = 0usize;
    state.db.call_sync(|conn| {
        let rows: Vec<(String, String)> = {
            let mut stmt = conn.prepare("SELECT id, file_path FROM file_vectors")?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?
                .filter_map(Result::ok)
                .collect();
            rows
        };
        for (id, path) in rows {
            let Some(key) = key_of(&path, &root_text) else {
                continue;
            };
            // The id is the hash of the path and the chunk index
            // after it, so only the hash part is rebuilt.
            let hash = crate::util::sha256_hex(key.as_bytes());
            let new_id = match id.split_once('#') {
                Some((_, chunk)) => format!("{hash}#{chunk}"),
                None => hash,
            };
            if new_id == id && key == path {
                continue;
            }
            vector_total += conn.execute(
                "UPDATE file_vectors SET id = ?1, file_path = ?2 WHERE id = ?3",
                params![new_id, key, id],
            )?;
        }
        Ok(())
    })?;
    total.rows += vector_total;

    if total.rows > 0 {
        tracing::info!(
            "把 {} 条按主机绝对路径记下的记录改成了相对路径",
            total.rows
        );
    }
    Ok(total)
}

/// The key a stored path should be filed under, if it is one of ours.
fn key_of(path: &str, root_text: &str) -> Option<String> {
    // The root has to be followed by a separator, or the whole path:
    // "/data-other/a.md" is not under "/data", even though it starts
    // with the same letters.
    let rest = path.strip_prefix(root_text)?;
    if !rest.is_empty() && !rest.starts_with(['/', '\\']) {
        return None;
    }
    let key = rest.trim_start_matches(['/', '\\']);
    if key.is_empty() {
        return None;
    }
    Some(key.to_string())
}

/// Rewrite one column of one table.
fn rewrite_column(
    conn: &Connection,
    table: &str,
    column: &str,
    root_text: &str,
) -> rusqlite::Result<usize> {
    let rows: Vec<(i64, String)> = {
        let sql = format!("SELECT rowid, {column} FROM {table}");
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?
            .filter_map(Result::ok)
            .collect();
        rows
    };
    let mut changed = 0usize;
    for (rowid, path) in rows {
        let Some(key) = key_of(&path, root_text) else {
            continue;
        };
        if key == path {
            continue;
        }
        let sql = format!("UPDATE {table} SET {column} = ?1 WHERE rowid = ?2");
        changed += conn.execute(&sql, params![key, rowid])?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_under_the_root_becomes_a_key() {
        assert_eq!(
            key_of("/data/文档/a.md", "/data"),
            Some("文档/a.md".to_string())
        );
    }

    #[test]
    fn a_path_of_another_machine_is_left_alone() {
        // The row was written on a different machine, or the root moved
        // since. Either way, guessing would be worse than leaving it.
        assert_eq!(key_of("/elsewhere/a.md", "/data"), None);
        assert_eq!(key_of("/data-other/a.md", "/data"), None);
    }

    #[test]
    fn the_root_itself_is_not_a_key() {
        assert_eq!(key_of("/data", "/data"), None);
        assert_eq!(key_of("/data/", "/data"), None);
    }
}
