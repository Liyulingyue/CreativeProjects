use crate::error::{AppError, AppResult};
use crate::models::Settings;
use chrono::Timelike;
use parking_lot::RwLock;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone)]
pub struct SettingsStore {
    path: PathBuf,
    /// The directory the cold backup may be in.
    ///
    /// The page picks the cold backup directory, but only inside this
    /// one: the deployment says what the service may write to, and a
    /// page cannot widen that.
    backup_root: Option<PathBuf>,
    inner: Arc<RwLock<Settings>>,
}

impl SettingsStore {
    pub fn load(
        path: PathBuf,
        storage_root: &Path,
        data_dir: &Path,
        backup_root: Option<PathBuf>,
    ) -> Self {
        let mut settings = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
            .unwrap_or_default();
        settings.storage_path = storage_root.to_string_lossy().to_string();
        settings.data_path = data_dir.to_string_lossy().to_string();
        // A cold backup directory that the deployment no longer allows
        // is dropped here.  The deployment may have changed since the
        // settings were written -- a backup disk was moved -- and a
        // directory that is not allowed any more would make every
        // other setting fail to save.
        if !cold_backup_allowed(&settings, backup_root.as_deref(), &settings.cold_backup_path) {
            if !settings.cold_backup_path.trim().is_empty() {
                tracing::warn!(
                    "冷备目录 {} 现在不在允许的地方了，先不管它",
                    settings.cold_backup_path
                );
            }
            settings.cold_backup_path.clear();
        }
        let store = Self {
            path,
            backup_root,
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
                // The two paths are owned by the deployment, not by the
                // page: they say where the service reads and writes, and
                // a page that could change them would be changing the
                // deployment behind the administrator's back.
                if key == "storage_path" || key == "data_path" {
                    continue;
                }
                obj.insert(key.clone(), val.clone());
            }
        }
        let stored = current.cold_backup_path.clone();
        let submitted = updates
            .get("cold_backup_path")
            .and_then(|v| v.as_str())
            .map(|v| v.to_string());
        let mut next: Settings = serde_json::from_value(value)
            .map_err(|e| AppError::BadRequest(format!("设置项不合法：{e}")))?;
        validate_windows(&next)?;
        // The page sends the whole settings, so the cold backup
        // directory is in there whether anybody touched it or not.
        // What was typed has to be right; what was already there and
        // is not allowed any more is simply dropped -- otherwise a
        // deployment that moved would lock the settings page.
        match submitted {
            Some(raw) if raw.trim() != stored.trim() => {
                validate_cold_backup(&next, self.backup_root.as_deref(), &raw)?;
                next.cold_backup_path = raw.trim().to_string();
            }
            _ => {
                if !cold_backup_allowed(&next, self.backup_root.as_deref(), &next.cold_backup_path) {
                    next.cold_backup_path.clear();
                }
            }
        }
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

/// The cold backup directory has to make sense before it is saved.
///
/// It is a directory on another disk: outside the netdisk and outside
/// the manager directory, and inside the one the deployment allows.  A
/// path that breaks one of those rules would not fail loudly later --
/// it would write the backup somewhere it does not belong, or write
/// over the source.
fn validate_cold_backup(
    settings: &Settings,
    backup_root: Option<&Path>,
    raw: &str,
) -> AppResult<()> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(());
    }
    if raw.contains("..") {
        return Err(AppError::BadRequest(
            "冷备目录里不能有 .. ：那会指到别处去".into(),
        ));
    }
    let path = Path::new(raw);
    if !path.is_absolute() {
        return Err(AppError::BadRequest("冷备目录要写绝对路径".into()));
    }
    for (label, root) in [
        ("网盘目录", &settings.storage_path),
        ("管理目录", &settings.data_path),
    ] {
        if root.trim().is_empty() {
            continue;
        }
        let root = Path::new(root.trim());
        if path.starts_with(root) {
            return Err(AppError::BadRequest(format!(
                "冷备目录不能放在{label}里面：{raw}"
            )));
        }
    }
    match backup_root {
        Some(root) => {
            if !path.starts_with(root) {
                return Err(AppError::BadRequest(format!(
                    "冷备目录只能在 {} 下面",
                    root.display()
                )));
            }
        }
        None => {
            return Err(AppError::BadRequest(
                "这台机器没有允许冷备的目录：要在部署里设置 SFM_BACKUP_ROOT".into(),
            ))
        }
    }
    Ok(())
}

/// Whether the deployment allows a cold backup in this directory.
///
/// An empty directory means "not set", which is allowed: the cold
/// backup is simply off.
fn cold_backup_allowed(settings: &Settings, backup_root: Option<&Path>, raw: &str) -> bool {
    validate_cold_backup(settings, backup_root, raw).is_ok()
}

fn validate_windows(settings: &Settings) -> AppResult<()> {
    if settings.index_interval < 30 {
        return Err(AppError::BadRequest("索引间隔不能小于 30 秒".into()));
    }
    for dir in &settings.index_exclude_dirs {
        let trimmed = dir.trim();
        if trimmed.is_empty() {
            continue;
        }
        // The paths are relative to the storage root.  An absolute
        // path or a `..` would let a page point the exclusion at
        // something outside the netdisk.
        if trimmed.starts_with('/') || trimmed.contains("..") || trimmed.contains('\\') {
            return Err(AppError::BadRequest(format!(
                "不索引的目录只能是存储根里的相对路径：{trimmed}"
            )));
        }
    }
    for dir in &settings.cold_backup_include_dirs {
        let trimmed = dir.trim();
        if trimmed.is_empty() {
            continue;
        }
        // The same rule as the index's exclude list: a path that
        // points outside the netdisk is refused rather than quietly
        // meaning something else.
        if trimmed.starts_with('/') || trimmed.contains("..") || trimmed.contains('\\') {
            return Err(AppError::BadRequest(format!(
                "要冷备的目录只能是存储根里的相对路径：{trimmed}"
            )));
        }
    }
    Ok(())
}

/// Whether `window` is active at `now`. `all`, empty, or an unparsable
/// window means all day, matching the old indexer's behaviour.
pub fn active_hours_contains(window: &str, now: chrono::NaiveTime) -> bool {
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

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sfm-settings-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_trash_keeps_what_is_in_it_until_something_says_otherwise() {
        let dir = scratch("trash-days");
        let file = dir.join("settings.json");
        std::fs::write(&file, "{}").unwrap();
        let store = SettingsStore::load(
            file.clone(),
            &dir.join("netdisk"),
            &dir.join("manager"),
            None,
        );
        // Nothing is thrown away on its own: the trash only empties
        // when somebody empties it by hand.
        assert_eq!(store.get().trash_retention_days, 0);

        // A number of days can be set, and it is kept.
        let saved = store
            .update(serde_json::json!({"trash_retention_days": 30}))
            .unwrap();
        assert_eq!(saved.trash_retention_days, 30);
        assert_eq!(store.get().trash_retention_days, 30);

        // And back to never.
        let saved = store
            .update(serde_json::json!({"trash_retention_days": 0}))
            .unwrap();
        assert_eq!(saved.trash_retention_days, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_backup_directory_outside_the_netdisk_is_refused() {
        let dir = scratch("include-dirs");
        let file = dir.join("settings.json");
        std::fs::write(&file, "{}").unwrap();
        let store = SettingsStore::load(file, &dir.join("netdisk"), &dir.join("manager"), None);

        // A relative path inside the netdisk is fine.
        let saved = store
            .update(serde_json::json!({"cold_backup_include_dirs": ["个人档案", "资料/2026"]}))
            .unwrap();
        assert_eq!(saved.cold_backup_include_dirs.len(), 2);

        // An absolute path or a `..` would point outside the netdisk.
        for bad in ["/etc", "../outside", "a\\b"] {
            let err = store
                .update(serde_json::json!({"cold_backup_include_dirs": [bad]}))
                .unwrap_err();
            assert!(
                err.to_string().contains("相对路径"),
                "{bad} should be refused: {err}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cold_backup_directory_the_deployment_no_longer_allows_is_dropped() {
        let dir = scratch("stale");
        let file = dir.join("settings.json");
        let stale = dir.join("elsewhere").display().to_string();
        std::fs::write(
            &file,
            format!(r#"{{"cold_backup_path":"{stale}","index_interval":300}}"#),
        )
        .unwrap();
        let store = SettingsStore::load(
            file,
            &dir.join("netdisk"),
            &dir.join("manager"),
            Some(dir.join("allowed")),
        );
        assert_eq!(store.get().cold_backup_path, "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stale_directory_does_not_lock_the_other_settings() {
        let dir = scratch("stale-update");
        let file = dir.join("settings.json");
        let stale = dir.join("elsewhere").display().to_string();
        std::fs::write(&file, format!(r#"{{"cold_backup_path":"{stale}"}}"#)).unwrap();
        let store = SettingsStore::load(
            file,
            &dir.join("netdisk"),
            &dir.join("manager"),
            Some(dir.join("allowed")),
        );
        // The page sends the whole settings, and the cold backup
        // directory in it is the one the server handed out.
        let current = store.get();
        let patch = serde_json::json!({
            "cold_backup_path": current.cold_backup_path,
            "trash_retention_days": 7,
        });
        let saved = store.update(patch).unwrap();
        assert_eq!(saved.trash_retention_days, 7);
        assert_eq!(saved.cold_backup_path, "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_directory_that_is_typed_in_has_to_be_right() {
        let dir = scratch("typed");
        let file = dir.join("settings.json");
        std::fs::write(&file, "{}").unwrap();
        let allowed = dir.join("allowed");
        std::fs::create_dir_all(&allowed).unwrap();
        let store = SettingsStore::load(
            file,
            &dir.join("netdisk"),
            &dir.join("manager"),
            Some(allowed.clone()),
        );
        // Inside the allowed directory: fine.
        let saved = store
            .update(serde_json::json!({"cold_backup_path": allowed.join("backup").display().to_string()}))
            .unwrap();
        assert!(saved.cold_backup_path.ends_with("backup"));
        // Outside it: refused.
        let outside = dir.join("outside").join("backup").display().to_string();
        let err = store
            .update(serde_json::json!({"cold_backup_path": outside}))
            .unwrap_err();
        assert!(err.to_string().contains("只能在"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn at(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn all_day_and_broken_windows_are_open() {
        assert!(active_hours_contains("all", at(3, 0)));
        assert!(active_hours_contains("", at(3, 0)));
        assert!(active_hours_contains("nonsense", at(3, 0)));
    }

    #[test]
    fn normal_and_wrapping_windows() {
        assert!(active_hours_contains("09:00-17:00", at(12, 0)));
        assert!(!active_hours_contains("09:00-17:00", at(18, 0)));
        assert!(active_hours_contains("23:00-07:00", at(2, 0)));
        assert!(!active_hours_contains("23:00-07:00", at(12, 0)));
    }
}
