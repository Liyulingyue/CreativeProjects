//! 文件族：同一张照片的不同格式（JPG + RAW）。
//!
//! 移植自 `app/routers/dedup.py` 的 `_build_file_families`，
//! 但**修掉了两个 Python 侧的 bug**：
//!
//! 1. `_get_stem` 只取 `path.stem`，不含目录 —— 于是不同目录下同名的文件
//!    会被当成同一张照片的两种格式。这批照片（相机编号重置过）因此
//!    跨目录大量串族。
//!    这里用 `(父目录, 主干)` 作键。
//! 2. `_get_all_siblings` 返回的文件**包含自身**，而前端显示的是
//!    `siblings.length + 1`，于是「同照片 N 个格式」会多算 1。
//!    这里排除自身。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// 判断扩展名是否是可参与去重的图片。
pub fn is_image_ext(ext: &str) -> bool {
    matches!(
        ext.to_lowercase().as_str(),
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tiff"
    )
}

/// 判断扩展名是否是 RAW 原始格式。
///
/// RAW 不参与哈希计算（`image` crate 解不了），但要算进文件族，
/// 这样界面上才能显示「同照片 2 个格式」。
pub fn is_raw_ext(ext: &str) -> bool {
    matches!(
        ext.to_lowercase().as_str(),
        "cr2" | "cr3" | "arw" | "dng" | "nef" | "orf" | "rw2" | "pef" | "srw" | "raf" | "3fr"
    )
}

/// 文件族的键：父目录 + 文件名主干。
///
/// 必须带目录 —— 否则 `102EOSR7/635A0012.JPG` 和 `103EOSR7/635A0012.JPG`
/// 会被当成同一张照片的两种格式。
pub type FamilyKey = (PathBuf, String);

pub fn family_key(path: &Path) -> Option<FamilyKey> {
    let parent = path.parent()?.to_path_buf();
    let stem = path.file_stem()?.to_string_lossy().to_string();
    Some((parent, stem))
}

/// 排序规则：JPG 优先，其次按扩展名字典序。
///
/// 对齐 `_build_file_families` 的
/// `sort(key=lambda x: (0 if x.suffix.lower() == ".jpg" else 1, x.suffix.lower()))`。
fn member_order(path: &Path) -> (u8, String) {
    let ext = path
        .extension()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let rank = if ext == "jpg" { 0 } else { 1 };
    (rank, ext)
}

/// 构建文件族。
///
/// 返回 `键 -> 成员列表`，每个成员列表已按 `member_order` 排序，
/// 所以 `members[0]` 是该族的代表（优先 JPG）。
pub fn build_families(paths: &[PathBuf]) -> HashMap<FamilyKey, Vec<PathBuf>> {
    let mut families: HashMap<FamilyKey, Vec<PathBuf>> = HashMap::new();
    for p in paths {
        if let Some(key) = family_key(p) {
            families.entry(key).or_default().push(p.clone());
        }
    }
    for members in families.values_mut() {
        members.sort_by_key(|p| member_order(p));
    }
    families
}

/// 某个文件在同一族里的其他成员（**不含自身**）。
pub fn siblings_of(path: &Path, families: &HashMap<FamilyKey, Vec<PathBuf>>) -> Vec<String> {
    let Some(key) = family_key(path) else {
        return Vec::new();
    };
    families
        .get(&key)
        .map(|members| {
            members
                .iter()
                .filter(|m| m.as_path() != path)
                .map(|m| m.to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// 每个族的代表路径（参与哈希和聚类的就是它）。
///
/// 对齐 `_families_to_paths`：`[family[0] for family in families.values()]`。
pub fn representative_paths(families: &HashMap<FamilyKey, Vec<PathBuf>>) -> Vec<PathBuf> {
    let mut reps: Vec<PathBuf> = families
        .values()
        .filter_map(|members| members.first().cloned())
        .collect();
    // HashMap 迭代顺序不稳定，排序保证结果可复现
    reps.sort();
    reps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn family_key_includes_parent_directory() {
        let a = family_key(Path::new("D:/photos/102EOSR7/635A0012.JPG")).unwrap();
        let b = family_key(Path::new("D:/photos/103EOSR7/635A0012.JPG")).unwrap();
        assert_ne!(a, b, "不同目录的同名文件不能算同一族");
    }

    #[test]
    fn same_directory_same_stem_is_one_family() {
        let paths = vec![
            p("D:/photos/635A0012.CR3"),
            p("D:/photos/635A0012.JPG"),
        ];
        let families = build_families(&paths);
        assert_eq!(families.len(), 1, "同目录同主干应归为一族");
    }

    #[test]
    fn jpg_comes_first_in_family() {
        let paths = vec![
            p("D:/photos/635A0012.CR3"),
            p("D:/photos/635A0012.JPG"),
        ];
        let families = build_families(&paths);
        let members = families.values().next().unwrap();
        assert_eq!(
            members[0].extension().unwrap().to_string_lossy().to_lowercase(),
            "jpg",
            "JPG 应排在前面，作为族的代表"
        );
    }

    #[test]
    fn siblings_exclude_self() {
        let paths = vec![
            p("D:/photos/635A0012.JPG"),
            p("D:/photos/635A0012.CR3"),
        ];
        let families = build_families(&paths);
        let sib = siblings_of(&p("D:/photos/635A0012.JPG"), &families);
        assert_eq!(sib.len(), 1, "应只返回另一个成员，不含自身");
        assert!(sib[0].ends_with(".CR3"));
    }

    #[test]
    fn cross_directory_same_name_are_separate_families() {
        // 这批照片的真实情况：相机编号重置过，跨目录大量重名
        let paths = vec![
            p("G:/合肥/102EOSR7/635A0012.JPG"),
            p("G:/合肥/103EOSR7/635A0012.JPG"),
        ];
        let families = build_families(&paths);
        assert_eq!(families.len(), 2, "跨目录同名必须是两个独立的族");
    }

    #[test]
    fn representative_is_first_member() {
        let paths = vec![
            p("D:/photos/a.CR3"),
            p("D:/photos/a.JPG"),
            p("D:/photos/b.JPG"),
        ];
        let families = build_families(&paths);
        let reps = representative_paths(&families);
        assert_eq!(reps.len(), 2);
        assert!(reps.iter().any(|r| r.ends_with("a.JPG")));
        assert!(reps.iter().any(|r| r.ends_with("b.JPG")));
    }

    #[test]
    fn raw_and_image_extensions_are_recognized() {
        assert!(is_image_ext("JPG"));
        assert!(is_image_ext("png"));
        assert!(!is_image_ext("cr3"));
        assert!(is_raw_ext("CR3"));
        assert!(is_raw_ext("dng"));
        assert!(!is_raw_ext("jpg"));
    }
}
