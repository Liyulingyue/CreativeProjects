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
    /// The cold backup: what it is doing, and when it last ran.
    pub backup: crate::backup::BackupState,
    pub http: reqwest::Client,
    pub dir_sizes: Mutex<HashMap<PathBuf, (u64, Instant)>>,
    /// Only one walk of the tree at a time.
    ///
    /// Two of them would read the same disk twice and make both of
    /// them slower, so the second one waits for the first -- and finds
    /// the sizes already in the cache when it gets its turn.
    pub size_lock: Mutex<()>,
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
        let settings = SettingsStore::load(
            cfg.settings_file(),
            &cfg.storage_root,
            &cfg.data_dir,
            cfg.backup_root.clone(),
        );

        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(180))
            .connect_timeout(Duration::from_secs(10))
            .pool_idle_timeout(Duration::from_secs(60))
            .build()?;

        let backup = crate::backup::BackupState::load(&cfg.data_dir);

        std::fs::create_dir_all(cfg.thumbnails_dir())?;
        // The uploads directory lives in the storage root, and the
        // storage root may be a disk that is not plugged in.  Making
        // the directory here would put it on the system disk, where it
        // would sit next to the real one and be found later.
        //
        // And it is not a reason to fail: the disk may be on its way
        // out, and a directory that cannot be made now is a directory
        // the upload manager will make when it is needed.  A drive
        // that is unplugged while the service starts must not stop it
        // from starting.
        if crate::storage::status_probe(&cfg).is_ready() {
            let _ = std::fs::create_dir_all(cfg.uploads_dir());
        }

        let state = Arc::new(Self {
            cfg,
            db,
            search_db,
            index_db,
            auth,
            settings,
            backup,
            http,
            dir_sizes: Mutex::new(HashMap::new()),
            size_lock: Mutex::new(()),
            scan: ScanState::default(),
        });

        // Rows that were written under a host path are rewritten once,
        // so that a data directory copied to another machine still
        // knows where its shares, its history and its vectors are.
        if let Err(e) = crate::migrate::rewrite_paths(&state) {
            tracing::warn!("没能把旧的绝对路径改成相对路径：{e}");
        }

        // Session tokens that have run out are of no use to anybody, but
        // they would otherwise sit in the table forever.
        match state.auth.purge_expired_tokens() {
            Ok(n) if n > 0 => tracing::info!("清掉了 {n} 个过期的登录凭证"),
            Ok(_) => {}
            Err(e) => tracing::warn!("清理过期的登录凭证失败：{e}"),
        }

        Ok(state)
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

    /// The size of a directory, giving up when the walk is cancelled.
    ///
    /// A cancelled walk is not cached: half of a tree is not a size.
    pub fn dir_size_cancelable(&self, path: &Path, cancel: &AtomicBool) -> Option<u64> {
        if !path.is_dir() {
            return Some(path.metadata().map(|m| m.len()).unwrap_or(0));
        }
        {
            let cache = self.dir_sizes.lock();
            if let Some((size, at)) = cache.get(path) {
                if at.elapsed() < Duration::from_secs(30) {
                    return Some(*size);
                }
            }
        }
        let size = crate::util::dir_size_cancelable(path, cancel)?;
        self.dir_sizes
            .lock()
            .insert(path.to_path_buf(), (size, Instant::now()));
        Some(size)
    }

    pub fn invalidate_size(&self, path: &Path) {
        let mut cache = self.dir_sizes.lock();
        cache.remove(path);
        if let Some(parent) = path.parent() {
            cache.remove(parent);
        }
    }

    pub fn retention_days(&self) -> i64 {
        self.settings.get().trash_retention_days
    }

    /// The text-embedding provider holding a role, straight from the
    /// table. `None` when nobody has that role.
    fn embedding_by_role(&self, column: &str) -> AppResult<Option<EmbeddingConfig>> {
        self.db.call_sync(|conn| {
            Ok(conn
                .query_row(
                    &format!(
                        "SELECT base_url, model, api_key FROM embedding_providers
                         WHERE {column} = 1 LIMIT 1"
                    ),
                    [],
                    |row| {
                        Ok(EmbeddingConfig {
                            base_url: row.get(0)?,
                            model: row.get(1)?,
                            api_key: row.get(2)?,
                        })
                    },
                )
                .ok())
        })
    }

    fn env_embedding_config(&self) -> Option<EmbeddingConfig> {
        if self.cfg.embedding_base_url.is_empty() {
            return None;
        }
        Some(EmbeddingConfig {
            base_url: self.cfg.embedding_base_url.clone(),
            model: self.cfg.embedding_model.clone(),
            api_key: self.cfg.embedding_api_key.clone(),
        })
    }

    /// The provider that writes vectors into the index. A provider with
    /// only the Search box ticked still serves this path, so one
    /// provider is enough for the whole feature; the environment is the
    /// last resort.
    pub fn index_embedding_config(&self) -> AppResult<Option<EmbeddingConfig>> {
        Ok(self
            .embedding_by_role("is_index")?
            .or(self.embedding_by_role("is_search")?)
            .or(self.env_embedding_config()))
    }

    /// The provider that turns a query into a vector: the Search one
    /// when there is one, otherwise the same provider the index was
    /// built with.
    pub fn search_embedding_config(&self) -> AppResult<Option<EmbeddingConfig>> {
        Ok(self
            .embedding_by_role("is_search")?
            .or(self.embedding_by_role("is_index")?)
            .or(self.env_embedding_config()))
    }

    /// Where the OCR and the image-embedding services live, as the
    /// settings page stored them. An empty field means "not set there".
    /// Unlike the LLM and text-embedding services, which are lists with
    /// roles, each of these is one address (and, for OCR, one key).
    pub fn service_endpoints(&self) -> ServiceEndpoints {
        self.db
            .call_sync(|conn| {
                Ok(conn
                    .query_row(
                        "SELECT ocr_base_url, ocr_api_key, image_embedding_base_url
                         FROM service_endpoints WHERE id = 1",
                        [],
                        |row| {
                            Ok(ServiceEndpoints {
                                ocr_base_url: row.get(0)?,
                                ocr_api_key: row.get(1)?,
                                image_embedding_base_url: row.get(2)?,
                            })
                        },
                    )
                    .ok())
            })
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    /// OCR address and key as one pair. The page's pair is used when it
    /// has an address, otherwise the deployment's. The two sources are
    /// never mixed, so a key written on the page is not sent to an
    /// address that came from somewhere else.
    pub fn ocr_config(&self) -> OcrConfig {
        let stored = self.service_endpoints();
        if stored.ocr_base_url.trim().is_empty() {
            OcrConfig {
                base_url: self.cfg.ocr_base_url.clone(),
                api_key: self.cfg.ocr_api_key.clone(),
            }
        } else {
            OcrConfig {
                base_url: stored.ocr_base_url,
                api_key: stored.ocr_api_key,
            }
        }
    }

    pub fn image_embedding_base_url(&self) -> String {
        let stored = self.service_endpoints().image_embedding_base_url;
        if stored.trim().is_empty() {
            self.cfg.image_embedding_base_url.clone()
        } else {
            stored
        }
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
}

#[derive(Clone, Debug)]
pub struct LlmConfig {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub max_tokens: Option<i64>,
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct ServiceEndpoints {
    pub ocr_base_url: String,
    pub ocr_api_key: String,
    pub image_embedding_base_url: String,
}

#[derive(Clone, Debug)]
pub struct OcrConfig {
    pub base_url: String,
    pub api_key: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A state of its own in a fresh directory, so a test never touches
    /// a real data directory or another test's rows.
    fn fresh_state(tune: impl FnOnce(&mut Config)) -> Arc<AppState> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("sfm-state-test-{}-{n}", std::process::id()));
        let mut cfg = Config {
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
        tune(&mut cfg);
        std::fs::create_dir_all(&cfg.data_dir).unwrap();
        AppState::new(cfg).unwrap()
    }

    fn add_embedding_provider(state: &AppState, base_url: &str, index: bool, search: bool) {
        state
            .db
            .call_sync(move |conn| {
                conn.execute(
                    "INSERT INTO embedding_providers (id, name, base_url, model, api_key, is_index, is_search)
                     VALUES (?1, ?1, ?2, 'm', '', ?3, ?4)",
                    rusqlite::params![base_url, base_url, index as i64, search as i64],
                )?;
                Ok(())
            })
            .unwrap();
    }

    fn remove_dir(state: Arc<AppState>) {
        let root = state.cfg.storage_root.clone();
        drop(state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_search_role_decides_which_provider_answers_a_query() {
        let state = fresh_state(|_| {});
        add_embedding_provider(&state, "http://index", true, false);
        add_embedding_provider(&state, "http://search", false, true);
        let index = state.index_embedding_config().unwrap().unwrap();
        let search = state.search_embedding_config().unwrap().unwrap();
        remove_dir(state);
        assert_eq!(index.base_url, "http://index");
        assert_eq!(search.base_url, "http://search");
    }

    #[test]
    fn one_provider_with_either_role_serves_both_paths() {
        for (index, search) in [(true, false), (false, true)] {
            let state = fresh_state(|_| {});
            add_embedding_provider(&state, "http://only", index, search);
            let got = (
                state.index_embedding_config().unwrap().unwrap().base_url,
                state.search_embedding_config().unwrap().unwrap().base_url,
            );
            remove_dir(state);
            assert_eq!(got, ("http://only".to_string(), "http://only".to_string()));
        }
    }

    #[test]
    fn without_a_provider_the_environment_is_used_for_both_roles() {
        let state = fresh_state(|cfg| {
            cfg.embedding_base_url = "http://env".into();
            cfg.embedding_model = "env-model".into();
        });
        let index = state.index_embedding_config().unwrap().unwrap();
        let search = state.search_embedding_config().unwrap().unwrap();
        remove_dir(state);
        assert_eq!(index.base_url, "http://env");
        assert_eq!(index.model, "env-model");
        assert_eq!(search.base_url, "http://env");
    }

    #[test]
    fn the_page_beats_the_environment_and_never_borrows_its_key() {
        let state = fresh_state(|cfg| {
            cfg.ocr_base_url = "http://env-ocr".into();
            cfg.ocr_api_key = "env-key".into();
            cfg.image_embedding_base_url = "http://env-image".into();
        });
        let from_env = state.ocr_config();
        let image_from_env = state.image_embedding_base_url();
        assert_eq!(from_env.base_url, "http://env-ocr");
        assert_eq!(from_env.api_key, "env-key");
        assert_eq!(image_from_env, "http://env-image");

        state
            .db
            .call_sync(|conn| {
                conn.execute(
                    "UPDATE service_endpoints
                     SET ocr_base_url = 'http://page-ocr', image_embedding_base_url = 'http://page-image'
                     WHERE id = 1",
                    [],
                )?;
                Ok(())
            })
            .unwrap();
        let from_page = state.ocr_config();
        let image_from_page = state.image_embedding_base_url();
        remove_dir(state);
        assert_eq!(from_page.base_url, "http://page-ocr");
        // The environment's key stays with the environment's address.
        assert_eq!(from_page.api_key, "");
        assert_eq!(image_from_page, "http://page-image");
    }
}
