use crate::error::{AppError, AppResult};
use crate::models::Settings;
use parking_lot::RwLock;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone)]
pub struct SettingsStore {
    path: PathBuf,
    inner: Arc<RwLock<Settings>>,
}

impl SettingsStore {
    pub fn load(path: PathBuf, storage_root: &Path) -> Self {
        let mut settings = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
            .unwrap_or_default();
        settings.storage_path = storage_root.to_string_lossy().to_string();
        let store = Self {
            path,
            inner: Arc::new(RwLock::new(settings)),
        };
        // Write a settings file on first start so the data directory is
        // self-describing, but never fail startup because of it.
        let _ = store.persist();
        store
    }

    pub fn get(&self) -> Settings {
        self.inner.read().clone()
    }

    pub fn update(&self, updates: serde_json::Value) -> AppResult<Settings> {
        let mut current = self.inner.write();
        let mut value = serde_json::to_value(&*current).map_err(AppError::internal)?;
        if let (Some(obj), Some(patch)) = (value.as_object_mut(), updates.as_object()) {
            for (key, val) in patch {
                // storage_path is owned by the deployment, not by the page.
                if key == "storage_path" {
                    continue;
                }
                obj.insert(key.clone(), val.clone());
            }
        }
        let next: Settings = serde_json::from_value(value)
            .map_err(|e| AppError::BadRequest(format!("设置项不合法：{e}")))?;
        validate_windows(&next)?;
        *current = next.clone();
        drop(current);
        self.persist()?;
        Ok(next)
    }

    fn persist(&self) -> AppResult<()> {
        let text = serde_json::to_string_pretty(&*self.inner.read()).map_err(AppError::internal)?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

fn validate_windows(settings: &Settings) -> AppResult<()> {
    if settings.index_interval < 30 {
        return Err(AppError::BadRequest("索引间隔不能小于 30 秒".into()));
    }
    Ok(())
}
