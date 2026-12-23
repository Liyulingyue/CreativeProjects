use crate::config::normalize_lexically;
use crate::error::{AppError, AppResult};
use chrono::{DateTime, Local};
use rand::RngCore;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

pub fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

pub fn hash_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn format_iso(time: SystemTime) -> String {
    let dt: DateTime<Local> = time.into();
    dt.format("%Y-%m-%dT%H:%M:%S").to_string()
}

pub fn format_human(time: SystemTime) -> String {
    let dt: DateTime<Local> = time.into();
    dt.format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn format_epoch_human(secs: i64) -> String {
    let dt = DateTime::from_timestamp(secs, 0)
        .map(|d| d.with_timezone(&Local))
        .unwrap_or_else(Local::now);
    dt.format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_ascii_lowercase()))
        .unwrap_or_default()
}

pub fn mime_type(path: &Path) -> String {
    let ext = extension(path);
    let known = match ext.as_str() {
        ".txt" | ".log" | ".md" | ".markdown" => "text/plain; charset=utf-8",
        ".json" => "application/json",
        ".xml" => "application/xml",
        ".html" | ".htm" => "text/html; charset=utf-8",
        ".css" => "text/css; charset=utf-8",
        ".js" | ".mjs" => "application/javascript; charset=utf-8",
        ".ts" | ".tsx" => "text/plain; charset=utf-8",
        ".csv" => "text/csv; charset=utf-8",
        ".pdf" => "application/pdf",
        ".doc" => "application/msword",
        ".docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ".xls" => "application/vnd.ms-excel",
        ".xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ".ppt" => "application/vnd.ms-powerpoint",
        ".pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        ".zip" => "application/zip",
        ".gz" => "application/gzip",
        ".tar" => "application/x-tar",
        ".7z" => "application/x-7z-compressed",
        ".rar" => "application/vnd.rar",
        ".mp4" => "video/mp4",
        ".webm" => "video/webm",
        ".mkv" => "video/x-matroska",
        ".mov" => "video/quicktime",
        ".avi" => "video/x-msvideo",
        ".mp3" => "audio/mpeg",
        ".flac" => "audio/flac",
        ".wav" => "audio/wav",
        ".m4a" => "audio/mp4",
        ".ogg" => "audio/ogg",
        ".jpg" | ".jpeg" => "image/jpeg",
        ".png" => "image/png",
        ".gif" => "image/gif",
        ".webp" => "image/webp",
        ".bmp" => "image/bmp",
        ".tif" | ".tiff" => "image/tiff",
        ".svg" => "image/svg+xml",
        ".heic" | ".heif" => "image/heic",
        ".avif" => "image/avif",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_string();
    }
    mime_guess::from_path(path)
        .first_or_octet_stream()
        .essence_str()
        .to_string()
}

pub fn is_text_extension(ext: &str) -> bool {
    matches!(
        ext,
        ".txt"
            | ".md"
            | ".markdown"
            | ".log"
            | ".json"
            | ".jsonl"
            | ".yaml"
            | ".yml"
            | ".toml"
            | ".ini"
            | ".cfg"
            | ".conf"
            | ".csv"
            | ".tsv"
            | ".xml"
            | ".html"
            | ".htm"
            | ".css"
            | ".scss"
            | ".less"
            | ".js"
            | ".mjs"
            | ".cjs"
            | ".ts"
            | ".tsx"
            | ".jsx"
            | ".vue"
            | ".svelte"
            | ".py"
            | ".rs"
            | ".go"
            | ".java"
            | ".kt"
            | ".c"
            | ".h"
            | ".cc"
            | ".cpp"
            | ".hpp"
            | ".cs"
            | ".rb"
            | ".php"
            | ".sh"
            | ".bash"
            | ".zsh"
            | ".fish"
            | ".ps1"
            | ".bat"
            | ".sql"
            | ".lua"
            | ".r"
            | ".swift"
            | ".dart"
            | ".scala"
            | ".clj"
            | ".ex"
            | ".exs"
            | ".erl"
            | ".hs"
            | ".ml"
            | ".nim"
            | ".zig"
    )
}

pub fn is_image_extension(ext: &str) -> bool {
    matches!(
        ext,
        ".jpg" | ".jpeg" | ".png" | ".gif" | ".webp" | ".bmp" | ".tif" | ".tiff"
    )
}

pub fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.starts_with('.'))
        .unwrap_or(false)
}

/// Canonicalise as much of the path as exists, then append the rest.
pub fn canonicalize_lenient(path: &Path) -> std::io::Result<PathBuf> {
    let mut existing = path.to_path_buf();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    while !existing.exists() {
        match existing.file_name() {
            Some(name) => {
                tail.push(name.to_os_string());
                existing.pop();
            }
            None => break,
        }
    }
    let mut base = existing.canonicalize()?;
    for part in tail.into_iter().rev() {
        base.push(part);
    }
    Ok(base)
}

#[cfg(windows)]
fn clean_windows_path(value: &str) -> String {
    let stripped = if let Some(rest) = value.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = value.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        value.to_string()
    };
    stripped.replace('/', "\\").to_ascii_lowercase()
}

#[cfg(windows)]
fn starts_with_path(path: &Path, base: &Path) -> bool {
    let p = clean_windows_path(&path.to_string_lossy());
    let b = clean_windows_path(&base.to_string_lossy());
    p == b || p.starts_with(&(b.trim_end_matches('\\').to_string() + "\\"))
}

#[cfg(not(windows))]
fn starts_with_path(path: &Path, base: &Path) -> bool {
    path == base || path.starts_with(base)
}

#[cfg(windows)]
fn simplify_path(path: PathBuf) -> PathBuf {
    let value = path.to_string_lossy().to_string();
    if let Some(rest) = value.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = value.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path
    }
}

#[cfg(not(windows))]
fn simplify_path(path: PathBuf) -> PathBuf {
    path
}

/// The service's own directories live inside the storage root: the
/// database and secrets, the trash, the version history and the upload
/// scratch space. They are part of the machine, not of the netdisk, and
/// must not be reachable through the netdisk interface -- not even for
/// the administrator, whose account is stored in one of them.
pub fn is_system_dir(path: &Path) -> bool {
    path.components().any(|c| {
        let part = c.as_os_str().to_string_lossy();
        matches!(
            part.as_ref(),
            ".simplefilemanager" | ".trash" | ".uploads" | ".versions"
        )
    })
}

/// Join a user-supplied path onto the storage root, or refuse it.
///
/// `/docs` is the netdisk's root-relative form. A real host absolute
/// path under the storage root is still accepted for old clients.
/// Either way the result has to stay inside the root and out of the
/// service's own directories.
fn join_under_root(root: &Path, input: &str) -> AppResult<PathBuf> {
    if input.contains('\0') {
        return Err(AppError::BadRequest("路径不合法".into()));
    }
    let raw = Path::new(input);
    let root_norm = normalize_lexically(root);
    let host_raw = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        root.join(raw)
    };
    let host_candidate = normalize_lexically(&host_raw);
    let joined = if raw.is_absolute() && starts_with_path(&host_candidate, &root_norm) {
        raw.to_path_buf()
    } else if input.starts_with('/') || input.starts_with('\\') {
        root.join(input.trim_start_matches(['/', '\\']))
    } else if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        root.join(raw)
    };
    let normalized = normalize_lexically(&joined);
    if !starts_with_path(&normalized, &root_norm) {
        return Err(AppError::Forbidden("路径在存储根目录之外".into()));
    }
    // The service's own directories are inside the storage root but
    // they are not part of the netdisk: downloading app.db through the
    // file API would hand out the password hashes and the signing
    // secret of the whole installation.
    if is_system_dir(&normalized) {
        return Err(AppError::Forbidden("这是系统目录，不能通过网盘访问".into()));
    }
    Ok(normalized)
}

/// Resolve a user-supplied path and refuse anything outside the storage root.
pub fn resolve_under_root(root: &Path, input: &str) -> AppResult<PathBuf> {
    let normalized = join_under_root(root, input)?;
    let resolved = canonicalize_lenient(&normalized)?;
    let root_canon = root.canonicalize().unwrap_or(normalize_lexically(root));
    if !starts_with_path(&resolved, &root_canon) {
        return Err(AppError::Forbidden("路径在存储根目录之外".into()));
    }
    Ok(simplify_path(resolved))
}

/// The key a file is filed under in the databases.
///
/// It is the path relative to the storage root: "文档/报告/a.md", with
/// "/" between the parts and no leading slash. A key means the same
/// file on every machine, so a data directory copied to another host
/// still knows where its files are. A host path does not: it names a
/// place, and the place changes when the data moves.
pub fn file_key(root: &Path, path: &Path) -> String {
    relative_to_root(root, path).unwrap_or_default()
}

/// The file a key refers to.
///
/// The key came out of the database, so it is not trusted: a key that
/// tries to climb out of the root is refused rather than obeyed.
pub fn key_to_path(root: &Path, key: &str) -> PathBuf {
    let joined = root.join(key.trim_start_matches(['/', '\\']));
    let normalized = normalize_lexically(&joined);
    if starts_with_path(&normalized, &normalize_lexically(root)) {
        normalized
    } else {
        root.to_path_buf()
    }
}

/// The path a netdisk user sees, built from a stored key.
pub fn virtual_from_key(key: &str) -> String {
    let trimmed = key.trim_start_matches(['/', '\\']);
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        format!("/{trimmed}")
    }
}

/// The path a netdisk user sees: `/` at the storage root, `/docs/a.pdf`
/// below it. Host paths never leave the server.
pub fn virtual_path(root: &Path, path: &Path) -> String {
    match relative_to_root(root, path) {
        Some(rel) if !rel.is_empty() => format!("/{rel}"),
        _ => "/".to_string(),
    }
}

pub fn relative_to_root(root: &Path, path: &Path) -> Option<String> {
    path.strip_prefix(root).ok().map(|p| {
        p.components()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join("/")
    })
}

pub fn dir_size(path: &Path) -> u64 {
    if path.is_file() {
        return path.metadata().map(|m| m.len()).unwrap_or(0);
    }
    let mut total = 0u64;
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            match entry.file_type() {
                Ok(t) if t.is_dir() => total = total.saturating_add(dir_size(&p)),
                Ok(t) if t.is_file() => {
                    total = total.saturating_add(entry.metadata().map(|m| m.len()).unwrap_or(0))
                }
                _ => {}
            }
        }
    }
    total
}

/// The size of everything under a directory, but giving up when the
/// walk is cancelled.
///
/// `None` means the walk did not finish, so the number would be a
/// lie.  The caller gets that instead of a half-counted total.
pub fn dir_size_cancelable(path: &Path, cancel: &AtomicBool) -> Option<u64> {
    if path.is_file() {
        return Some(path.metadata().map(|m| m.len()).unwrap_or(0));
    }
    let mut total = 0u64;
    // A stack, not recursion: a deep tree should not be able to run
    // the thread out of stack.
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            match entry.file_type() {
                Ok(t) if t.is_dir() => stack.push(p),
                Ok(t) if t.is_file() => {
                    total = total.saturating_add(entry.metadata().map(|m| m.len()).unwrap_or(0))
                }
                _ => {}
            }
        }
    }
    Some(total)
}

#[derive(Serialize, Clone, Debug)]
pub struct DiskInfo {
    pub ok: bool,
    pub total: u64,
    pub used: u64,
    pub free: u64,
    pub used_pct: f64,
    pub detail: String,
}

pub fn disk_info(path: &Path) -> DiskInfo {
    match (fs2::total_space(path), fs2::available_space(path)) {
        (Ok(total), Ok(free)) => {
            let used = total.saturating_sub(free);
            DiskInfo {
                ok: true,
                total,
                used,
                free,
                used_pct: if total > 0 {
                    (used as f64) * 100.0 / (total as f64)
                } else {
                    0.0
                },
                detail: String::new(),
            }
        }
        (Err(e), _) | (_, Err(e)) => DiskInfo {
            ok: false,
            total: 0,
            used: 0,
            free: 0,
            used_pct: 0.0,
            detail: e.to_string(),
        },
    }
}

pub fn free_name(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(name);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    for i in 1..10_000 {
        let candidate = if ext.is_empty() {
            dir.join(format!("{stem} ({i})"))
        } else {
            dir.join(format!("{stem} ({i}).{ext}"))
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{stem}-{}.{}", random_hex(4), ext))
}

pub fn temp_name_for(dest: &Path) -> PathBuf {
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    let name = dest.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    parent.join(format!(".{name}.{}.part", random_hex(6)))
}

pub fn move_into_place(tmp: &Path, dest: &Path, replace: bool) -> std::io::Result<()> {
    if replace {
        if dest.exists() {
            if dest.is_dir() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "目标是一个文件夹",
                ));
            }
            std::fs::remove_file(dest)?;
        }
        std::fs::rename(tmp, dest)
    } else {
        // Hard link fails if the destination exists, which is exactly the
        // atomic "do not take somebody else's name" behaviour we want.
        match std::fs::hard_link(tmp, dest) {
            Ok(()) => {
                let _ = std::fs::remove_file(tmp);
                Ok(())
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(e),
            Err(_) => std::fs::rename(tmp, dest),
        }
    }
}

pub fn safe_filename(name: &str) -> Option<String> {
    let replaced = name.replace('\\', "/");
    let base = replaced.rsplit('/').next().unwrap_or("").trim();
    if base.is_empty() || base == "." || base == ".." || base.contains('\0') {
        return None;
    }
    Some(base.to_string())
}

/// Reads one parameter out of a `Content-Disposition` header.
///
/// The bytes are read as bytes. A header may carry a name that is not
/// ASCII -- that is how a browser sends "报告.txt" -- and turning the
/// header into text first would lose it, or refuse the request outright.
///
/// The value comes back with the quoting removed but nothing decoded: what
/// the value means is up to the caller.
fn content_disposition_param(raw: &[u8], attr: &str) -> Option<Vec<u8>> {
    let needle = attr.as_bytes();
    let mut search = 0usize;

    while let Some(rel) = find_bytes(&raw[search..], needle) {
        let at = search + rel;
        search = at + needle.len();

        // The name has to start a parameter, not sit inside a longer one.
        let starts_parameter =
            at == 0 || matches!(raw.get(at - 1), Some(b' ' | b'\t' | b';'));
        if !starts_parameter {
            continue;
        }
        // And it has to be this parameter and not one that merely starts
        // the same way: searching for "filename" must not match "filename*".
        let after = at + needle.len();
        if raw.get(after) != Some(&b'=') {
            continue;
        }

        let mut i = after + 1;
        while i < raw.len() && raw[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= raw.len() {
            return None;
        }

        if raw[i] == b'"' {
            i += 1;
            let mut out = Vec::new();
            while i < raw.len() {
                let b = raw[i];
                if b == b'\\' && i + 1 < raw.len() {
                    let next = raw[i + 1];
                    if next == b'"' || next == b'\\' {
                        out.push(next);
                        i += 2;
                        continue;
                    }
                }
                if b == b'"' {
                    break;
                }
                out.push(b);
                i += 1;
            }
            return Some(out);
        }

        let start = i;
        while i < raw.len() && raw[i] != b';' {
            i += 1;
        }
        return Some(raw[start..i].iter().copied().collect());
    }
    None
}

/// Where a byte pattern appears in a byte string. The pattern is ASCII, so
/// a plain scan is enough.
fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle))
}

/// The filename a multipart field carries, read from its raw
/// `Content-Disposition` header.
///
/// `filename` is the plain form. `filename*` is the extended form from
/// RFC 5987, and some clients send only that for names that are not
/// ASCII. The multipart parser does not read the extended form -- it finds
/// the word "filename", runs into the `*`, and reports no filename at all,
/// so the file is dropped without a word while the reply says the upload
/// worked.
///
/// So the header is read here. The extended form wins over the plain one
/// when both are present, which is what RFC 6266 says.
pub fn multipart_filename(raw: &[u8]) -> Result<Option<String>, String> {
    if let Some(extended) = content_disposition_param(raw, "filename*") {
        return decode_extended_filename(&extended).map(Some);
    }
    if let Some(plain) = content_disposition_param(raw, "filename") {
        // The plain form is the bytes the client sent, which for a name
        // that is not ASCII is UTF-8 and nothing else.
        return String::from_utf8(plain)
            .map(Some)
            .map_err(|_| "文件名不是合法的 UTF-8".to_string());
    }
    Ok(None)
}

/// Decodes the value of an RFC 5987 `filename*`: charset'language'text.
fn decode_extended_filename(value: &[u8]) -> Result<String, String> {
    let mut parts = value.splitn(3, |b| *b == b'\'');
    let charset = parts.next().unwrap_or(b"");
    let charset = String::from_utf8_lossy(charset).trim().to_string();
    let _language = parts.next().ok_or("filename* 的格式不对")?;
    let encoded = parts.next().ok_or("filename* 的格式不对")?;
    let bytes = percent_encoding::percent_decode(encoded).collect::<Vec<u8>>();
    match charset.to_ascii_uppercase().as_str() {
        "UTF-8" | "UTF8" | "" => String::from_utf8(bytes)
            .map_err(|_| "filename* 里的文件名不是合法的 UTF-8".to_string()),
        "ISO-8859-1" | "LATIN1" => Ok(bytes.iter().map(|b| *b as char).collect()),
        other => Err(format!("不认识的字符集：{other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plain_filename_parameter_is_read() {
        assert_eq!(
            multipart_filename(br#"form-data; name="files"; filename="report.txt""#),
            Ok(Some("report.txt".to_string()))
        );
        // Unquoted is allowed too.
        assert_eq!(
            multipart_filename(b"form-data; name=files; filename=report.txt"),
            Ok(Some("report.txt".to_string()))
        );
        // A field with no filename at all is a form value, not a file.
        assert_eq!(
            multipart_filename(br#"form-data; name="note""#),
            Ok(None)
        );
    }

    #[test]
    fn a_name_that_is_not_ascii_survives() {
        // This is what a browser sends for a file called 报告.txt: the
        // name is put in the header as UTF-8 bytes, not as escapes.
        let header = "form-data; name=\"files\"; filename=\"报告.txt\"";
        assert_eq!(
            multipart_filename(header.as_bytes()),
            Ok(Some("报告.txt".to_string()))
        );
    }

    #[test]
    fn the_extended_filename_parameter_is_read() {
        // This is the form that used to be dropped on the floor: the
        // parser stops at the "*" and reports no filename, and the file
        // is never written.
        assert_eq!(
            multipart_filename(
                b"form-data; name=\"files\"; filename*=UTF-8''%E6%8A%A5%E5%91%8A.txt"
            ),
            Ok(Some("报告.txt".to_string()))
        );
        // With both forms present the extended one wins, as RFC 6266 says.
        assert_eq!(
            multipart_filename(
                br#"form-data; name="files"; filename="fallback.txt"; filename*=UTF-8''%E6%8A%A5%E5%91%8A.txt"#
            ),
            Ok(Some("报告.txt".to_string()))
        );
        // A space is allowed in the encoded value.
        assert_eq!(
            multipart_filename(b"form-data; name=files; filename*=UTF-8''my%20file.txt"),
            Ok(Some("my file.txt".to_string()))
        );
        // The language is optional but may be there.
        assert_eq!(
            multipart_filename(b"form-data; name=files; filename*=UTF-8'zh-CN'%E6%8A%A5%E5%91%8A.txt"),
            Ok(Some("报告.txt".to_string()))
        );
        // Latin-1 is the other charset anybody uses.
        assert_eq!(
            multipart_filename(b"form-data; name=files; filename*=ISO-8859-1''caf%E9.txt"),
            Ok(Some("café.txt".to_string()))
        );
    }

    #[test]
    fn a_broken_filename_is_reported_rather_than_ignored() {
        // A name that cannot be decoded is a mistake in the request. It
        // used to be dropped without a word, and the reply said the
        // upload had worked.
        // A sequence cut off in the middle is not a character.
        assert!(multipart_filename(b"form-data; name=files; filename*=UTF-8''%E6%8A").is_err());
        assert!(multipart_filename(b"form-data; name=files; filename*=UTF-8''%FF%FE").is_err());
        assert!(multipart_filename(b"form-data; name=files; filename*=UTF-8'broken").is_err());
        assert!(multipart_filename(b"form-data; name=files; filename*=NOSUCH''x.txt").is_err());
    }

    #[test]
    fn a_filename_parameter_that_is_not_one_is_not_mistaken_for_one() {
        // "myfilename" must not be read as "filename".
        assert_eq!(
            multipart_filename(br#"form-data; name="files"; myfilename="x.txt""#),
            Ok(None)
        );
    }

    #[test]
    fn relative_paths_stay_inside() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("docs")).unwrap();
        let got = resolve_under_root(root, "docs/readme.txt").unwrap();
        assert!(got.ends_with("docs/readme.txt"));
    }

    #[test]
    fn parent_traversal_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        assert!(resolve_under_root(&root, "../secret").is_err());
        assert!(resolve_under_root(&root, "docs/../../secret").is_err());
    }

    #[test]
    fn absolute_path_outside_never_escapes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        let outside = dir.path().join("outside.txt");
        std::fs::write(&outside, b"x").unwrap();
        // A leading slash is the netdisk's own root-relative form, so on
        // a unix host such a path lands inside the storage root instead
        // of being refused. What must never happen is a result pointing
        // outside it -- that is the escape this test guards.
        if let Ok(path) = resolve_under_root(&root, &outside.to_string_lossy()) {
            let root_canon = root.canonicalize().unwrap();
            let path_canon = path.canonicalize().unwrap_or(path.clone());
            assert!(
                path_canon.starts_with(&root_canon),
                "路径逃出了存储根目录：{}",
                path_canon.display()
            );
        }
    }

    #[test]
    fn absolute_path_inside_is_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        let inside = root.join("a.txt");
        std::fs::write(&inside, b"x").unwrap();
        assert!(resolve_under_root(&root, &inside.to_string_lossy()).is_ok());
    }

    #[test]
    fn a_key_is_the_path_relative_to_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("docs/readme.txt"), b"x").unwrap();
        // A key names the same file on every machine, so a data
        // directory copied elsewhere still knows where its files are.
        assert_eq!(file_key(&root, &root.join("docs").join("readme.txt")), "docs/readme.txt");
    }

    #[test]
    fn a_key_cannot_leave_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        let escaped = key_to_path(&root, "../secret");
        assert!(escaped.starts_with(&root), "键不能把路径带出存储根目录");
    }

    #[test]
    fn the_services_own_files_are_not_part_of_the_netdisk() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(root.join(".simplefilemanager")).unwrap();
        std::fs::write(root.join(".simplefilemanager/app.db"), b"users").unwrap();
        std::fs::create_dir_all(root.join(".trash/entry")).unwrap();
        std::fs::write(root.join(".trash/entry/meta.json"), b"{}").unwrap();
        std::fs::create_dir_all(root.join(".uploads")).unwrap();
        std::fs::write(root.join("docs.txt"), b"hello").unwrap();

        // app.db holds every password hash in the installation; letting
        // it through the file API hands them to whoever asks.
        assert!(resolve_under_root(&root, "/.simplefilemanager/app.db").is_err());
        assert!(resolve_under_root(&root, "/.trash/entry/meta.json").is_err());
        assert!(resolve_under_root(&root, "/.uploads/abc/part").is_err());
        assert!(resolve_under_root(&root, "/.versions/x").is_err());
        // Reached by the host path rather than the virtual one.
        let host = root.join(".simplefilemanager").join("app.db");
        assert!(resolve_under_root(&root, &host.to_string_lossy()).is_err());
        // A file with a similar name is still an ordinary file.
        assert!(resolve_under_root(&root, "/docs.txt").is_ok());
    }

    #[test]
    fn filenames_cannot_escape() {
        assert_eq!(safe_filename("a/b.txt").as_deref(), Some("b.txt"));
        assert_eq!(safe_filename(r"..\..\x").as_deref(), Some("x"));
        assert_eq!(safe_filename("   "), None);
    }

    #[test]
    fn virtual_root_is_a_slash() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(root.join("docs")).unwrap();
        assert_eq!(virtual_path(&root, &root), "/");
        assert_eq!(virtual_path(&root, &root.join("docs")), "/docs");
        assert_eq!(virtual_path(&root, &root.join("docs/a.txt")), "/docs/a.txt");
    }

    #[test]
    fn a_leading_slash_is_virtual() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(root.join("docs")).unwrap();
        let got = resolve_under_root(&root, "/docs").unwrap();
        assert_eq!(got.file_name().and_then(|n| n.to_str()), Some("docs"));
    }

    #[test]
    fn chunking_covers_the_text() {
        let text = "汉字".repeat(2000);
        let chunks = crate::search::chunk_text(&text);
        assert!(chunks.len() >= 2);
        assert!(chunks.iter().all(|c| !c.is_empty()));
        assert!(chunks[0].chars().count() <= 1200);
    }
}
