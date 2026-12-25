//! Changing what is in a text file.
//!
//! The service could read a text file for a long time and could only
//! change it by uploading a whole new copy of it.  That is enough to
//! put a file on the netdisk and not enough to keep one: every change
//! means moving the whole file, and two people changing the same file
//! at the same time means one of them loses their work without being
//! told.
//!
//! So there are three ways to change a file here, and all three are
//! the same thing underneath: **the new text is the old text with a
//! piece of it replaced**.  Writing the whole file replaces all of it.
//! Writing a range replaces so many characters from so far in.
//! Appending replaces the empty piece at the end.
//!
//! And every one of them can say "only if the file is still the one I
//! read", which is the whole of the lost-update problem: the caller
//! sends the hash it read, and if the file moved on the write is
//! refused instead of quietly overwriting somebody else's work.

use crate::error::{AppError, AppResult};
use crate::models::AuthUser;
use crate::permissions::{check_access, AccessMode};
use crate::state::AppState;
use crate::util::{move_into_place, resolve_under_root, sha256_hex, temp_name_for, virtual_path};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

/// The biggest file that can be changed a piece at a time.
///
/// The same limit as the one on reading: past it the file is
/// downloaded and opened, not read into memory.
const MAX_TEXT_BYTES: u64 = 32 * 1024 * 1024;

/// Read a file as text.
///
/// A file that is not text is refused rather than decoded with
/// replacement characters: the offsets a caller was given would not
/// match the bytes, and writing them back would quietly ruin the file.
pub fn read_text(path: &Path) -> AppResult<String> {
    let meta = path.metadata()?;
    if meta.len() > MAX_TEXT_BYTES {
        return Err(AppError::PayloadTooLarge(
            "文件太大，不能一段一段地改，请下载后打开".into(),
        ));
    }
    // A bounded read rather than trusting the size taken a moment ago,
    // in case the file grows in between.
    let raw = read_bounded(path, MAX_TEXT_BYTES as usize + 1)?;
    if raw.len() as u64 > MAX_TEXT_BYTES {
        return Err(AppError::PayloadTooLarge(
            "文件太大，不能一段一段地改，请下载后打开".into(),
        ));
    }
    String::from_utf8(raw).map_err(|_| {
        AppError::BadRequest(
            "这个文件不是文本（不是有效的 UTF-8），不能一段一段地改；可以整份上传替换".into(),
        )
    })
}

/// Read at most `max` bytes from the start of a file.
fn read_bounded(path: &Path, max: usize) -> AppResult<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    let mut buf = Vec::with_capacity(max.min(64 * 1024));
    file.take(max as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

/// A file that is ready to be changed.
pub struct Loaded {
    /// The text of the file, or nothing if there is no file.
    pub text: String,
    /// The hash of the file, or nothing if there is no file.
    pub hash: Option<String>,
}

/// Read the file, if it is there.
pub fn load(target: &Path) -> AppResult<Loaded> {
    if !target.exists() {
        return Ok(Loaded {
            text: String::new(),
            hash: None,
        });
    }
    let text = read_text(target)?;
    let hash = sha256_hex(text.as_bytes());
    Ok(Loaded {
        text,
        hash: Some(hash),
    })
}

/// Make sure the file is still the one the caller read.
///
/// A caller that read a file and then writes it back has to say which
/// version it read.  Without that, two people editing the same file
/// overwrite one another and neither of them is told.
pub fn check_condition(have: Option<&str>, if_match: Option<&str>) -> AppResult<()> {
    let Some(want) = if_match.map(str::trim).map(|s| s.trim_matches('"')) else {
        return Ok(());
    };
    if want.is_empty() || want == "*" {
        return Ok(());
    }
    match have {
        None => Err(AppError::Conflict(
            "这个文件已经不在了，没有东西可以照着改".into(),
        )),
        Some(have) if have != want => Err(AppError::Conflict(format!(
            "这个文件在你读之后被人改过了。你手上的是 {want}，现在是 {have}。重新读一次再写。"
        ))),
        Some(_) => Ok(()),
    }
}

/// What a write did.
pub struct Written {
    /// The hash of the file as it is now.
    pub hash: String,
    /// How many bytes it is.
    pub bytes: u64,
    /// How many characters it has.
    pub chars: usize,
}

/// Put the text in the file.
///
/// The old text is kept as a version, so that a change made by
/// mistake can be taken back, and the new text is written to a
/// temporary file that is moved into place, so that a reader never
/// sees half a file.
pub async fn save(
    state: &AppState,
    user: &AuthUser,
    target: &Path,
    text: &str,
    note: &str,
) -> AppResult<Written> {
    if target.exists() {
        crate::versions::snapshot(state, target, note)?;
    }
    let tmp = temp_name_for(target);
    let bytes = text.as_bytes();
    let written = async {
        let mut file = tokio::fs::File::create(&tmp).await?;
        file.write_all(bytes).await?;
        file.flush().await?;
        Ok::<(), std::io::Error>(())
    }
    .await;
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(AppError::internal(e));
    }
    if let Err(e) = move_into_place(&tmp, target, true) {
        let _ = std::fs::remove_file(&tmp);
        return Err(AppError::internal(e));
    }
    if let Some(parent) = target.parent() {
        state.invalidate_size(parent);
    }
    crate::audit::record(
        state,
        user,
        "file.content_write",
        &virtual_path(&state.cfg.storage_root, target),
        note,
    );
    Ok(Written {
        hash: sha256_hex(bytes),
        bytes: bytes.len() as u64,
        chars: text.chars().count(),
    })
}

/// The file a write is aimed at, and whether the caller may write it.
pub fn target_for_write(
    state: &AppState,
    user: &AuthUser,
    requested: &str,
) -> AppResult<PathBuf> {
    let target = resolve_under_root(&state.cfg.storage_root, requested)?;
    check_access(state, user, &target, AccessMode::Write)?;
    if target.is_dir() {
        return Err(AppError::BadRequest(
            "这是一个文件夹，不能用一段文字替换".into(),
        ));
    }
    if let Some(parent) = target.parent() {
        if !parent.is_dir() {
            return Err(AppError::NotFound("这个文件夹不在了".into()));
        }
    }
    Ok(target)
}

/// The answer to a write.
pub fn reply(state: &AppState, target: &Path, written: &Written, extra: Value) -> Value {
    let mut out = json!({
        "path": virtual_path(&state.cfg.storage_root, target),
        "hash": written.hash,
        "bytes": written.bytes,
        "chars": written.chars,
    });
    if let (Some(map), Some(extra)) = (out.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            map.insert(key.clone(), value.clone());
        }
    }
    out
}

/// Replace the whole file.
pub async fn write_whole(
    state: &AppState,
    user: &AuthUser,
    requested: &str,
    new_text: String,
    if_match: Option<&str>,
) -> AppResult<Value> {
    let target = target_for_write(state, user, requested)?;
    let loaded = load(&target)?;
    check_condition(loaded.hash.as_deref(), if_match)?;
    // Writing to a path that has nothing at it yet is how a new text
    // file is made, and the version history / audit log should say so
    // rather than call it a rewrite of something.
    let note = if loaded.hash.is_none() {
        "被接口新建"
    } else {
        "被接口整份改写"
    };
    let written = save(state, user, &target, &new_text, note).await?;
    Ok(reply(state, &target, &written, json!({})))
}

/// Replace a range of characters.
///
/// The range is counted in characters, the same way the reading
/// interface counts them.  Without a length the range runs to the end
/// of the file.
pub async fn replace_range(
    state: &AppState,
    user: &AuthUser,
    requested: &str,
    offset: usize,
    length: Option<usize>,
    new_text: String,
    if_match: Option<&str>,
) -> AppResult<Value> {
    let target = target_for_write(state, user, requested)?;
    let loaded = load(&target)?;
    check_condition(loaded.hash.as_deref(), if_match)?;
    let total = loaded.text.chars().count();
    if offset > total {
        return Err(AppError::BadRequest(format!(
            "这个文件只有 {total} 个字，你要改的第 {offset} 个字不在文件里"
        )));
    }
    let end = match length {
        Some(len) => {
            let end = offset.checked_add(len).ok_or_else(|| {
                AppError::BadRequest("这一段太大了，数字加不下".into())
            })?;
            if end > total {
                return Err(AppError::BadRequest(format!(
                    "这个文件只有 {total} 个字，你要改的第 {offset} 到第 {end} 个字超出了文件"
                )));
            }
            end
        }
        None => total,
    };
    let mut whole = String::with_capacity(loaded.text.len() + new_text.len());
    whole.push_str(&loaded.text.chars().take(offset).collect::<String>());
    whole.push_str(&new_text);
    whole.push_str(&loaded.text.chars().skip(end).collect::<String>());
    let written = save(state, user, &target, &whole, "被接口改了一段").await?;
    Ok(reply(
        state,
        &target,
        &written,
        json!({"offset": offset, "length": end - offset}),
    ))
}

/// Put text at the end of the file.
///
/// The text goes on a line of its own, unless the file already ends
/// with a line break or the text starts with one.
pub async fn append(
    state: &AppState,
    user: &AuthUser,
    requested: &str,
    text: String,
    if_match: Option<&str>,
) -> AppResult<Value> {
    let target = target_for_write(state, user, requested)?;
    let loaded = load(&target)?;
    check_condition(loaded.hash.as_deref(), if_match)?;
    let mut whole = loaded.text.clone();
    if !whole.is_empty() && !whole.ends_with('\n') && !text.starts_with('\n') {
        whole.push('\n');
    }
    let appended = text.chars().count();
    whole.push_str(&text);
    let written = save(state, user, &target, &whole, "被接口在末尾追加了一段").await?;
    Ok(reply(state, &target, &written, json!({"appended": appended})))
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

    #[tokio::test]
    async fn a_range_can_be_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.txt"), "hello world").unwrap();
        let state = state_at(root.clone());

        replace_range(
            &state,
            &admin(),
            "/a.txt",
            6,
            Some(5),
            "there".to_string(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("a.txt")).unwrap(),
            "hello there"
        );
    }

    #[tokio::test]
    async fn a_range_that_is_out_of_the_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.txt"), "hello world").unwrap();
        let state = state_at(root.clone());

        let err = replace_range(
            &state,
            &admin(),
            "/a.txt",
            0,
            Some(100),
            "nope".to_string(),
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, AppError::BadRequest(_)), "got {err:?}");
        // Nothing was written.
        assert_eq!(
            std::fs::read_to_string(root.join("a.txt")).unwrap(),
            "hello world"
        );
    }

    #[tokio::test]
    async fn a_write_against_an_old_version_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.txt"), "hello world").unwrap();
        let state = state_at(root.clone());

        let old = sha256_hex(b"hello world");
        // Somebody else changes the file in between.
        std::fs::write(root.join("a.txt"), "hello there").unwrap();

        let err = replace_range(
            &state,
            &admin(),
            "/a.txt",
            0,
            Some(5),
            "HELLO".to_string(),
            Some(&old),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, AppError::Conflict(_)), "got {err:?}");
        // The other person's text is still there.
        assert_eq!(
            std::fs::read_to_string(root.join("a.txt")).unwrap(),
            "hello there"
        );
    }

    #[tokio::test]
    async fn a_write_against_the_current_version_goes_through() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.txt"), "hello world").unwrap();
        let state = state_at(root.clone());

        let current = sha256_hex(b"hello world");
        replace_range(
            &state,
            &admin(),
            "/a.txt",
            0,
            Some(5),
            "HELLO".to_string(),
            Some(&current),
        )
        .await
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("a.txt")).unwrap(),
            "HELLO world"
        );
    }

    #[tokio::test]
    async fn the_text_before_the_write_is_kept_as_a_version() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.txt"), "hello world").unwrap();
        let state = state_at(root.clone());

        replace_range(
            &state,
            &admin(),
            "/a.txt",
            0,
            Some(5),
            "HELLO".to_string(),
            None,
        )
        .await
        .unwrap();

        let versions = crate::versions::list(&state, &root.join("a.txt")).unwrap();
        assert_eq!(versions.len(), 1, "the old text should be kept");
    }

    #[tokio::test]
    async fn text_can_be_added_to_the_end_of_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.txt"), "hello").unwrap();
        let state = state_at(root.clone());

        append(&state, &admin(), "/a.txt", " world".to_string(), None)
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("a.txt")).unwrap(),
            "hello\n world"
        );
    }

    #[tokio::test]
    async fn a_file_that_is_not_text_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        // Not valid UTF-8: a lone continuation byte.
        std::fs::write(root.join("a.bin"), [0xff, 0xfe, 0x00]).unwrap();
        let state = state_at(root.clone());

        let err = replace_range(
            &state,
            &admin(),
            "/a.bin",
            0,
            Some(1),
            "x".to_string(),
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, AppError::BadRequest(_)), "got {err:?}");
    }
}
