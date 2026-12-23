//! The data directory is moved to another place, and the service still
//! works there.
//!
//! This is the question "can I take this to another machine", and the
//! answer has to be more than "the files are still there": the shares
//! have to still resolve, the version history has to still be there,
//! and the index has to still point at the files.

use crate::config::Config;
use crate::state::AppState;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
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

fn temp_root(tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    std::env::temp_dir().join(format!("sfm-move-test-{tag}-{}-{n}", std::process::id()))
}

/// A share of a file, and the file it points at.
fn make_share(state: &AppState, file: &Path, key: &str) -> String {
    let share = crate::shares::create(
        state,
        key,
        false,
        5,
        "a.md",
        7,
        "",
        0,
    )
    .unwrap();
    let _ = file;
    share.id
}

#[test]
fn a_share_still_resolves_after_the_data_moves() {
    let first = temp_root("share");
    let second = temp_root("share2");

    // A file, and a share of it, on the first machine.
    std::fs::create_dir_all(first.join("docs")).unwrap();
    std::fs::write(first.join("docs/a.md"), b"hello").unwrap();
    let state = state_at(first.clone());
    let id = make_share(&state, &first.join("docs/a.md"), "docs/a.md");
    drop(state);

    // The whole data directory is copied to a new place.
    copy_tree(&first, &second).unwrap();

    // The service starts there.
    let state = state_at(second.clone());
    let share = crate::shares::get(&state, &id).unwrap().unwrap();
    // The share was filed under a key, so it names the same file on
    // the new machine as it did on the old one.
    assert_eq!(share.path, "docs/a.md");
    let target = crate::util::key_to_path(&state.cfg.storage_root, &share.path);
    assert!(target.exists(), "搬过去以后分享指向的文件应该还在");

    let _ = std::fs::remove_dir_all(&first);
    let _ = std::fs::remove_dir_all(&second);
}

#[test]
fn the_version_history_is_still_there_after_the_data_moves() {
    let first = temp_root("versions");
    let second = temp_root("versions2");

    std::fs::create_dir_all(first.join("docs")).unwrap();
    std::fs::write(first.join("docs/a.md"), b"hello").unwrap();
    let state = state_at(first.clone());
    let file = first.join("docs/a.md");
    let entry = crate::versions::snapshot(&state, &file, "第一版").unwrap().unwrap();
    drop(state);

    copy_tree(&first, &second).unwrap();

    let state = state_at(second.clone());
    let listed = crate::versions::list(&state, &second.join("docs/a.md")).unwrap();
    assert_eq!(listed.len(), 1, "版本记录应该还在");
    assert_eq!(listed[0].path, "/docs/a.md");
    assert_eq!(listed[0].id, entry["id"].as_i64().unwrap());

    let _ = std::fs::remove_dir_all(&first);
    let _ = std::fs::remove_dir_all(&second);
}

#[test]
fn the_keyword_index_still_points_at_the_files_after_the_data_moves() {
    let first = temp_root("index");
    let second = temp_root("index2");

    std::fs::create_dir_all(first.join("docs")).unwrap();
    std::fs::write(first.join("docs/a.md"), b"hello").unwrap();
    let state = state_at(first.clone());
    let file = first.join("docs/a.md");
    crate::search::index_file(&state, &file).await_blocking().unwrap();
    drop(state);

    copy_tree(&first, &second).unwrap();

    let state = state_at(second.clone());
    // The index is filed under a key, and the key still names a file
    // that exists on this machine.
    let rows: Vec<String> = state
        .search_db
        .call_sync(|conn| {
            let mut stmt = conn.prepare("SELECT path FROM fts_files")?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))?
                .filter_map(Result::ok)
                .collect();
            Ok(rows)
        })
        .unwrap();
    assert_eq!(rows, vec!["docs/a.md".to_string()]);
    for key in rows {
        let target = crate::util::key_to_path(&state.cfg.storage_root, &key);
        assert!(target.exists(), "索引指向的文件应该还在：{key}");
    }

    let _ = std::fs::remove_dir_all(&first);
    let _ = std::fs::remove_dir_all(&second);
}

/// The rows an older version wrote, rewritten into keys.
#[test]
fn rows_written_under_a_host_path_are_rewritten_once() {
    let root = temp_root("rewrite");
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::write(root.join("docs/a.md"), b"hello").unwrap();
    let state = state_at(root.clone());

    // A row as an older version wrote it: the absolute host path.
    let abs = root.join("docs/a.md").to_string_lossy().to_string();
    state
        .db
        .call_sync(move |conn| {
            conn.execute(
                "INSERT INTO shares (id, path, is_dir, size, name, created_at, expires_at,
                                     password_hash, max_downloads, downloads, last_access, revoked)
                 VALUES ('old1', ?1, 0, 5, 'a.md', 0, 0, NULL, 0, 0, 0, 0)",
                rusqlite::params![abs],
            )?;
            Ok(())
        })
        .unwrap();

    let rewritten = crate::migrate::rewrite_paths(&state).unwrap();
    assert_eq!(rewritten.rows, 1);

    let stored: String = state
        .db
        .call_sync(|conn| {
            conn.query_row("SELECT path FROM shares WHERE id = 'old1'", [], |row| {
                row.get::<_, String>(0)
            })
        })
        .unwrap();
    assert_eq!(stored, "docs/a.md");

    // Running it again changes nothing: the rewrite is not repeated.
    let again = crate::migrate::rewrite_paths(&state).unwrap();
    assert_eq!(again.rows, 0);

    let _ = std::fs::remove_dir_all(&root);
}

/// Copy a directory, the way a data directory is moved.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// A tiny helper so the test above can call an async function.
trait BlockOn {
    fn await_blocking(self) -> crate::error::AppResult<bool>;
}

impl<F: std::future::Future<Output = crate::error::AppResult<bool>>> BlockOn for F {
    fn await_blocking(self) -> crate::error::AppResult<bool> {
        // The indexer only touches the filesystem and the databases
        // here, so a runtime with one worker is enough.
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(self)
    }
}
