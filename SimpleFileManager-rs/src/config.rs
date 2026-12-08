use std::env;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Config {
    pub storage_root: PathBuf,
    pub data_dir: PathBuf,
    pub bind: String,
    pub init_password: String,
    pub allow_insecure_no_auth: bool,

    pub llm_base_url: String,
    pub llm_model: String,
    pub llm_api_key: String,

    pub embedding_base_url: String,
    pub embedding_model: String,
    pub embedding_api_key: String,
    pub embedding_dim: Option<usize>,

    pub ocr_base_url: String,
    pub ocr_api_key: String,
    pub image_embedding_base_url: String,

    pub index_interval_secs: u64,
    pub auto_index_enabled: bool,
    pub index_debounce_secs: u64,
    pub max_chunk_bytes: usize,
    pub max_agent_steps: usize,
    pub max_context_tokens: usize,
    pub trash_retention_days: i64,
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

fn env_i64(key: &str, default: i64) -> i64 {
    env::var(key)
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(default)
}

impl Config {
    pub fn load() -> anyhow::Result<Self> {
        // .env in the working directory, then one level up for `cargo run`
        // from inside a subdirectory.
        let _ = dotenvy::dotenv();
        if env::var("SFM_ENV").is_err() {
            let _ = dotenvy::from_filename("../.env");
        }

        let raw_storage = env_or("STORAGE_PATH", "./data");
        let cwd = env::current_dir()?;
        let storage_root = if Path::new(&raw_storage).is_absolute() {
            PathBuf::from(&raw_storage)
        } else {
            cwd.join(&raw_storage)
        };
        let storage_root = normalize_lexically(&storage_root);
        let data_dir = storage_root.join(".simplefilemanager");

        std::fs::create_dir_all(&storage_root)?;
        std::fs::create_dir_all(&data_dir)?;

        let bind = env_or(
            "SFM_BIND",
            &format!("0.0.0.0:{}", env_u64("BACKEND_PORT", 8080)),
        );

        Ok(Self {
            storage_root,
            data_dir,
            bind,
            init_password: env_or("INIT_PASSWORD", "").trim().to_string(),
            allow_insecure_no_auth: env_bool("ALLOW_INSECURE_NO_AUTH", false),

            llm_base_url: env_or("LLM_BASE_URL", ""),
            llm_model: env_or("LLM_MODEL", ""),
            llm_api_key: env_or("LLM_API_KEY", ""),

            embedding_base_url: env_or("EMBEDDING_BASE_URL", ""),
            embedding_model: env_or("EMBEDDING_MODEL", ""),
            embedding_api_key: env_or("EMBEDDING_API_KEY", ""),
            embedding_dim: env::var("EMBEDDING_DIM")
                .ok()
                .and_then(|v| v.trim().parse::<usize>().ok())
                .filter(|v| *v > 0),

            ocr_base_url: env_or("OCR_BASE_URL", ""),
            ocr_api_key: env_or("OCR_API_KEY", ""),
            image_embedding_base_url: env_or("IMAGE_EMBEDDING_BASE_URL", ""),

            index_interval_secs: env_u64("INDEX_INTERVAL", 300).max(30),
            auto_index_enabled: env_bool("AUTO_INDEX_ENABLED", true),
            index_debounce_secs: env_u64("INDEX_DEBOUNCE_SECONDS", 10),
            max_chunk_bytes: env_usize("MAX_CHUNK_BYTES", 16 * 1024 * 1024),
            max_agent_steps: env_usize("MAX_AGENT_STEPS", 8),
            max_context_tokens: env_usize("MAX_CONTEXT_TOKENS", 32768),
            trash_retention_days: env_i64("TRASH_RETENTION_DAYS", 0),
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
