use crate::auth::AuthService;
use crate::config::Config;
use crate::db::{init_schema, Db};
use crate::error::AppResult;
use crate::settings::SettingsStore;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct ScanState {
    pub running: AtomicBool,
    pub last_scan_time: Mutex<Option<String>>,
    pub last_scan_files: AtomicU64,
    pub paused_until: Mutex<Option<Instant>>,
    pub skipped: Mutex<HashMap<String, String>>,
    pub progress: Mutex<(f64, Option<String>)>,
}

impl Default for ScanState {
    fn default() -> Self {
        Self {
            running: AtomicBool::new(false),
            last_scan_time: Mutex::new(None),
            last_scan_files: AtomicU64::new(0),
            paused_until: Mutex::new(None),
            skipped: Mutex::new(HashMap::new()),
            progress: Mutex::new((0.0, None)),
        }
    }
}

impl ScanState {
    pub fn is_paused(&self) -> bool {
        let mut guard = self.paused_until.lock();
        match *guard {
            Some(until) if until > Instant::now() => true,
            Some(_) => {
                *guard = None;
                false
            }
            None => false,
        }
    }

    pub fn pause(&self, seconds: u64) -> i64 {
        let until = Instant::now() + Duration::from_secs(seconds.max(1));
        *self.paused_until.lock() = Some(until);
        seconds as i64
    }

    pub fn resume(&self) {
        *self.paused_until.lock() = None;
    }

    pub fn remaining(&self) -> i64 {
        self.paused_until
            .lock()
            .map(|until| until.saturating_duration_since(Instant::now()).as_secs() as i64)
            .unwrap_or(0)
    }
}

pub struct AppState {
    pub cfg: Config,
    pub db: Db,
    pub search_db: Db,
    pub index_db: Db,
    pub auth: AuthService,
    pub settings: SettingsStore,
    pub http: reqwest::Client,
    pub dir_sizes: Mutex<HashMap<PathBuf, (u64, Instant)>>,
    pub scan: ScanState,
}

impl AppState {
    pub fn new(cfg: Config) -> anyhow::Result<Arc<Self>> {
        let db = Db::open(&cfg.app_db())?;
        let search_db = Db::open(&cfg.search_db())?;
        let index_db = Db::open(&cfg.index_db())?;
        init_schema(&db, &search_db, &index_db)?;

        let auth = AuthService::new(
            db.clone(),
            cfg.init_password.clone(),
            cfg.allow_insecure_no_auth,
        )?;
        let settings = SettingsStore::load(cfg.settings_file(), &cfg.storage_root);

        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(180))
            .connect_timeout(Duration::from_secs(10))
            .pool_idle_timeout(Duration::from_secs(60))
            .build()?;

        std::fs::create_dir_all(cfg.thumbnails_dir())?;
        std::fs::create_dir_all(cfg.uploads_dir())?;

        Ok(Arc::new(Self {
            cfg,
            db,
            search_db,
            index_db,
            auth,
            settings,
            http,
            dir_sizes: Mutex::new(HashMap::new()),
            scan: ScanState::default(),
        }))
    }

    pub fn dir_size(&self, path: &Path) -> u64 {
        if !path.is_dir() {
            return path.metadata().map(|m| m.len()).unwrap_or(0);
        }
        {
            let cache = self.dir_sizes.lock();
            if let Some((size, at)) = cache.get(path) {
                if at.elapsed() < Duration::from_secs(30) {
                    return *size;
                }
            }
        }
        let size = crate::util::dir_size(path);
        self.dir_sizes
            .lock()
            .insert(path.to_path_buf(), (size, Instant::now()));
        size
    }

    pub fn invalidate_size(&self, path: &Path) {
        let mut cache = self.dir_sizes.lock();
        cache.remove(path);
        if let Some(parent) = path.parent() {
            cache.remove(parent);
        }
    }

    pub fn settings_snapshot(&self) -> crate::models::Settings {
        self.settings.get()
    }

    pub fn retention_days(&self) -> i64 {
        self.settings.get().trash_retention_days
    }

    pub fn current_embedding_config(&self) -> AppResult<Option<EmbeddingConfig>> {
        let cfg = self.cfg.clone();
        let provider: Option<(String, String, String, String)> = self.db.call_sync(|conn| {
            Ok(conn
                .query_row(
                    "SELECT base_url, model, api_key, dim FROM embedding_providers
                 WHERE is_index = 1 LIMIT 1",
                    [],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                        ))
                    },
                )
                .ok()
                .or_else(|| {
                    conn.query_row(
                        "SELECT base_url, model, api_key, dim FROM embedding_providers
                     WHERE is_search = 1 LIMIT 1",
                        [],
                        |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, String>(1)?,
                                row.get::<_, String>(2)?,
                                row.get::<_, String>(3)?,
                            ))
                        },
                    )
                    .ok()
                }))
        })?;

        if let Some((base_url, model, api_key, dim)) = provider {
            let dim = dim.parse::<usize>().ok().filter(|d| *d > 0);
            return Ok(Some(EmbeddingConfig {
                base_url,
                model,
                api_key,
                dim,
            }));
        }
        if !cfg.embedding_base_url.is_empty() {
            return Ok(Some(EmbeddingConfig {
                base_url: cfg.embedding_base_url,
                model: cfg.embedding_model,
                api_key: cfg.embedding_api_key,
                dim: cfg.embedding_dim,
            }));
        }
        Ok(None)
    }

    pub fn main_llm_provider(&self) -> AppResult<Option<LlmConfig>> {
        let provider: Option<LlmConfig> = self.db.call_sync(|conn| {
            Ok(conn
                .query_row(
                    "SELECT base_url, model, api_key, max_tokens FROM llm_providers
                 WHERE is_main = 1 LIMIT 1",
                    [],
                    |row| {
                        Ok(LlmConfig {
                            base_url: row.get(0)?,
                            model: row.get(1)?,
                            api_key: row.get(2)?,
                            max_tokens: row.get(3)?,
                        })
                    },
                )
                .ok())
        })?;
        if provider.is_some() {
            return Ok(provider);
        }
        if !self.cfg.llm_base_url.is_empty() {
            return Ok(Some(LlmConfig {
                base_url: self.cfg.llm_base_url.clone(),
                model: self.cfg.llm_model.clone(),
                api_key: self.cfg.llm_api_key.clone(),
                max_tokens: None,
            }));
        }
        Ok(None)
    }
}

#[derive(Clone, Debug)]
pub struct EmbeddingConfig {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub dim: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct LlmConfig {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub max_tokens: Option<i64>,
}
