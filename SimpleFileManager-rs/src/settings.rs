use crate::error::{AppError, AppResult};
use crate::models::Settings;
use chrono::Timelike;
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

fn validate_window(value: &str) -> bool {
    let value = value.trim();
    if value == "all" || value.is_empty() {
        return true;
    }
    let Some((start, end)) = value.split_once('-') else {
        return false;
    };
    let parse = |part: &str| -> Option<u32> {
        let (h, m) = part.split_once(':')?;
        let h: u32 = h.trim().parse().ok()?;
        let m: u32 = m.trim().parse().ok()?;
        if h > 24 || m > 59 || (h == 24 && m != 0) {
            return None;
        }
        Some(h * 60 + m)
    };
    parse(start).is_some() && parse(end).is_some()
}

fn validate_windows(settings: &Settings) -> AppResult<()> {
    for window in [&settings.image_index_window, &settings.ocr_window] {
        if !validate_window(window) {
            return Err(AppError::BadRequest(
                "时间窗口格式应为 HH:MM-HH:MM，例如 09:00-09:30（或 all 表示不限时）".into(),
            ));
        }
    }
    if settings.index_interval < 30 {
        return Err(AppError::BadRequest("索引间隔不能小于 30 秒".into()));
    }
    Ok(())
}

pub fn window_contains(window: &str, now: chrono::NaiveTime) -> bool {
    let window = window.trim();
    if window.is_empty() || window == "all" {
        return true;
    }
    let Some((start, end)) = window.split_once('-') else {
        return true;
    };
    let parse = |part: &str| -> Option<u32> {
        let (h, m) = part.split_once(':')?;
        let h: u32 = h.trim().parse().ok()?;
        let m: u32 = m.trim().parse().ok()?;
        if h > 24 || m > 59 {
            return None;
        }
        Some(h * 60 + m)
    };
    let (Some(start), Some(end)) = (parse(start), parse(end)) else {
        return true;
    };
    let minute = now.hour() * 60 + now.minute();
    if start == end {
        return true;
    }
    if start < end {
        minute >= start && minute < end
    } else {
        minute >= start || minute < end
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveTime;

    #[test]
    fn windows_parse_and_match() {
        assert!(window_contains(
            "all",
            NaiveTime::from_hms_opt(3, 0, 0).unwrap()
        ));
        assert!(window_contains(
            "09:00-17:00",
            NaiveTime::from_hms_opt(12, 0, 0).unwrap()
        ));
        assert!(!window_contains(
            "09:00-17:00",
            NaiveTime::from_hms_opt(18, 0, 0).unwrap()
        ));
        assert!(window_contains(
            "23:00-07:00",
            NaiveTime::from_hms_opt(2, 0, 0).unwrap()
        ));
        assert!(!window_contains(
            "23:00-07:00",
            NaiveTime::from_hms_opt(12, 0, 0).unwrap()
        ));
    }

    #[test]
    fn a_broken_window_means_all_day() {
        assert!(window_contains(
            "not-a-window",
            NaiveTime::from_hms_opt(12, 0, 0).unwrap()
        ));
    }
}
