//! 特征缓存：避免重复解码大图。
//!
//! 格式对齐 Python 侧 `src/dedup/cache.py`，这样缓存页、
//! 导出/导入接口能互通：
//!
//! - `hashes.json`: `{ key: {type, file_path, mtime, data} }`
//! - `exif.json`:    `{ key: {file_path, mtime, data} }`
//!
//! 缓存键是 `sha256("{path}:{mtime}")[..16]`。
//!
//! 原来的 Rust 实现用 `DefaultHasher`（SipHash），那个哈希算法
//! **不保证跨 Rust 版本稳定**，而且和 Python 的 sha256 完全对不上 ——
//! 导出的缓存在另一边永远查不到。这里统一成 sha256。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::exif::ExifFeature;
use super::hash::MultiHash;
use crate::paths::{data_dir, FOLDER_CACHE_DIR_NAME};

/// 缓存键：`sha256("{path}:{mtime}")` 的前 16 位十六进制。
///
/// mtime 用 `{:?}` 格式化 —— Rust 对整数值的浮点会输出 `1730000000.0`，
/// 与 Python 的 `f"{mtime}"` 一致（`{}` 则会输出 `1730000000`，对不上）。
pub fn path_key(path: &str, mtime: f64) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!("{}:{:?}", path, mtime).as_bytes());
    let digest = hasher.finalize();
    digest.iter().take(8).map(|b| format!("{:02x}", b)).collect()
}

/// 读取文件修改时间（Unix 秒，浮点）。
pub fn mtime_of(path: &Path) -> f64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HashEntry {
    #[serde(rename = "type")]
    pub entry_type: String,
    pub file_path: String,
    pub mtime: f64,
    pub data: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExifEntry {
    pub file_path: String,
    pub mtime: f64,
    pub data: serde_json::Value,
}

/// 缓存所在目录。
///
/// folder 模式下是 `<基准目录>/.photoanalyzer/`，
/// project 模式是 `data_dir()/features/`。
pub fn cache_dir(folder_mode: bool, base_dir: Option<&Path>) -> PathBuf {
    if folder_mode {
        match base_dir {
            Some(base) => base.join(FOLDER_CACHE_DIR_NAME),
            None => data_dir().join("features"),
        }
    } else {
        data_dir().join("features")
    }
}

fn hashes_file(dir: &Path) -> PathBuf {
    dir.join("hashes.json")
}

fn exif_file(dir: &Path) -> PathBuf {
    dir.join("exif.json")
}

fn load_map<T: for<'de> Deserialize<'de>>(path: &Path) -> HashMap<String, T> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<HashMap<String, T>>(&s).ok())
        .unwrap_or_default()
}

fn save_map<T: Serialize>(path: &Path, map: &HashMap<String, T>) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(map) {
        let _ = std::fs::write(path, json);
    }
}

/// 特征缓存。
///
/// 生命周期是「读 → 用 → 写」：构造时把磁盘上的内容全读进内存，
/// 处理完调用 [`FeatureCache::flush`] 落盘。
pub struct FeatureCache {
    dir: PathBuf,
    hashes: HashMap<String, HashEntry>,
    exif: HashMap<String, ExifEntry>,
    /// 记录哪些键被改动过，避免无谓的整文件重写
    hashes_dirty: bool,
    exif_dirty: bool,
}

impl FeatureCache {
    pub fn open(dir: PathBuf) -> Self {
        let hashes = load_map::<HashEntry>(&hashes_file(&dir));
        let exif = load_map::<ExifEntry>(&exif_file(&dir));
        Self {
            dir,
            hashes,
            exif,
            hashes_dirty: false,
            exif_dirty: false,
        }
    }

    /// 查感知哈希缓存。
    pub fn get_hashes(&self, path: &str, mtime: f64) -> Option<MultiHash> {
        let key = path_key(path, mtime);
        let entry = self.hashes.get(&key)?;
        if entry.entry_type != "hash_multihash" {
            return None;
        }
        let data = entry.data.as_object()?;
        Some(MultiHash::from_hex(
            data.get("phash").and_then(|v| v.as_str()),
            data.get("ahash").and_then(|v| v.as_str()),
            data.get("dhash").and_then(|v| v.as_str()),
        ))
    }

    /// 写感知哈希缓存。
    pub fn set_hashes(&mut self, path: &str, mtime: f64, hashes: &MultiHash) {
        let mut data = serde_json::Map::new();
        if let Some(h) = hashes.phash {
            data.insert("phash".into(), h.to_hex().into());
        }
        if let Some(h) = hashes.ahash {
            data.insert("ahash".into(), h.to_hex().into());
        }
        if let Some(h) = hashes.dhash {
            data.insert("dhash".into(), h.to_hex().into());
        }
        let key = path_key(path, mtime);
        self.hashes.insert(
            key,
            HashEntry {
                entry_type: "hash_multihash".to_string(),
                file_path: path.to_string(),
                mtime,
                data: serde_json::Value::Object(data),
            },
        );
        self.hashes_dirty = true;
    }

    /// 查 EXIF 缓存。
    pub fn get_exif(&self, path: &str, mtime: f64) -> Option<ExifFeature> {
        let key = path_key(path, mtime);
        let entry = self.exif.get(&key)?;
        let data = entry.data.as_object()?;
        let datetime = data
            .get("datetime")
            .and_then(|v| v.as_str())
            .and_then(super::exif::parse_iso_datetime);
        Some(ExifFeature {
            datetime,
            camera_make: data
                .get("camera_make")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            camera_model: data
                .get("camera_model")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
        })
    }

    /// 写 EXIF 缓存。
    pub fn set_exif(&mut self, path: &str, mtime: f64, feature: &ExifFeature) {
        let mut data = serde_json::Map::new();
        if let Some(dt) = feature.datetime {
            // 与 Python 的 isoformat() 对齐
            data.insert("datetime".into(), dt.format("%Y-%m-%dT%H:%M:%S").to_string().into());
        }
        if let Some(make) = &feature.camera_make {
            data.insert("camera_make".into(), make.clone().into());
        }
        if let Some(model) = &feature.camera_model {
            data.insert("camera_model".into(), model.clone().into());
        }
        let key = path_key(path, mtime);
        self.exif.insert(
            key,
            ExifEntry {
                file_path: path.to_string(),
                mtime,
                data: serde_json::Value::Object(data),
            },
        );
        self.exif_dirty = true;
    }

    /// 落盘。只写改动过的文件。
    pub fn flush(&mut self) {
        if self.hashes_dirty {
            save_map(&hashes_file(&self.dir), &self.hashes);
            self.hashes_dirty = false;
        }
        if self.exif_dirty {
            save_map(&exif_file(&self.dir), &self.exif);
            self.exif_dirty = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_is_16_hex_chars() {
        let k = path_key("C:/a/b.jpg", 1730000000.0);
        assert_eq!(k.len(), 16);
        assert!(k.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn key_is_deterministic() {
        let a = path_key("C:/a/b.jpg", 1730000000.0);
        let b = path_key("C:/a/b.jpg", 1730000000.0);
        assert_eq!(a, b);
    }

    #[test]
    fn key_differs_by_path_and_mtime() {
        let base = path_key("C:/a/b.jpg", 1730000000.0);
        assert_ne!(base, path_key("C:/a/c.jpg", 1730000000.0));
        assert_ne!(base, path_key("C:/a/b.jpg", 1730000001.0));
    }

    #[test]
    fn key_matches_python_sha256_prefix() {
        // Python: hashlib.sha256(f"{path}:{mtime}".encode()).hexdigest()[:16]
        // 对 mtime = 1730000000.0，Python 的 f-string 得到 "1730000000.0"
        // 所以输入串是 "C:/a/b.jpg:1730000000.0"
        let expected = {
            let mut h = Sha256::new();
            h.update(b"C:/a/b.jpg:1730000000.0");
            h.finalize().iter().take(8).map(|b| format!("{:02x}", b)).collect::<String>()
        };
        assert_eq!(path_key("C:/a/b.jpg", 1730000000.0), expected);
    }

    #[test]
    fn whole_number_mtime_keeps_decimal_point() {
        // Rust 的 `{}` 会把 1730000000.0 打成 "1730000000"，和 Python 对不上；
        // 必须用 `{:?}` 保留小数点。
        assert_eq!(format!("{}", 1730000000.0f64), "1730000000");
        assert_eq!(format!("{:?}", 1730000000.0f64), "1730000000.0");
    }

    #[test]
    fn roundtrip_hashes_and_exif() {
        let dir = std::env::temp_dir().join("photoanalyzer_dedup_cache_test");
        let _ = std::fs::remove_dir_all(&dir);
        let mut cache = FeatureCache::open(dir.clone());

        let hashes = MultiHash {
            phash: Some(super::super::hash::ImageHash(0x1234)),
            ahash: Some(super::super::hash::ImageHash(0x5678)),
            dhash: Some(super::super::hash::ImageHash(0x9abc)),
        };
        cache.set_hashes("C:/a.jpg", 100.0, &hashes);

        let feature = ExifFeature {
            datetime: super::super::exif::parse_exif_datetime("2024:05:01 12:00:00"),
            camera_make: Some("Canon".into()),
            camera_model: Some("R7".into()),
        };
        cache.set_exif("C:/a.jpg", 100.0, &feature);
        cache.flush();

        // 重新打开，确认落盘后可读回
        let reopened = FeatureCache::open(dir.clone());
        let got = reopened.get_hashes("C:/a.jpg", 100.0).expect("哈希应可读回");
        assert_eq!(got.phash, hashes.phash);
        assert_eq!(got.ahash, hashes.ahash);
        assert_eq!(got.dhash, hashes.dhash);

        let got_exif = reopened.get_exif("C:/a.jpg", 100.0).expect("EXIF 应可读回");
        assert_eq!(got_exif.camera_make.as_deref(), Some("Canon"));
        assert_eq!(got_exif.datetime, feature.datetime);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_miss_returns_none() {
        let dir = std::env::temp_dir().join("photoanalyzer_dedup_cache_miss");
        let _ = std::fs::remove_dir_all(&dir);
        let cache = FeatureCache::open(dir.clone());
        assert!(cache.get_hashes("C:/none.jpg", 1.0).is_none());
        assert!(cache.get_exif("C:/none.jpg", 1.0).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
