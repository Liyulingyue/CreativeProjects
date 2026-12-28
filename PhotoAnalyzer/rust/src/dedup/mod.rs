//! 去重管线。
//!
//! 移植自 Python 侧 `src/dedup/composite.py` 的 `CompositeDeduplicator`。
//!
//! 阶段是**顺序瀑布**，不是求交集：
//!
//! ```text
//! 1. EXIF 时间聚类（同相机 + Δt <= 窗口）→ 只留 >1 张的组
//! 2. 剩下的（不在任何 EXIF 组里）→ 感知哈希聚类 → 只留 >1 张的组
//! 3. 再剩下的 → 语义嵌入聚类（MobileNetV3 / CLIP）→ 只留 >1 张的组
//! ```
//!
//! 只有长度 > 1 的组才会被标记为「已处理」，所以 EXIF 阶段的落单项
//! 会流转到哈希阶段；哈希阶段的落单项再流转到嵌入阶段。
//!
//! ## 与 Python 的差异
//!
//! - **嵌入的预处理不同**：Python 用 torch `CLIPProcessor`
//!   （短边缩放 + 中心裁剪），这里用 mixpipe（整张 squash 到 224×224）。
//!   两边算出的嵌入值对不上，**缓存不能混用**，跨实现只能比分组结构。
//! - **文件族按目录作用域**：Python 的 `_get_stem` 只取文件名主干，
//!   跨目录同名会串成一族；这里用 `(父目录, 主干)`。
//! - **siblings 不含自身**：Python 的 `_get_all_siblings` 包含自身，
//!   前端显示 `siblings.length + 1` 会多算 1。
//! - **缩放器不逐位对齐 Pillow**：`image` crate 的 Lanczos3 与 Pillow 的
//!   实现接近但不完全相同，所以 Rust 算出的哈希可能与 Python 侧有细微差异。
//!   灰度转换和 DCT 是严格对齐的。

pub mod cache;
pub mod embedding;
pub mod exif;
pub mod family;
pub mod hash;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::models::{DedupGroup, DedupItem};
use cache::{mtime_of, FeatureCache};
use embedding::EmbeddingModel;
use exif::ExifFeature;
use family::{build_families, representative_paths, siblings_of, FamilyKey};
use hash::MultiHash;

/// 管线配置。
#[derive(Debug, Clone)]
pub struct DedupConfig {
    pub use_exif: bool,
    pub use_phash: bool,
    /// 是否启用语义嵌入阶段
    pub use_embedding: bool,
    /// 嵌入模型（MobileNetV3 小模型 / CLIP 大模型）
    pub embedding_model: EmbeddingModel,
    /// 嵌入阶段的相似度阈值
    pub embedding_threshold: f32,
    /// 指定的模型文件位置（文件或目录）。没有则用默认来源。
    pub embedding_model_path: Option<String>,
    /// EXIF 时间窗口（秒）
    pub exif_time_window: i64,
    /// 感知哈希的 Hamming 距离阈值
    pub phash_threshold: u32,
    /// 是否启用特征缓存
    pub use_cache: bool,
}

impl Default for DedupConfig {
    fn default() -> Self {
        Self {
            use_exif: true,
            use_phash: true,
            use_embedding: false,
            embedding_model: EmbeddingModel::MobileNet,
            embedding_threshold: EmbeddingModel::MobileNet.default_threshold(),
            embedding_model_path: None,
            exif_time_window: 5,
            phash_threshold: 5,
            use_cache: true,
        }
    }
}

/// 从设置里读出管线配置。
pub fn config_from_settings(settings: &crate::models::AppSettings) -> DedupConfig {
    let mut config = DedupConfig::default();
    for stage in &settings.dedup_stages {
        match stage.type_field.as_str() {
            "exif" => {
                config.use_exif = stage.enabled;
                if let Some(w) = stage.params.get("time_window").and_then(|v| v.as_i64()) {
                    config.exif_time_window = w;
                }
            }
            "phash" => {
                config.use_phash = stage.enabled;
                if let Some(t) = stage.params.get("threshold").and_then(|v| v.as_u64()) {
                    config.phash_threshold = t as u32;
                }
            }
            "embedding" => {
                config.use_embedding = stage.enabled;
                if let Some(m) = stage.params.get("model").and_then(|v| v.as_str()) {
                    // 认不出来的模型 id 不改配置，保留默认值 ——
                    // 悄悄换成别的模型比报错更难排查。
                    if let Some(model) = EmbeddingModel::from_id(m) {
                        config.embedding_model = model;
                        // 阈值没单独配的话，用该模型的默认档。
                        if stage.params.get("threshold").is_none() {
                            config.embedding_threshold = model.default_threshold();
                        }
                    }
                }
                if let Some(t) = stage.params.get("threshold").and_then(|v| v.as_f64()) {
                    config.embedding_threshold = t as f32;
                }
            }
            _ => {}
        }
    }

    // 模型路径要在模型确定之后再取 —— 设置里是按模型 id 存的
    // （`embedding_model_paths`），而模型可能被上一轮循环改过。
    config.embedding_model_path = settings
        .embedding_model_paths
        .get(config.embedding_model.id())
        .filter(|p| !p.trim().is_empty())
        .cloned();

    config
}

/// 一组路径的公共祖先目录。
///
/// 去重的特征缓存要放在「这批照片的根目录」下。早先用的是
/// 「第一张照片的父目录」，照片分散在 `102EOSR7/`、`103EOSR7/` 这类
/// 子目录里时，缓存会落到 `102EOSR7\.photoanalyzer\` ——
/// 和 Python 侧（找最近的 `.photoanalyzer`）、以及评分结果落点
/// （`services.rs` 的 `add_results`）都对不上。
///
/// 路径跨盘（`C:` 和 `D:`）时没有公共祖先，退回第一个路径的父目录。
pub fn common_ancestor(paths: &[PathBuf]) -> Option<PathBuf> {
    let mut iter = paths.iter().filter_map(|p| p.parent());
    let first = iter.next()?;
    let mut base = first.to_path_buf();
    for other in iter {
        base = common_prefix(&base, other);
        // 公共前缀退到只剩盘符（没有 RootDir）就没意义了，
        // 说明这批路径跨盘，用第一个路径的父目录兜底。
        if base.components().count() < 2 {
            return Some(first.to_path_buf());
        }
    }
    Some(base)
}

/// 两个路径的最长公共前缀目录。
fn common_prefix(a: &Path, b: &Path) -> PathBuf {
    let ac: Vec<_> = a.components().collect();
    let bc: Vec<_> = b.components().collect();
    let mut out = PathBuf::new();
    for (x, y) in ac.iter().zip(bc.iter()) {
        if x != y {
            break;
        }
        out.push(x.as_os_str());
    }
    out
}

/// 跑完整条管线。
///
/// `paths` 应包含图片和 RAW —— RAW 只参与文件族（用于显示 siblings），
/// 不参与哈希和聚类。
pub fn run_pipeline(paths: &[PathBuf], config: &DedupConfig) -> Vec<DedupGroup> {
    // 路径先规范化。
    //
    // 调用方可能传 `G:/合肥`（正斜杠）也可能是 `G:\合肥`，walkdir 拼出来的
    // 子路径分隔符会跟着变（`G:/合肥\102EOSR7\a.JPG`）。而分析结果的
    // file_path 是规范化过的全反斜杠 —— 两者对不上，界面上就查不到分数，
    // 「只留最高分」也会退化成「保留第一张」。
    let normalized: Vec<PathBuf> = paths
        .iter()
        .map(|p| PathBuf::from(crate::analysis::canonical_path(&p.to_string_lossy())))
        .collect();

    let families = build_families(&normalized);
    let representatives = representative_paths(&families);

    // 只有能解码的图片才参与聚类
    let candidates: Vec<PathBuf> = representatives
        .iter()
        .filter(|p| {
            p.extension()
                .map(|e| family::is_image_ext(&e.to_string_lossy()))
                .unwrap_or(false)
        })
        .cloned()
        .collect();

    if candidates.is_empty() {
        return Vec::new();
    }

    let cache_dir = cache::cache_dir(true, common_ancestor(&candidates).as_deref());
    let mut cache = if config.use_cache {
        Some(FeatureCache::open(cache_dir.clone()))
    } else {
        None
    };

    let mut groups: Vec<DedupGroup> = Vec::new();
    let mut consumed: HashSet<String> = HashSet::new();

    // ---- 阶段一：EXIF 时间聚类 ----
    if config.use_exif {
        let features: Vec<Option<ExifFeature>> = candidates
            .par_iter()
            .map(|p| {
                let path_str = p.to_string_lossy().to_string();
                let mtime = mtime_of(p);
                if let Some(c) = cache.as_ref() {
                    if let Some(f) = c.get_exif(&path_str, mtime) {
                        return Some(f);
                    }
                }
                let f = exif::extract(p)?;
                Some(f)
            })
            .collect();

        // 缓存要回写，但 rayon 并行时拿不到可变引用，收集完统一写
        if let Some(c) = cache.as_mut() {
            for (p, f) in candidates.iter().zip(features.iter()) {
                if let Some(f) = f {
                    c.set_exif(&p.to_string_lossy(), mtime_of(p), f);
                }
            }
        }

        for indices in exif::cluster(&features, config.exif_time_window) {
            let items: Vec<PathBuf> = indices.iter().map(|&i| candidates[i].clone()).collect();
            for p in &items {
                consumed.insert(p.to_string_lossy().to_string());
            }
            // 组名用锚点的拍摄时间，对齐 Python 的 `burst_%Y%m%d_%H%M%S`。
            // 界面上只显示组名前 8 位，用路径的话会全是 "exif_gro"，没有信息量。
            let group_id = features[indices[0]]
                .as_ref()
                .and_then(|f| f.datetime)
                .map(|dt| format!("exif_{}", dt.format("%Y%m%d_%H%M%S")))
                .unwrap_or_else(|| format!("exif_group_{}", groups.len()));
            groups.push(build_group(
                &items,
                &group_id,
                "exif",
                &families,
                // EXIF 组不比较相似度，保持 0（前端会隐藏）
                None,
            ));
        }
    }

    // ---- 阶段二：感知哈希 ----
    if config.use_phash {
        let remaining: Vec<PathBuf> = candidates
            .iter()
            .filter(|p| !consumed.contains(&p.to_string_lossy().to_string()))
            .cloned()
            .collect();

        if !remaining.is_empty() {
            let hashes: Vec<Option<MultiHash>> = remaining
                .par_iter()
                .map(|p| {
                    let path_str = p.to_string_lossy().to_string();
                    let mtime = mtime_of(p);
                    if let Some(c) = cache.as_ref() {
                        if let Some(h) = c.get_hashes(&path_str, mtime) {
                            if !h.is_empty() {
                                return Some(h);
                            }
                        }
                    }
                    let img = image::open(p).ok()?;
                    Some(MultiHash::compute(&img))
                })
                .collect();

            if let Some(c) = cache.as_mut() {
                for (p, h) in remaining.iter().zip(hashes.iter()) {
                    if let Some(h) = h {
                        c.set_hashes(&p.to_string_lossy(), mtime_of(p), h);
                    }
                }
            }

            for indices in cluster_by_hash(&hashes, config.phash_threshold) {
                let items: Vec<PathBuf> = indices.iter().map(|&i| remaining[i].clone()).collect();
                // 相似度相对组内第一张（锚点）计算
                let anchor_hash = hashes[indices[0]].as_ref();
                let similarities: Vec<Option<f64>> = indices
                    .iter()
                    .map(|&i| match (anchor_hash, hashes[i].as_ref()) {
                        (Some(a), Some(b)) => Some(a.similarity(b)),
                        _ => None,
                    })
                    .collect();
                let group_id = format!("phash_{}", groups.len());
                groups.push(build_group_with_similarity(
                    &items,
                    &group_id,
                    "phash",
                    &families,
                    &similarities,
                ));
            }
        }
    }

    // ---- 阶段三：语义嵌入 ----
    //
    // 只处理前两阶段都没归组的落单项 —— 顺序瀑布，和 Python 的
    // `CompositeDeduplicator.group_all` 一致。已经成组的照片不必再算嵌入。
    if config.use_embedding {
        let remaining: Vec<PathBuf> = candidates
            .iter()
            .filter(|p| !consumed.contains(&p.to_string_lossy().to_string()))
            .cloned()
            .collect();

        // 少于两张聚不出组，不必加载模型（CLIP 那个 351MB 别白下）
        if remaining.len() > 1 {
            let configured = config.embedding_model_path.as_deref().map(Path::new);
            let backend = match embedding::Backend::load_with_path(config.embedding_model, configured) {
                Ok(b) => Some(b),
                Err(e) => {
                    // 模型加载不了不该让整次去重失败 —— 前两个阶段的结果照常返回。
                    tracing::warn!("嵌入模型加载失败，跳过嵌入阶段: {}", e);
                    None
                }
            };

            if let Some(backend) = backend {
                let store = embedding::EmbeddingStore::under(&cache_dir, config.embedding_model);

                // 特征提取要解码大图 + 跑 ONNX 推理，是整条管线最慢的一步。
                // 解码能并行（rayon），推理本身被 mixpipe 内部的锁串行化了，
                // 但那部分只占小头。
                let embeddings: Vec<Option<Vec<f32>>> = remaining
                    .par_iter()
                    .map(|p| {
                        let path_str = p.to_string_lossy().to_string();
                        let mtime = mtime_of(p);
                        if config.use_cache {
                            if let Some(e) = store.get(&path_str, mtime) {
                                return Some(e);
                            }
                        }
                        let e = embedding::extract_image(p, &backend).ok();
                        if let (Some(e), true) = (&e, config.use_cache) {
                            let _ = store.set(&path_str, mtime, e);
                        }
                        e
                    })
                    .collect();

                // 解码失败 / 推理失败的直接剔除，剩下的才参与聚类
                let valid: Vec<usize> = embeddings
                    .iter()
                    .enumerate()
                    .filter_map(|(i, e)| e.as_ref().map(|_| i))
                    .collect();
                let vecs: Vec<Vec<f32>> = valid.iter().map(|&i| embeddings[i].clone().unwrap()).collect();

                for group in embedding::cluster_by_embedding(&vecs, config.embedding_threshold) {
                    let items: Vec<PathBuf> = group
                        .iter()
                        .map(|&i| remaining[valid[i]].clone())
                        .collect();
                    let sims: Vec<Option<f64>> = embedding::similarities_to_anchor(&vecs, &group)
                        .into_iter()
                        .map(|s| Some(s as f64))
                        .collect();
                    let group_id = format!("embedding_{}", groups.len());
                    groups.push(build_group_with_similarity(
                        &items,
                        &group_id,
                        "embedding",
                        &families,
                        &sims,
                    ));
                }
            }
        }
    }

    if let Some(c) = cache.as_mut() {
        c.flush();
    }

    groups
}

/// 贪心锚点聚类（与 EXIF 阶段同一套语义）。
fn cluster_by_hash(hashes: &[Option<MultiHash>], threshold: u32) -> Vec<Vec<usize>> {
    let mut visited = vec![false; hashes.len()];
    let mut groups = Vec::new();

    for i in 0..hashes.len() {
        if visited[i] {
            continue;
        }
        let Some(anchor) = hashes[i].as_ref() else {
            continue; // 解码失败 → 丢弃
        };
        if anchor.is_empty() {
            continue;
        }
        visited[i] = true;
        let mut group = vec![i];

        for j in 0..hashes.len() {
            if visited[j] || j == i {
                continue;
            }
            let Some(other) = hashes[j].as_ref() else {
                continue;
            };
            if anchor.is_similar(other, threshold) {
                group.push(j);
                visited[j] = true;
            }
        }

        if group.len() > 1 {
            groups.push(group);
        }
    }
    groups
}

fn build_group(
    items: &[PathBuf],
    group_id: &str,
    stage: &str,
    families: &std::collections::HashMap<FamilyKey, Vec<PathBuf>>,
    similarity: Option<f64>,
) -> DedupGroup {
    let similarities = vec![similarity; items.len()];
    build_group_with_similarity(items, group_id, stage, families, &similarities)
}

fn build_group_with_similarity(
    items: &[PathBuf],
    group_id: &str,
    stage: &str,
    families: &std::collections::HashMap<FamilyKey, Vec<PathBuf>>,
    similarities: &[Option<f64>],
) -> DedupGroup {
    let dedup_items: Vec<DedupItem> = items
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let path_str = p.to_string_lossy().to_string();
            DedupItem {
                file_name: p
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default(),
                thumbnail_url: Some(format!("/api/thumbnails?path={}", encode_uri(&path_str))),
                file_size: std::fs::metadata(p).map(|m| m.len()).unwrap_or(0),
                similarity: similarities.get(i).and_then(|s| *s).unwrap_or(0.0),
                siblings: siblings_of(p, families),
                metadata: std::collections::HashMap::new(),
                path: path_str,
            }
        })
        .collect();

    DedupGroup {
        group_id: group_id.to_string(),
        representative: dedup_items.first().map(|x| x.path.clone()),
        items: dedup_items,
        stage: stage.to_string(),
    }
}

fn encode_uri(input: &str) -> String {
    let mut result = String::new();
    for c in input.chars() {
        match c {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | '~' => result.push(c),
            _ => {
                for byte in c.to_string().as_bytes() {
                    result.push_str(&format!("%{:02X}", byte));
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn config_defaults_match_python() {
        let c = DedupConfig::default();
        assert!(c.use_exif);
        assert!(c.use_phash);
        assert_eq!(c.exif_time_window, 5);
        assert_eq!(c.phash_threshold, 5);
    }

    #[test]
    fn cluster_by_hash_groups_similar_only() {
        let a = MultiHash {
            phash: Some(hash::ImageHash(0)),
            ahash: Some(hash::ImageHash(0)),
            dhash: Some(hash::ImageHash(0)),
        };
        let b = MultiHash {
            phash: Some(hash::ImageHash(0b11)),
            ahash: Some(hash::ImageHash(0b11)),
            dhash: Some(hash::ImageHash(0b11)),
        };
        let c = MultiHash {
            phash: Some(hash::ImageHash(u64::MAX)),
            ahash: Some(hash::ImageHash(u64::MAX)),
            dhash: Some(hash::ImageHash(u64::MAX)),
        };
        let hashes = vec![Some(a), Some(b), Some(c)];
        let groups = cluster_by_hash(&hashes, 5);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0], vec![0, 1], "完全不同的 c 应落单");
    }

    #[test]
    fn cluster_by_hash_drops_undecodable() {
        let a = MultiHash {
            phash: Some(hash::ImageHash(0)),
            ahash: Some(hash::ImageHash(0)),
            dhash: Some(hash::ImageHash(0)),
        };
        let hashes = vec![Some(a.clone()), None, Some(a)];
        let groups = cluster_by_hash(&hashes, 5);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0], vec![0, 2], "None 应被跳过");
    }

    #[test]
    fn empty_input_yields_no_groups() {
        assert!(run_pipeline(&[], &DedupConfig::default()).is_empty());
    }

    #[test]
    fn raw_only_input_yields_no_groups() {
        // 只有 RAW 的目录：建族没问题，但没有可解码的图片 → 无组
        let paths = vec![PathBuf::from("D:/photos/a.CR3")];
        assert!(run_pipeline(&paths, &DedupConfig::default()).is_empty());
    }

    #[test]
    fn common_ancestor_of_siblings_is_parent() {
        let paths = vec![
            PathBuf::from("G:/合肥/102EOSR7/a.JPG"),
            PathBuf::from("G:/合肥/103EOSR7/b.JPG"),
        ];
        let base = common_ancestor(&paths).expect("应有公共祖先");
        assert_eq!(base, PathBuf::from("G:/合肥"));
    }

    #[test]
    fn common_ancestor_of_same_dir_is_that_dir() {
        let paths = vec![
            PathBuf::from("G:/合肥/a.JPG"),
            PathBuf::from("G:/合肥/b.JPG"),
        ];
        let base = common_ancestor(&paths).expect("应有公共祖先");
        assert_eq!(base, PathBuf::from("G:/合肥"));
    }

    #[test]
    fn common_ancestor_of_empty_is_none() {
        assert!(common_ancestor(&[]).is_none());
    }

    #[test]
    fn common_ancestor_across_drives_falls_back() {
        let paths = vec![
            PathBuf::from("C:/a/x.JPG"),
            PathBuf::from("D:/b/y.JPG"),
        ];
        // 跨盘没有公共祖先，退回第一个路径的父目录（不能是 "C:" 这种盘符相对路径）
        let base = common_ancestor(&paths).expect("应退回第一个路径的父目录");
        assert_eq!(base, PathBuf::from("C:/a"));
    }

    #[test]
    fn config_reads_embedding_stage() {
        let mut settings = crate::models::AppSettings::default();
        // 默认是关的
        let config = config_from_settings(&settings);
        assert!(!config.use_embedding);
        assert_eq!(config.embedding_model, EmbeddingModel::MobileNet);

        for stage in settings.dedup_stages.iter_mut() {
            if stage.type_field == "embedding" {
                stage.enabled = true;
                stage.params = serde_json::json!({"model": "clip", "threshold": 0.91});
            }
        }
        let config = config_from_settings(&settings);
        assert!(config.use_embedding);
        assert_eq!(config.embedding_model, EmbeddingModel::Clip);
        assert!((config.embedding_threshold - 0.91).abs() < 1e-6);
    }

    #[test]
    fn config_ignores_unknown_embedding_model() {
        let mut settings = crate::models::AppSettings::default();
        for stage in settings.dedup_stages.iter_mut() {
            if stage.type_field == "embedding" {
                stage.enabled = true;
                stage.params = serde_json::json!({"model": "resnet50"});
            }
        }
        // 认不出来的模型 id 不该悄悄换成别的模型，保留默认档
        let config = config_from_settings(&settings);
        assert_eq!(config.embedding_model, EmbeddingModel::MobileNet);
    }

    #[test]
    fn config_reads_model_path_for_selected_model() {
        let mut settings = crate::models::AppSettings::default();
        settings.embedding_model_paths.insert(
            "mobilenet".to_string(),
            "D:/models/mobilenetv3_embed.onnx".to_string(),
        );
        settings.embedding_model_paths.insert(
            "clip".to_string(),
            "D:/models/clip.onnx".to_string(),
        );

        // 默认档是 mobilenet → 取 mobilenet 的那条
        let config = config_from_settings(&settings);
        assert_eq!(
            config.embedding_model_path.as_deref(),
            Some("D:/models/mobilenetv3_embed.onnx")
        );

        // 换成 clip → 取 clip 的那条
        for stage in settings.dedup_stages.iter_mut() {
            if stage.type_field == "embedding" {
                stage.params = serde_json::json!({"model": "clip"});
            }
        }
        let config = config_from_settings(&settings);
        assert_eq!(
            config.embedding_model_path.as_deref(),
            Some("D:/models/clip.onnx")
        );
    }

    #[test]
    fn config_ignores_blank_model_path() {
        let mut settings = crate::models::AppSettings::default();
        settings
            .embedding_model_paths
            .insert("mobilenet".to_string(), "   ".to_string());
        let config = config_from_settings(&settings);
        assert_eq!(config.embedding_model_path, None);
    }

    #[test]
    fn default_settings_threshold_matches_model_default() {
        // 这两处一旦漂移，「没有 settings.json 时按什么跑」就会变 ——
        // 曾经 AppSettings::default() 写 0.80、模型默认档是 0.90，
        // 结果同一批照片聚出来的组数完全不同。
        let settings = crate::models::AppSettings::default();
        let config = config_from_settings(&settings);
        assert_eq!(
            config.embedding_threshold,
            EmbeddingModel::MobileNet.default_threshold(),
            "AppSettings 默认阈值必须和模型的默认档一致"
        );
    }
}
