//! EXIF 提取与时间聚类。
//!
//! 移植自 Python 侧 `src/dedup/exif_group.py` 的 `SequentialGrouper`：
//!
//! - 只读 `DateTimeOriginal` (0x9003)，**不读** `DateTime` (0x0132)
//! - 读 `Make` (0x010F) 和 `Model` (0x0110)
//! - 分组条件：同品牌 + 同型号 + `|Δt| <= time_window`（默认 5 秒）
//! - 聚类是**贪心锚点**：以输入顺序里第一个未访问的项为锚，
//!   把所有与**锚点**满足条件的项收进同一组。没有传递性，
//!   也不是「排序后按间隔切分」。
//! - 提取失败的项**直接丢弃**，不会作为单元素组返回。

use std::path::Path;

use chrono::NaiveDateTime;

/// 一张图的 EXIF 特征。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExifFeature {
    pub datetime: Option<NaiveDateTime>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
}

impl ExifFeature {
    /// 是否可用于分组（必须有拍摄时间）。
    pub fn is_usable(&self) -> bool {
        self.datetime.is_some()
    }

    /// 两个特征是否应分到同一组。
    ///
    /// 对齐 `SequentialGrouper.should_group`（`same_camera_only = true`）。
    pub fn should_group(&self, other: &Self, window_secs: i64) -> bool {
        let (Some(a), Some(b)) = (self.datetime, other.datetime) else {
            return false;
        };
        if self.camera_make != other.camera_make {
            return false;
        }
        if self.camera_model != other.camera_model {
            return false;
        }
        let delta = (a - b).num_seconds().abs();
        delta <= window_secs
    }
}

/// 解析 EXIF 的时间格式 `%Y:%m:%d %H:%M:%S`。
///
/// Python 侧用 `datetime.strptime` 且不做 trim，遇到尾部空白或 NUL 会整体失败。
/// 这里刻意更宽容：去掉尾部空白/NUL 后再解析 —— 相机写出的值偶尔带这些。
pub fn parse_exif_datetime(raw: &str) -> Option<NaiveDateTime> {
    let trimmed = raw.trim_matches(|c: char| c.is_whitespace() || c == '\0');
    if trimmed.is_empty() {
        return None;
    }
    NaiveDateTime::parse_from_str(trimmed, "%Y:%m:%d %H:%M:%S").ok()
}

/// 解析缓存里存的 ISO 时间（`2024-05-01T12:00:00`）。
///
/// 缓存写入时用的是 ISO 格式（对齐 Python 的 `datetime.isoformat()`），
/// 和原始 EXIF 的 `%Y:%m:%d %H:%M:%S` 是两套格式，读取时要分开解析。
pub fn parse_iso_datetime(raw: &str) -> Option<NaiveDateTime> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S"))
        .ok()
}

/// 从文件读 EXIF。
///
/// 只有 JPEG / PNG / WebP 等带 EXIF 的格式才有结果；读不到返回 `None`
/// （对应 Python 侧 `_getexif()` 返回空）。
pub fn extract(path: &Path) -> Option<ExifFeature> {
    let file = std::fs::File::open(path).ok()?;
    let mut reader = std::io::BufReader::new(file);
    let exif = exif::Reader::new().read_from_container(&mut reader).ok()?;

    let ascii_of = |tag: exif::Tag| -> Option<String> {
        exif.get_field(tag, exif::In::PRIMARY)
            .and_then(|f| match &f.value {
                exif::Value::Ascii(vecs) => vecs
                    .first()
                    .and_then(|v| std::str::from_utf8(v).ok())
                    .map(|s| s.to_string()),
                _ => None,
            })
            .map(|s| s.trim_matches(|c: char| c.is_whitespace() || c == '\0').to_string())
            .filter(|s| !s.is_empty())
    };

    let datetime = ascii_of(exif::Tag::DateTimeOriginal).and_then(|s| parse_exif_datetime(&s));

    Some(ExifFeature {
        datetime,
        camera_make: ascii_of(exif::Tag::Make),
        camera_model: ascii_of(exif::Tag::Model),
    })
}

/// 贪心锚点聚类。
///
/// 返回的每个内层 `Vec<usize>` 是一组（索引指向传入的 `features`）。
/// 只返回长度 > 1 的组 —— 单元素组在管线里会流转到下一阶段。
///
/// **结果依赖输入顺序**：锚点是第一个未访问的项，所有比较都只针对锚点，
/// 不会因为「新加入的成员」而扩大范围。
pub fn cluster(features: &[Option<ExifFeature>], window_secs: i64) -> Vec<Vec<usize>> {
    let mut visited = vec![false; features.len()];
    let mut groups: Vec<Vec<usize>> = Vec::new();

    for i in 0..features.len() {
        if visited[i] {
            continue;
        }
        let Some(anchor) = features[i].as_ref() else {
            continue; // 提取失败 → 直接丢弃
        };
        if !anchor.is_usable() {
            continue;
        }
        visited[i] = true;
        let mut group = vec![i];

        for j in 0..features.len() {
            if visited[j] || j == i {
                continue;
            }
            let Some(other) = features[j].as_ref() else {
                continue;
            };
            if anchor.should_group(other, window_secs) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(s: &str) -> NaiveDateTime {
        parse_exif_datetime(s).expect("测试时间应可解析")
    }

    fn feat(time: &str, make: &str, model: &str) -> Option<ExifFeature> {
        Some(ExifFeature {
            datetime: Some(dt(time)),
            camera_make: Some(make.to_string()),
            camera_model: Some(model.to_string()),
        })
    }

    #[test]
    fn parses_standard_exif_datetime() {
        assert_eq!(
            parse_exif_datetime("2024:05:01 12:30:45"),
            Some(dt("2024:05:01 12:30:45"))
        );
    }

    #[test]
    fn parses_datetime_with_trailing_junk() {
        // 相机偶尔在尾部留空白或 NUL
        assert_eq!(
            parse_exif_datetime("2024:05:01 12:30:45\0 "),
            Some(dt("2024:05:01 12:30:45"))
        );
    }

    #[test]
    fn rejects_malformed_datetime() {
        assert_eq!(parse_exif_datetime("not a date"), None);
        assert_eq!(parse_exif_datetime(""), None);
        assert_eq!(parse_exif_datetime("2024-05-01 12:30:45"), None);
    }

    #[test]
    fn groups_within_window_same_camera() {
        let a = feat("2024:05:01 12:00:00", "Canon", "R7").unwrap();
        let b = feat("2024:05:01 12:00:05", "Canon", "R7").unwrap();
        assert!(a.should_group(&b, 5), "5 秒内同机应成组");
    }

    #[test]
    fn window_boundary_is_inclusive() {
        let a = feat("2024:05:01 12:00:00", "Canon", "R7").unwrap();
        let b = feat("2024:05:01 12:00:05", "Canon", "R7").unwrap();
        let c = feat("2024:05:01 12:00:06", "Canon", "R7").unwrap();
        assert!(a.should_group(&b, 5), "恰好 5 秒应成组（<=）");
        assert!(!a.should_group(&c, 5), "6 秒不应成组");
    }

    #[test]
    fn different_camera_is_not_grouped() {
        let a = feat("2024:05:01 12:00:00", "Canon", "R7").unwrap();
        let b = feat("2024:05:01 12:00:01", "Sony", "A7").unwrap();
        assert!(!a.should_group(&b, 5), "不同相机不应成组");
    }

    #[test]
    fn missing_datetime_is_not_grouped() {
        let a = feat("2024:05:01 12:00:00", "Canon", "R7").unwrap();
        let b = ExifFeature {
            datetime: None,
            camera_make: Some("Canon".into()),
            camera_model: Some("R7".into()),
        };
        assert!(!a.should_group(&b, 5));
    }

    #[test]
    fn cluster_is_greedy_anchor_not_sliding_window() {
        // 0s / 4s / 8s，窗口 5s：
        // 锚点是 0s → 收进 4s；8s 与 0s 差 8s，不进组。
        // 8s 虽然与 4s 只差 4s，但因为比较只针对锚点，所以落单。
        let features = vec![
            feat("2024:05:01 12:00:00", "Canon", "R7"),
            feat("2024:05:01 12:00:04", "Canon", "R7"),
            feat("2024:05:01 12:00:08", "Canon", "R7"),
        ];
        let groups = cluster(&features, 5);
        assert_eq!(groups.len(), 1, "应只有一组");
        assert_eq!(groups[0], vec![0, 1], "8s 那一项落单，不进组");
    }

    #[test]
    fn cluster_drops_items_without_exif() {
        let features = vec![
            feat("2024:05:01 12:00:00", "Canon", "R7"),
            None, // 读不到 EXIF
            feat("2024:05:01 12:00:02", "Canon", "R7"),
        ];
        let groups = cluster(&features, 5);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0], vec![0, 2], "无 EXIF 的项被跳过");
    }

    #[test]
    fn cluster_omits_singletons() {
        // 两张图相隔很远 → 各自落单，不应产生组
        let features = vec![
            feat("2024:05:01 12:00:00", "Canon", "R7"),
            feat("2024:05:01 13:00:00", "Canon", "R7"),
        ];
        assert!(cluster(&features, 5).is_empty());
    }

    #[test]
    fn cluster_result_depends_on_input_order() {
        // 同样的三张图，顺序不同 → 锚点不同 → 分组结果不同
        let a = feat("2024:05:01 12:00:00", "Canon", "R7");
        let b = feat("2024:05:01 12:00:04", "Canon", "R7");
        let c = feat("2024:05:01 12:00:08", "Canon", "R7");

        let forward = cluster(&[a.clone(), b.clone(), c.clone()], 5);
        assert_eq!(forward, vec![vec![0, 1]]);

        let reversed = cluster(&[c, b, a], 5);
        // 锚点变成 8s → 收进 4s；0s 与 8s 差 8s 落单
        assert_eq!(reversed, vec![vec![0, 1]]);
    }
}
