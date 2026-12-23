use std::env;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Config {
    pub storage_root: PathBuf,
    pub data_dir: PathBuf,
    /// Where the cold backup may be written.
    ///
    /// The page picks the directory, but only inside this one: the
    /// deployment says what the service may write to, and the page
    /// cannot widen that.  `None` means the deployment does not allow
    /// a cold backup at all.
    pub backup_root: Option<PathBuf>,
    pub bind: String,
    pub init_password: String,
    pub allow_insecure_no_auth: bool,

    pub llm_base_url: String,
    pub llm_model: String,
    pub llm_api_key: String,

    pub embedding_base_url: String,
    pub embedding_model: String,
    pub embedding_api_key: String,

    pub ocr_base_url: String,
    pub ocr_api_key: String,
    pub image_embedding_base_url: String,

    pub max_chunk_bytes: usize,
}

fn env_or(key: &str, default: &str) -> String {
    env::var(key).unwrap_or_else(|_| default.to_string())
}

fn env_bool(key: &str, default: bool) -> bool {
    match env::var(key) {
        Ok(v) => matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Err(_) => default,
    }
}

fn env_u64(key: &str, default: u64) -> u64 {
    env::var(key)
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(default)
}

fn env_usize(key: &str, default: usize) -> usize {
    env::var(key)
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(default)
}

/// A path from the environment, resolved against the working directory
/// when it is relative.
fn resolve_path(raw: &str, cwd: &Path) -> PathBuf {
    let path = Path::new(raw.trim());
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    normalize_lexically(&joined)
}

/// Read a `KEY=VALUE` file, the way systemd reads an EnvironmentFile.
///
/// The migration runs from a shell, and the shell does not have the
/// service's environment: the paths the service actually uses live in
/// that file.  Lines starting with `#` are comments, blank lines are
/// ignored, and everything else is a pair.
pub fn read_env_file(path: &Path) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    let Ok(text) = std::fs::read_to_string(path) else {
        return out;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .unwrap_or(value);
        out.insert(key.trim().to_string(), value.to_string());
    }
    out
}

impl Config {
    pub fn load() -> anyhow::Result<Self> {
        // .env in the working directory, then one level up for `cargo run`
        // from inside a subdirectory.
        let _ = dotenvy::dotenv();
        if env::var("SFM_ENV").is_err() {
            let _ = dotenvy::from_filename("../.env");
        }

        let cwd = std::env::current_dir()?;
        let storage_root = resolve_path(&env_or("STORAGE_PATH", "./data"), &cwd);
        // The manager directory is the service's own bookkeeping: the
        // databases, the settings, the thumbnails.  It used to sit
        // inside the storage root and moved with it.  The two are
        // separate things, and keeping them apart is what lets the
        // files live on a big slow disk while the databases stay on a
        // fast local one -- and it is what makes a migration possible
        // without carrying the databases along.
        let data_dir = match env::var("SFM_DATA_DIR") {
            Ok(v) if !v.trim().is_empty() => resolve_path(v.trim(), &cwd),
            _ => storage_root.join(".simplefilemanager"),
        };

        // The storage root may be on a disk that is not plugged in, and
        // then the path cannot even be made.  That is not a reason to
        // refuse to start: somebody has to be able to log in and read
        // what is wrong.  The service says so on the page, and the
        // indexer waits for the disk.
        let _ = std::fs::create_dir_all(&storage_root);
        std::fs::create_dir_all(&data_dir)?;

        // The cold backup goes to another disk, and the deployment
        // says where the service may write outside the netdisk.  It
        // is the same kind of decision as the storage root itself:
        // the path belongs to the machine, not to the page.
        let backup_root = match env::var("SFM_BACKUP_ROOT") {
            Ok(v) if !v.trim().is_empty() => Some(resolve_path(v.trim(), &cwd)),
            _ => None,
        };
        if let Some(root) = &backup_root {
            // The directory is not made here: it is a mount point of
            // another disk, and making the path while that disk is
            // unplugged would put it on the system disk, where the
            // backup would silently go.
            tracing::info!("冷备目录只能在 {} 下面", root.display());
        }


        let bind = env_or(
            "SFM_BIND",
            &format!("0.0.0.0:{}", env_u64("BACKEND_PORT", 8080)),
        );

        Ok(Self {
            storage_root,
            data_dir,
            backup_root,
            bind,
            init_password: env_or("INIT_PASSWORD", "").trim().to_string(),
            allow_insecure_no_auth: env_bool("ALLOW_INSECURE_NO_AUTH", false),

            llm_base_url: env_or("LLM_BASE_URL", ""),
            llm_model: env_or("LLM_MODEL", ""),
            llm_api_key: env_or("LLM_API_KEY", ""),

            embedding_base_url: env_or("EMBEDDING_BASE_URL", ""),
            embedding_model: env_or("EMBEDDING_MODEL", ""),
            embedding_api_key: env_or("EMBEDDING_API_KEY", ""),

            ocr_base_url: env_or("OCR_BASE_URL", ""),
            ocr_api_key: env_or("OCR_API_KEY", ""),
            image_embedding_base_url: env_or("IMAGE_EMBEDDING_BASE_URL", ""),

            max_chunk_bytes: env_usize("MAX_CHUNK_BYTES", 16 * 1024 * 1024),
        })
    }

    pub fn app_db(&self) -> PathBuf {
        self.data_dir.join("app.db")
    }

    pub fn search_db(&self) -> PathBuf {
        self.data_dir.join("search.db")
    }

    pub fn index_db(&self) -> PathBuf {
        self.data_dir.join("file_index.db")
    }

    pub fn settings_file(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    pub fn thumbnails_dir(&self) -> PathBuf {
        self.data_dir.join("thumbnails")
    }

    pub fn uploads_dir(&self) -> PathBuf {
        self.storage_root.join(".uploads")
    }
}

/// Resolve `.` and `..` without touching the filesystem.
pub fn normalize_lexically(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        use std::path::Component;
        match component {
            Component::Prefix(_) | Component::RootDir => out.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            Component::Normal(part) => out.push(part),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_absolute_path_is_taken_as_it_is() {
        let cwd = Path::new("/work");
        assert_eq!(
            resolve_path("/data/files", cwd),
            PathBuf::from("/data/files")
        );
    }

    #[test]
    fn a_relative_path_is_resolved_against_the_working_directory() {
        let cwd = Path::new("/work");
        assert_eq!(resolve_path("data", cwd), PathBuf::from("/work/data"));
        assert_eq!(resolve_path("./data", cwd), PathBuf::from("/work/data"));
    }

    #[test]
    fn a_path_with_a_dot_dot_in_it_is_taken_apart() {
        let cwd = Path::new("/work");
        assert_eq!(
            resolve_path("/work/data/../other", cwd),
            PathBuf::from("/work/other")
        );
    }

    #[test]
    fn an_environment_file_is_read_the_way_systemd_reads_it() {
        let dir = std::env::temp_dir().join(format!("sfm-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sfm-rs.env");
        std::fs::write(
            &file,
            "# comment\n\nSTORAGE_PATH=/data\nSFM_DATA_DIR=/var/lib/sfm\nRUST_LOG=info\n",
        )
        .unwrap();

        let map = read_env_file(&file);
        assert_eq!(map.get("STORAGE_PATH").map(String::as_str), Some("/data"));
        assert_eq!(map.get("SFM_DATA_DIR").map(String::as_str), Some("/var/lib/sfm"));
        assert_eq!(map.get("RUST_LOG").map(String::as_str), Some("info"));
        assert!(!map.contains_key("# comment"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
