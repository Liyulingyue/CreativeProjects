//! Comparing two directory snapshots, and saying what could be done
//! with the difference.
//!
//! The page this serves is the one that turns "there are 400 files in
//! one folder" into "here is a plan, approve it and it happens". The
//! comparison is the easy half; the suggestions are what make it worth
//! opening.

use crate::error::AppResult;
use crate::state::AppState;
use serde::Serialize;
use std::collections::HashMap;

/// One file that appeared or disappeared between two snapshots.
#[derive(Debug, Clone, Serialize)]
pub struct FileChange {
    /// The netdisk path: `/docs/a.pdf`, the same shape the rest of the
    /// API speaks. The snapshot table stores it root-relative, but a
    /// path the reader can paste into the file API is worth more than
    /// one that only the server understands.
    pub path: String,
    pub name: String,
    /// "added" or "deleted".
    pub change_type: String,
    pub size: i64,
    pub modified: String,
}

/// Something worth doing about a change.
///
/// `kind` is called that rather than "type" because "type" is a
/// keyword, and it is spelled out in the JSON as "type" because that is
/// what the page reads.
#[derive(Debug, Clone, Serialize)]
pub struct Suggestion {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub priority: String,
    pub message: String,
    pub source_path: Option<String>,
    pub target_path: Option<String>,
    pub reason: String,
}

/// The difference between two snapshots.
#[derive(Debug, Clone, Serialize)]
pub struct CompareResult {
    pub date_from: String,
    pub date_to: String,
    pub added_files: Vec<FileChange>,
    pub added_dirs: Vec<FileChange>,
    pub deleted_files: Vec<FileChange>,
    pub deleted_dirs: Vec<FileChange>,
    pub suggestions: Vec<Suggestion>,
}

/// What a file of this type is usually filed under.
///
/// The list is deliberately short. A rule that covers "most files" is
/// useful; a rule that covers every extension is a taxonomy nobody
/// agreed on, and a plan that moves a spreadsheet into /documents and a
/// contract into /documents too teaches the user nothing.
fn folder_for(extension: &str) -> Option<(&'static str, &'static str)> {
    match extension {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "svg" | "bmp" | "heic" => {
            Some(("/photos", "图片文件"))
        }
        "mp4" | "avi" | "mkv" | "mov" | "wmv" | "flv" | "webm" => Some(("/videos", "视频文件")),
        "pdf" | "doc" | "docx" | "txt" | "md" | "rtf" | "odt" | "epub" => {
            Some(("/documents", "文档文件"))
        }
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" => Some(("/music", "音频文件")),
        _ => None,
    }
}

/// An archive is worth mentioning but has no obvious home: it might be
/// a backup, a package, or a folder that was zipped up.
fn is_archive(extension: &str) -> bool {
    matches!(extension, "zip" | "tar" | "gz" | "rar" | "7z" | "bz2" | "xz")
}

/// The name of a file, without its directories.
fn file_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

/// The netdisk form of a root-relative path.
fn netdisk_path(relative: &str) -> String {
    let trimmed = relative.trim_start_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        format!("/{trimmed}")
    }
}

/// The extension of a file, lowercased and without the dot.
fn extension(path: &str) -> String {
    let name = file_name(path);
    match name.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() => ext.to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// What could be done with what appeared between two snapshots.
///
/// A suggestion carries the *full* path it would move a file to, not
/// just the folder. The folder alone would be ambiguous: "move it to
/// /photos" does not say whether the file keeps its name, and a plan
/// that renames every photo to "photos" is worse than no plan at all.
pub fn suggestions_for(added_files: &[FileChange], added_dirs: &[FileChange]) -> Vec<Suggestion> {
    let mut out = Vec::new();

    // A new folder needs a decision, not an action. Turning it into a
    // plan would create the directory when the plan is approved, which
    // is not what "please look at this new folder" means.
    for dir in added_dirs {
        out.push(Suggestion {
            id: crate::util::random_hex(8),
            kind: "review".into(),
            priority: "medium".into(),
            message: format!("新增目录 {}/ 待确认", dir.path),
            source_path: Some(dir.path.clone()),
            target_path: None,
            reason: "新增目录需要确认用途是否合适".into(),
        });
    }

    for file in added_files {
        let ext = extension(&file.path);
        if is_archive(&ext) {
            out.push(Suggestion {
                id: crate::util::random_hex(8),
                kind: "archive".into(),
                priority: "medium".into(),
                message: "压缩文件可能需要归档".into(),
                source_path: Some(file.path.clone()),
                target_path: None,
                reason: "压缩包建议统一归档管理".into(),
            });
            continue;
        }
        let Some((folder, label)) = folder_for(&ext) else {
            continue;
        };
        let name = file_name(&file.path);
        // The file is already where it would be moved to.
        if file.path.starts_with(&format!("{folder}/")) {
            continue;
        }
        out.push(Suggestion {
            id: crate::util::random_hex(8),
            kind: "move".into(),
            priority: "low".into(),
            message: format!("{label}建议移到 {folder} 目录"),
            source_path: Some(file.path.clone()),
            target_path: Some(format!("{folder}/{name}")),
            reason: format!("根据文件类型 ({ext}) 判断"),
        });
    }

    out
}

/// Compare two snapshots.
///
/// The dates are the keys the snapshots were stored under, so they come
/// straight from the list of snapshots. A snapshot that is not there is
/// an error rather than an empty comparison: an empty comparison reads
/// as "nothing changed", which is the one answer that is always wrong.
pub fn compare(
    state: &AppState,
    date_from: &str,
    date_to: &str,
) -> AppResult<CompareResult> {
    let known: Vec<String> = state.db.call_sync(|conn| {
        let mut stmt = conn.prepare("SELECT date FROM snapshots")?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;
    for date in [date_from, date_to] {
        if !known.iter().any(|d| d == date) {
            return Err(crate::error::AppError::NotFound(format!(
                "找不到 {date} 这份快照"
            )));
        }
    }

    let rows: Vec<(String, String, bool, i64, f64)> = state.db.call_sync(move |conn| {
        let mut stmt = conn.prepare(
            "SELECT path, date, is_dir, size, modified FROM snapshot_files WHERE date IN (?1, ?2)",
        )?;
        let rows = stmt
            .query_map(rusqlite::params![date_from, date_to], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)? != 0,
                    row.get::<_, i64>(3)?,
                    row.get::<_, f64>(4)?,
                ))
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;

    let mut from: HashMap<String, (bool, i64, f64)> = HashMap::new();
    let mut to: HashMap<String, (bool, i64, f64)> = HashMap::new();
    for (path, date, is_dir, size, modified) in rows {
        if date == date_from {
            from.insert(path, (is_dir, size, modified));
        } else {
            to.insert(path, (is_dir, size, modified));
        }
    }

    let mut added_files = Vec::new();
    let mut added_dirs = Vec::new();
    let mut deleted_files = Vec::new();
    let mut deleted_dirs = Vec::new();

    for (path, (is_dir, size, modified)) in &to {
        if from.contains_key(path) {
            continue;
        }
        let change = FileChange {
            path: netdisk_path(path),
            name: file_name(path),
            change_type: "added".into(),
            size: *size,
            modified: format_modified(*modified),
        };
        if *is_dir {
            added_dirs.push(change);
        } else {
            added_files.push(change);
        }
    }
    for (path, (is_dir, size, modified)) in &from {
        if to.contains_key(path) {
            continue;
        }
        let change = FileChange {
            path: netdisk_path(path),
            name: file_name(path),
            change_type: "deleted".into(),
            size: *size,
            modified: format_modified(*modified),
        };
        if *is_dir {
            deleted_dirs.push(change);
        } else {
            deleted_files.push(change);
        }
    }

    added_files.sort_by(|a, b| a.path.cmp(&b.path));
    added_dirs.sort_by(|a, b| a.path.cmp(&b.path));
    deleted_files.sort_by(|a, b| a.path.cmp(&b.path));
    deleted_dirs.sort_by(|a, b| a.path.cmp(&b.path));

    let suggestions = suggestions_for(&added_files, &added_dirs);

    Ok(CompareResult {
        date_from: date_from.to_string(),
        date_to: date_to.to_string(),
        added_files,
        added_dirs,
        deleted_files,
        deleted_dirs,
        suggestions,
    })
}

/// A timestamp the way a person would read it.
fn format_modified(seconds: f64) -> String {
    if seconds <= 0.0 {
        return String::new();
    }
    chrono::DateTime::from_timestamp(seconds as i64, 0)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}

/// How many files and directories a snapshot holds.
#[derive(Debug, Clone, Copy, Default)]
pub struct SnapshotCounts {
    pub files: i64,
    pub dirs: i64,
}

impl SnapshotCounts {
    pub fn total(&self) -> i64 {
        self.files + self.dirs
    }
}

/// The counts of every snapshot, keyed by date.
pub fn counts_by_date(state: &AppState) -> AppResult<HashMap<String, SnapshotCounts>> {
    state.db.call_sync(|conn| {
        let mut stmt = conn.prepare(
            "SELECT date,
                    SUM(CASE WHEN is_dir = 0 THEN 1 ELSE 0 END),
                    SUM(CASE WHEN is_dir = 1 THEN 1 ELSE 0 END)
             FROM snapshot_files GROUP BY date",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    SnapshotCounts {
                        files: row.get::<_, i64>(1)?,
                        dirs: row.get::<_, i64>(2)?,
                    },
                ))
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// A state of its own in a fresh directory, so a test never touches
    /// a real data directory or another test's rows.
    fn fresh_state() -> std::sync::Arc<crate::state::AppState> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "sfm-organizer-test-{}-{n}",
            std::process::id()
        ));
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
        crate::state::AppState::new(cfg).unwrap()
    }

    fn snapshot(state: &crate::state::AppState, date: &str, files: &[&str]) {
        let date = date.to_string();
        let rows: Vec<(String, String, i64, i64, f64)> = files
            .iter()
            .map(|p| (p.to_string(), date.clone(), 0, 0, 0.0))
            .collect();
        state.db.call_sync(move |conn| {
            conn.execute(
                "INSERT INTO snapshots (date, root_path, created_at, truncated) VALUES (?1, '', 0, 0)",
                [&date],
            )?;
            for (path, date, is_dir, size, modified) in &rows {
                conn.execute(
                    "INSERT INTO snapshot_files (date, path, is_dir, size, modified)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    rusqlite::params![date, path, is_dir, size, modified],
                )?;
            }
            Ok(())
        })
        .unwrap();
    }

    /// The direction of the comparison is the whole point of it: a file
    /// that appeared between the two snapshots is an addition, and one
    /// that went away is a deletion. Reading them the other way round
    /// turned every deleted file into a suggestion to move it.
    #[test]
    fn a_file_that_appeared_is_an_addition_and_one_that_vanished_is_a_deletion() {
        let state = fresh_state();
        snapshot(&state, "2026-01-01 10:00:00", &["kept.txt", "gone.txt"]);
        snapshot(&state, "2026-01-01 11:00:00", &["kept.txt", "new.txt"]);

        let result = compare(&state, "2026-01-01 10:00:00", "2026-01-01 11:00:00").unwrap();
        let added: Vec<&str> = result.added_files.iter().map(|f| f.path.as_str()).collect();
        let deleted: Vec<&str> = result.deleted_files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(added, vec!["/new.txt"]);
        assert_eq!(deleted, vec!["/gone.txt"]);

        // And the suggestion is about the file that is really there.
        let kinds: Vec<&str> = result.suggestions.iter().map(|s| s.kind.as_str()).collect();
        assert!(kinds.contains(&"move"));
        assert!(
            result
                .suggestions
                .iter()
                .all(|s| s.source_path.as_deref() != Some("/gone.txt")),
            "建议里出现了一个已经被删掉的文件"
        );
    }

    fn change(path: &str) -> FileChange {
        FileChange {
            path: path.to_string(),
            name: file_name(path),
            change_type: "added".into(),
            size: 0,
            modified: String::new(),
        }
    }

    #[test]
    fn a_photo_is_offered_a_folder_to_move_into() {
        let suggestions = suggestions_for(&[change("/杂项/IMG_1.jpg")], &[]);
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].kind, "move");
        // The full path, so the plan knows where the file goes.
        assert_eq!(
            suggestions[0].target_path.as_deref(),
            Some("/photos/IMG_1.jpg")
        );
        assert_eq!(suggestions[0].source_path.as_deref(), Some("/杂项/IMG_1.jpg"));
    }

    #[test]
    fn a_file_already_in_the_folder_is_not_offered_a_move() {
        let suggestions = suggestions_for(&[change("/photos/IMG_1.jpg")], &[]);
        assert!(suggestions.is_empty());
    }

    #[test]
    fn a_new_folder_is_looked_at_but_not_moved() {
        let suggestions = suggestions_for(&[], &[change("/新文件夹")]);
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].kind, "review");
        assert!(suggestions[0].target_path.is_none());
    }

    #[test]
    fn an_archive_is_mentioned_without_a_destination() {
        let suggestions = suggestions_for(&[change("/backup.tar.gz")], &[]);
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].kind, "archive");
        assert!(suggestions[0].target_path.is_none());
    }

    #[test]
    fn a_file_of_an_unlisted_type_is_left_alone() {
        assert!(suggestions_for(&[change("/data.bin")], &[]).is_empty());
    }
}
