//! 语义嵌入：MobileNetV3 / CLIP 特征 + 余弦相似度聚类。
//!
//! 感知哈希（`super::hash`）只能抓「像素级近似」：同一张图重新编码、
//! 轻微裁剪、调色之后，Hamming 距离可能就超过阈值了。语义嵌入抓的是
//! 「画面内容像不像」—— 换了机位、换了光线，只要是同一个场景，
//! CLIP 特征就靠得很近。
//!
//! 模型由 [mixpipe](https://crates.io/crates/mixpipe) 提供：
//!
//! | 模型 id | 底层模型 | 维度 | 模型文件大小 |
//! |---|---|---|---|
//! | `mobilenet`（默认档） | MobileNetV3 倒数第二层特征 | 576 | 3.7 MB |
//! | `clip`（大模型档） | CLIP ViT-B/32 视觉编码器 + 投影 | 512 | 351 MB |
//!
//! 模型文件由 mixpipe 的 `model_hub` 负责下载，缓存在
//! `%LOCALAPPDATA%\mixpipe\models\`（`dirs::data_local_dir()`）。
//! 首次使用会联网下载 —— CLIP 那个 351MB 可能要等一会儿，
//! 调用方要在下载期间给用户一点反馈，别让人以为卡死了。
//!
//! ## 与 Python 侧的差异
//!
//! Python 的 `src/dedup/embedding.py` 用 torch + `transformers` 的
//! `CLIPProcessor` 预处理：**短边缩放到 224 + 中心裁剪**（bicubic）。
//! mixpipe 的 `preprocess` 是**直接把整张图 squash 到 224×224**（最近邻）。
//!
//! 两者算出来的嵌入值**对不上**，所以：
//!
//! - Rust 侧的嵌入缓存和 Python 侧的**不能混用**（混了会算出错的相似度）
//! - 跨实现只能比「分组结构」，不能比数值
//!
//! 聚类算法倒是刻意对齐了：Python 用
//! `scipy.cluster.hierarchy.linkage(method="average")` +
//! `fcluster(criterion="distance", t=1-threshold)`，
//! 这里用同样的 average linkage（UPGMA）+ 同样的阈值切断。

use std::path::{Path, PathBuf};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::cache::path_key;

// ------------------------------------------------------------------ 模型

/// 支持的嵌入模型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbeddingModel {
    /// MobileNetV3 倒数第二层特征（576 维，ImageNet 归一化）。
    ///
    /// 模型只有 3.7MB，推理快，是默认档。
    MobileNet,
    /// CLIP ViT-B/32 视觉编码器 + 投影（512 维，CLIP 归一化）。
    ///
    /// 对标 MediaPipe 的 Image Embedder，语义判别力更强，
    /// 但模型 351MB，是可选的大模型档。
    Clip,
}

impl EmbeddingModel {
    /// 设置里用的模型 id。
    pub fn id(&self) -> &'static str {
        match self {
            EmbeddingModel::MobileNet => "mobilenet",
            EmbeddingModel::Clip => "clip",
        }
    }

    /// 解析模型 id。认不出来返回 `None`（调用方决定怎么兜底）。
    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "mobilenet" | "mobilenetv3" | "embedder" => Some(EmbeddingModel::MobileNet),
            "clip" | "clip_vit_b32" | "clipvitb32" | "clip_vit_b_32" => Some(EmbeddingModel::Clip),
            _ => None,
        }
    }

    /// 特征维度。
    pub fn dim(&self) -> usize {
        match self {
            EmbeddingModel::MobileNet => 576,
            EmbeddingModel::Clip => 512,
        }
    }

    /// 默认相似度阈值。
    ///
    /// 两个模型的余弦相似度基线不一样，不能共用一个阈值。
    /// 在 G:\合肥 这批 86 张（3655 个两两组合）实测：
    ///
    /// | 模型 | 无关照片均值 | 中位 | p90 | p99 | 默认阈值 | 过线比例 |
    /// |---|---|---|---|---|---|---|
    /// | MobileNetV3 | 0.455 | 0.428 | 0.677 | 0.858 | **0.90** | 0.33% |
    /// | CLIP ViT-B/32 | 0.602 | 0.573 | 0.795 | 0.920 | **0.93** | 0.68% |
    ///
    /// MobileNetV3 用 0.90 而不是更松的 0.80：0.80 会让 3.34% 的照片对
    /// 都被判成「相似」，那基本等于没筛（这批照片是同一次拍摄，
    /// 色彩/构图本来就接近）。
    ///
    /// CLIP 的基线高，所以阈值也要跟着高。0.93 抓到的都是真正接近的
    /// 重复；同一棵树的**不同取景**只有 0.919，落在阈值之下 ——
    /// 那两张构图差很多，删掉一张会丢信息，不该算重复。
    ///
    /// 要更高召回（宁可多列出来让人看）就把设置里的阈值调低。
    pub fn default_threshold(&self) -> f32 {
        match self {
            EmbeddingModel::MobileNet => 0.90,
            EmbeddingModel::Clip => 0.93,
        }
    }

    /// 人类可读的名字（设置页下拉框用）。
    pub fn display_name(&self) -> &'static str {
        match self {
            EmbeddingModel::MobileNet => "MobileNetV3（小模型，3.7MB）",
            EmbeddingModel::Clip => "CLIP ViT-B/32（大模型，351MB）",
        }
    }

    /// 模型文件的标准文件名（和 mixpipe 的 `PretrainedModel::filename()` 一致）。
    pub fn filename(&self) -> &'static str {
        match self {
            EmbeddingModel::MobileNet => "mobilenetv3_embed.onnx",
            EmbeddingModel::Clip => "clip_vit_b32_embed.onnx",
        }
    }

    /// 对应的 mixpipe 预训练模型（下载、加载都用它）。
    pub fn pretrained(&self) -> mixpipe::PretrainedModel {
        match self {
            EmbeddingModel::MobileNet => mixpipe::PretrainedModel::MobileNetV3Embed,
            EmbeddingModel::Clip => mixpipe::PretrainedModel::ClipViTB32Embed,
        }
    }

    /// 把用户配的路径解析成实际要加载的模型文件。
    ///
    /// 配的是**目录** → 取 `<目录>/<标准文件名>`；
    /// 配的是**文件** → 直接用它。
    ///
    /// 解析不出来（路径不存在、或者目录里没有那个文件）返回 `None`，
    /// 调用方退回默认行为（mixpipe 缓存目录 / 自动下载）。
    pub fn resolve_file(&self, configured: Option<&Path>) -> Option<PathBuf> {
        let configured = configured?;
        if configured.is_dir() {
            let file = configured.join(self.filename());
            if file.is_file() {
                Some(file)
            } else {
                None
            }
        } else if configured.is_file() {
            Some(configured.to_path_buf())
        } else {
            None
        }
    }
}

/// 推理后端。
///
/// mixpipe 的两个嵌入器是两个不同的类型（`Embedder` / `ClipEmbedder`），
/// 但方法签名一样，这里包一层统一入口。
pub enum Backend {
    MobileNet(mixpipe::Embedder),
    Clip(mixpipe::ClipEmbedder),
}

impl Backend {
    /// 加载模型。模型文件缺失时会先从 ModelScope 下载。
    ///
    /// CLIP 那个 351MB 可能要下几分钟 —— 调用方应该在调用前
    /// 先把任务状态刷成「下载模型中…」。
    pub fn load(model: EmbeddingModel) -> Result<Self, String> {
        match model {
            EmbeddingModel::MobileNet => mixpipe::Embedder::from_pretrained(
                mixpipe::PretrainedModel::MobileNetV3Embed,
            )
            .map(Backend::MobileNet)
            .map_err(|e| format!("加载 MobileNetV3 嵌入模型失败: {}", e)),
            EmbeddingModel::Clip => mixpipe::ClipEmbedder::from_pretrained(
                mixpipe::PretrainedModel::ClipViTB32Embed,
            )
            .map(Backend::Clip)
            .map_err(|e| format!("加载 CLIP 嵌入模型失败: {}", e)),
        }
    }

    /// 优先用用户指定的模型文件，没有才走默认（缓存目录 / 自动下载）。
    ///
    /// `configured` 是设置里配的路径，可以是文件也可以是目录。
    pub fn load_with_path(
        model: EmbeddingModel,
        configured: Option<&Path>,
    ) -> Result<Self, String> {
        if let Some(file) = model.resolve_file(configured) {
            let loaded = match model {
                EmbeddingModel::MobileNet => mixpipe::Embedder::from_file(&file)
                    .map(Backend::MobileNet)
                    .map_err(|e| format!("加载 MobileNetV3 嵌入模型失败 ({}): {}", file.display(), e)),
                EmbeddingModel::Clip => mixpipe::ClipEmbedder::from_file(&file)
                    .map(Backend::Clip)
                    .map_err(|e| format!("加载 CLIP 嵌入模型失败 ({}): {}", file.display(), e)),
            };
            if loaded.is_ok() {
                return loaded;
            }
            // 配的文件加载不了（比如不是 onnx、或者损坏）——
            // 记一笔再退回默认，免得直接失败让人一头雾水。
            tracing::warn!("指定的模型文件加载失败，改用默认来源: {}", file.display());
        }
        Self::load(model)
    }

    /// 跑一次推理。
    ///
    /// `pixels` 是紧凑排列的 RGB8（`r,g,b,r,g,b,...`），
    /// 尺寸由 `width` / `height` 给出。预处理（缩到 224×224、归一化）
    /// 在 mixpipe 内部做。
    pub fn infer(&self, pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>, String> {
        match self {
            Backend::MobileNet(e) => e.infer(pixels, width, height).map_err(|e| e.to_string()),
            Backend::Clip(e) => e.infer(pixels, width, height).map_err(|e| e.to_string()),
        }
    }
}

/// 从图片文件提取嵌入特征。
pub fn extract_image(path: &Path, backend: &Backend) -> Result<Vec<f32>, String> {
    let img = image::open(path).map_err(|e| format!("无法打开图片 {}: {}", path.display(), e))?;
    // `into_rgb8` 在本来就是 RGB8 时不会复制那 96MB 的缓冲。
    let rgb = img.into_rgb8();
    let (w, h) = rgb.dimensions();
    backend.infer(rgb.as_raw(), w, h)
}

// ------------------------------------------------------------------ 相似度

/// 余弦相似度。
///
/// 长度不一致或有一个是零向量时返回 0（视作完全不相似）。
///
/// mixpipe 有同名函数，但那是 `models::embedder` 里的私有自由函数，
/// crate root 没导出；关联函数 `Embedder::cosine_similarity` 又绑死在
/// 具体类型上，两种模型没法共用，所以这里自己写一份。
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    // 用 f64 累加：几百项求和时 f32 的误差会明显影响 0.85 这种阈值的判定。
    let mut dot = 0.0f64;
    let mut na = 0.0f64;
    let mut nb = 0.0f64;
    for (x, y) in a.iter().zip(b) {
        dot += *x as f64 * *y as f64;
        na += *x as f64 * *x as f64;
        nb += *y as f64 * *y as f64;
    }
    if na <= 0.0 || nb <= 0.0 {
        return 0.0;
    }
    (dot / (na.sqrt() * nb.sqrt())) as f32
}

/// 把向量归一化到单位长度。零向量保持为零。
fn normalize(v: &[f32]) -> Vec<f32> {
    let mut norm = 0.0f64;
    for x in v {
        norm += *x as f64 * *x as f64;
    }
    if norm <= 0.0 {
        return v.to_vec();
    }
    let norm = norm.sqrt() as f32;
    v.iter().map(|x| x / norm).collect()
}

// ------------------------------------------------------------------ 缓存

/// 一条嵌入缓存。
///
/// 字段和 Python `src/dedup/cache.py` 的 `set_embedding` 完全一致，
/// 这样缓存页的展示逻辑（`handlers/dedup.rs`）能直接读。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddingEntry {
    pub model: String,
    pub file_path: String,
    pub mtime: f64,
    pub embedding: Vec<f32>,
}

/// 嵌入缓存：**一个特征一个文件**。
///
/// 目录布局 `<cache_dir>/embeddings/{key}_{model}.json`，
/// `key = sha256("{path}:{mtime}")[:16]`（和 Python 一致，用
/// `super::cache::path_key`）。
///
/// 之所以一个特征一个文件而不是一个大 JSON：几千张图的 512 维特征
/// 塞一个文件里，改一张就要重写整个文件；拆开之后只有新增/失效的那几张
/// 需要动，进程中断也不会写坏已有的缓存。
pub struct EmbeddingStore {
    dir: PathBuf,
    model: EmbeddingModel,
}

impl EmbeddingStore {
    /// 缓存根目录下的 `embeddings` 子目录。
    pub fn embeddings_dir(cache_dir: &Path) -> PathBuf {
        cache_dir.join("embeddings")
    }

    /// 直接持有 `embeddings` 目录。
    pub fn new(embeddings_dir: impl AsRef<Path>, model: EmbeddingModel) -> Self {
        Self {
            dir: embeddings_dir.as_ref().to_path_buf(),
            model,
        }
    }

    /// 在某个缓存根目录（`.photoanalyzer`）下开一个 store。
    pub fn under(cache_dir: &Path, model: EmbeddingModel) -> Self {
        Self::new(Self::embeddings_dir(cache_dir), model)
    }

    /// 某个特征对应的缓存文件路径。
    pub fn entry_path(&self, path: &str, mtime: f64) -> PathBuf {
        self.dir.join(format!(
            "{}_{}.json",
            path_key(&canonical(path), mtime),
            self.model.id()
        ))
    }

    /// 查缓存。
    pub fn get(&self, path: &str, mtime: f64) -> Option<Vec<f32>> {
        let content = std::fs::read_to_string(self.entry_path(path, mtime)).ok()?;
        let entry: EmbeddingEntry = serde_json::from_str(&content).ok()?;
        // 模型对不上说明是别的模型留下的缓存，不能用。
        if entry.model != self.model.id() {
            return None;
        }
        if entry.embedding.len() != self.model.dim() {
            return None;
        }
        Some(entry.embedding)
    }

    /// 写缓存。
    pub fn set(&self, path: &str, mtime: f64, embedding: &[f32]) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| format!("创建缓存目录失败: {}", e))?;
        let entry = EmbeddingEntry {
            model: self.model.id().to_string(),
            file_path: canonical(path),
            mtime,
            embedding: embedding.to_vec(),
        };
        // 紧凑 JSON：这文件可能有几千个，缩进会白白撑大一倍。
        let json = serde_json::to_string(&entry).map_err(|e| format!("序列化嵌入失败: {}", e))?;
        std::fs::write(self.entry_path(path, mtime), json)
            .map_err(|e| format!("写入嵌入缓存失败: {}", e))
    }

    /// 读出目录里全部条目。解析失败的直接跳过（不因为一个坏文件就整个索引不可用）。
    pub fn list(&self) -> Vec<EmbeddingEntry> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let Ok(content) = std::fs::read_to_string(&p) else {
                continue;
            };
            let Ok(entry) = serde_json::from_str::<EmbeddingEntry>(&content) else {
                continue;
            };
            if entry.model != self.model.id() {
                continue;
            }
            out.push(entry);
        }
        out
    }
}

// ------------------------------------------------------------------ 聚类

/// 压缩矩阵（condensed form）里 `(i, j)` 的下标，`i < j`。
///
/// 上三角按行压缩，第 i 行有 `n - 1 - i` 个元素。
fn condensed_index(n: usize, i: usize, j: usize) -> usize {
    let (i, j) = if i < j { (i, j) } else { (j, i) };
    i * (2 * n - i - 1) / 2 + (j - i - 1)
}

/// 余弦距离矩阵上的凝聚式聚类（average linkage / UPGMA）。
///
/// 对齐 Python：
/// ```python
/// linkage_matrix = linkage(pdist(embeddings), method="average")
/// labels = fcluster(linkage_matrix, t=1-threshold, criterion="distance")
/// ```
///
/// 语义：相似度 >= `similarity_threshold` 的归到一组，
/// 组内用**平均连接**（不是单连接也不是全连接）——
/// 单连接会把「A 像 B、B 像 C 但 A 不像 C」串成一长串，
/// 全连接又太严，中间那张会被踢出去。
///
/// 实现细节：
/// - 距离用 `1 - 余弦相似度`，值域 `[0, 2]`。
/// - 合并两个簇时用 Lance-Williams 更新：
///   `d(X∪Y, Z) = (|X|·d(X,Z) + |Y|·d(Y,Z)) / (|X|+|Y|)`。
/// - 合并后的簇**继承其中一个成员在矩阵里的槽位**，另一个槽位作废，
///   所以矩阵大小始终是 n(n-1)/2，不用随合并膨胀。
/// - 找到的最近一对距离超过 `1 - threshold` 就停。
///   （scipy 是先建完整树再按高度切；UPGMA 允许出现「逆序」，
///   即后合并的高度反而更低，极少数情况下两者会有细微差异。）
///
/// 返回值是分组下标，每组至少两个元素。
pub fn cluster_by_embedding(
    embeddings: &[Vec<f32>],
    similarity_threshold: f32,
) -> Vec<Vec<usize>> {
    let n = embeddings.len();
    if n < 2 {
        return Vec::new();
    }

    // 先归一化，之后内积就是余弦相似度，省得每次都重算模长。
    let unit: Vec<Vec<f32>> = embeddings.iter().map(|e| normalize(e)).collect();

    let mut dist = vec![0.0f32; n * (n - 1) / 2];
    for i in 0..n {
        for j in (i + 1)..n {
            let dot: f32 = unit[i].iter().zip(&unit[j]).map(|(x, y)| x * y).sum();
            dist[condensed_index(n, i, j)] = 1.0 - dot;
        }
    }

    let mut active = vec![true; n];
    let mut size = vec![1usize; n];
    let mut members: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();

    let dist_threshold = 1.0 - similarity_threshold;

    loop {
        // 找当前最近的一对活跃簇。
        let mut best = f32::INFINITY;
        let mut bi = usize::MAX;
        let mut bj = usize::MAX;
        for i in 0..n {
            if !active[i] {
                continue;
            }
            for j in (i + 1)..n {
                if !active[j] {
                    continue;
                }
                let d = dist[condensed_index(n, i, j)];
                if d < best {
                    best = d;
                    bi = i;
                    bj = j;
                }
            }
        }
        // 最近的都超过阈值了，再怎么合也不会有新的组。
        if bi == usize::MAX || best > dist_threshold {
            break;
        }

        // 把 bj 并进 bi。
        let (si, sj) = (size[bi], size[bj]);
        let total = (si + sj) as f32;
        for k in 0..n {
            if k == bi || k == bj || !active[k] {
                continue;
            }
            let dik = dist[condensed_index(n, bi, k)];
            let djk = dist[condensed_index(n, bj, k)];
            dist[condensed_index(n, bi, k)] = (si as f32 * dik + sj as f32 * djk) / total;
        }
        size[bi] = si + sj;
        let taken = std::mem::take(&mut members[bj]);
        members[bi].extend(taken);
        active[bj] = false;
    }

    members
        .into_iter()
        .enumerate()
        .filter(|(i, m)| active[*i] && m.len() > 1)
        .map(|(_, m)| m)
        .collect()
}

/// 某个组里每个成员相对锚点（组内第一张）的相似度。
pub fn similarities_to_anchor(
    embeddings: &[Vec<f32>],
    indices: &[usize],
) -> Vec<f32> {
    let Some(&anchor) = indices.first() else {
        return Vec::new();
    };
    indices
        .iter()
        .map(|&i| cosine_similarity(&embeddings[anchor], &embeddings[i]))
        .collect()
}

// ------------------------------------------------------------------ 索引与搜索

/// 建索引的结果。
#[derive(Debug, Clone, Copy, Default)]
pub struct IndexStats {
    /// 缓存命中、没重新算的
    pub cached: usize,
    /// 新算出来的
    pub computed: usize,
    /// 解码或推理失败的
    pub failed: usize,
}

impl IndexStats {
    pub fn total(&self) -> usize {
        self.cached + self.computed + self.failed
    }
}

/// 找出这些根目录下所有 `.photoanalyzer/embeddings` 缓存目录。
///
/// 嵌套目录结构下，缓存可能散在多层（去重管线和建索引任务放的根目录
/// 可能不一样），所以是递归找，而不是只看根目录那一层。
pub fn find_embedding_dirs(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for root in roots {
        if !root.is_dir() {
            continue;
        }
        for entry in walkdir::WalkDir::new(root)
            .into_iter()
            // 别钻进 embeddings 目录里（那儿有几千个 json 文件）。
            //
            // 注意 `filter_entry` 的谓词返回 false 时，会把条目**本身**
            // 也过滤掉（不只是不下降）—— 所以这里不能靠它去拿
            // embeddings 目录，而是从 `.photoanalyzer` 推出路径。
            .filter_entry(|e| e.file_name().to_string_lossy() != "embeddings")
            .filter_map(|e| e.ok())
        {
            if !entry.file_type().is_dir() {
                continue;
            }
            let p = entry.path();
            if p.file_name().and_then(|s| s.to_str()) != Some(crate::paths::FOLDER_CACHE_DIR_NAME) {
                continue;
            }
            let emb = p.join("embeddings");
            if emb.is_dir() && !out.contains(&emb) {
                out.push(emb);
            }
        }
    }
    out
}

/// 给一个目录下的图片建立（或刷新）嵌入索引。
///
/// 缓存落在 `<root>/.photoanalyzer/embeddings/` —— 和去重阶段、
/// 评分结果放在一起，目录搬家缓存也跟着走。
///
/// 缓存命中（路径 + mtime 没变）就直接跳过，所以重复跑很便宜。
pub fn build_index(
    root: &Path,
    files: &[PathBuf],
    model: EmbeddingModel,
    backend: &Backend,
) -> IndexStats {
    let cache_dir = root.join(crate::paths::FOLDER_CACHE_DIR_NAME);
    let store = EmbeddingStore::under(&cache_dir, model);

    let mut stats = IndexStats::default();
    // 解码能并行；推理在 mixpipe 内部有锁，会自动串行化。
    let outcomes: Vec<Result<bool, ()>> = files
        .par_iter()
        .map(|p| {
            let path_str = p.to_string_lossy().to_string();
            let mtime = super::cache::mtime_of(p);
            if store.get(&path_str, mtime).is_some() {
                return Ok(true);
            }
            match extract_image(p, backend) {
                Ok(e) => {
                    let _ = store.set(&path_str, mtime, &e);
                    Ok(false)
                }
                Err(_) => Err(()),
            }
        })
        .collect();

    for o in outcomes {
        match o {
            Ok(true) => stats.cached += 1,
            Ok(false) => stats.computed += 1,
            Err(()) => stats.failed += 1,
        }
    }
    stats
}

/// 一次相似搜索的结果。
#[derive(Debug, Clone)]
pub struct SearchResult {
    /// 参与比较的特征总数
    pub scanned: usize,
    /// 命中的（路径, 相似度），按相似度降序
    pub hits: Vec<(String, f32)>,
}

/// 在若干索引目录里找与查询图相似的照片。
///
/// 查询图自己不在索引里时会现算一份（顺带把模型下载好）。
pub fn search_similar(
    index_dirs: &[PathBuf],
    query_path: &Path,
    model: EmbeddingModel,
    threshold: f32,
    limit: usize,
) -> Result<SearchResult, String> {
    let query_mtime = super::cache::mtime_of(query_path);
    let query_str = canonical(&query_path.to_string_lossy());

    // 先查查询图自己有没有缓存
    let mut query_vec: Option<Vec<f32>> = None;
    for dir in index_dirs {
        let store = EmbeddingStore::new(dir, model);
        if let Some(e) = store.get(&query_str, query_mtime) {
            query_vec = Some(e);
            break;
        }
    }

    // 没有就现算（模型缺失的话这里会先下载）
    if query_vec.is_none() {
        let backend = Backend::load(model)?;
        let e = extract_image(query_path, &backend)?;
        // 算出来的存回第一个索引目录，下次就不用再算了
        if let Some(dir) = index_dirs.first() {
            let store = EmbeddingStore::new(dir, model);
            let _ = store.set(&query_str, query_mtime, &e);
        }
        query_vec = Some(e);
    }
    let query_vec = query_vec.unwrap();

    // 把索引里所有特征读出来
    let mut entries: Vec<(String, f32)> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for dir in index_dirs {
        let store = EmbeddingStore::new(dir, model);
        for entry in store.list() {
            // 同一个文件可能在多个目录的索引里都有（嵌套结构 + 多次索引）
            if !seen.insert(entry.file_path.clone()) {
                continue;
            }
            // 去掉查询图自己
            if same_path(&entry.file_path, &query_str) {
                continue;
            }
            let sim = cosine_similarity(&query_vec, &entry.embedding);
            entries.push((entry.file_path.clone(), sim));
        }
    }

    let scanned = entries.len();
    let mut hits: Vec<(String, f32)> = entries
        .into_iter()
        .filter(|(_, sim)| *sim >= threshold)
        .collect();
    hits.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    hits.truncate(limit);

    Ok(SearchResult { scanned, hits })
}

/// 路径比较：Windows 上不区分大小写，且统一分隔符。
pub fn same_path(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.replace('/', "\\").to_lowercase();
    norm(a) == norm(b)
}

/// 缓存键和存储用的规范路径。
///
/// `G:\合肥\a.JPG` 和 `G:/合肥/a.JPG` 指的是同一个文件，
/// 但 sha256 出来是两个键 —— 不归一化的话：
/// - 同一个文件会存出两份缓存
/// - 搜索时这张图会跟自己配成 100% 相似
///
/// `canonical_path` 走 `std::fs::canonicalize`（顺带去掉 Windows 的
/// `\\?\` 前缀）；文件不存在时退回原串。
fn canonical(path: &str) -> String {
    crate::analysis::canonical_path(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vec_of(vals: &[f32]) -> Vec<f32> {
        vals.to_vec()
    }

    #[test]
    fn model_ids_roundtrip() {
        for m in [EmbeddingModel::MobileNet, EmbeddingModel::Clip] {
            assert_eq!(EmbeddingModel::from_id(m.id()), Some(m));
        }
        assert_eq!(
            EmbeddingModel::from_id("CLIP"),
            Some(EmbeddingModel::Clip)
        );
        assert_eq!(
            EmbeddingModel::from_id(" MobileNetV3 "),
            Some(EmbeddingModel::MobileNet)
        );
        assert_eq!(EmbeddingModel::from_id("resnet50"), None);
    }

    #[test]
    fn model_dims_differ() {
        assert_eq!(EmbeddingModel::MobileNet.dim(), 576);
        assert_eq!(EmbeddingModel::Clip.dim(), 512);
    }

    #[test]
    fn cosine_identical_is_one() {
        let v = vec_of(&[1.0, 2.0, 3.0]);
        assert!((cosine_similarity(&v, &v) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn cosine_orthogonal_is_zero() {
        assert!(cosine_similarity(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-6);
    }

    #[test]
    fn cosine_opposite_is_minus_one() {
        assert!((cosine_similarity(&[1.0, 2.0], &[-1.0, -2.0]) + 1.0).abs() < 1e-5);
    }

    #[test]
    fn cosine_mismatched_length_is_zero() {
        assert_eq!(cosine_similarity(&[1.0], &[1.0, 2.0]), 0.0);
    }

    #[test]
    fn cosine_zero_vector_is_zero() {
        assert_eq!(cosine_similarity(&[0.0, 0.0], &[1.0, 1.0]), 0.0);
    }

    #[test]
    fn cosine_scale_invariant() {
        let a = vec_of(&[1.0, 2.0, 3.0]);
        let b = vec_of(&[10.0, 20.0, 30.0]);
        assert!((cosine_similarity(&a, &b) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn cluster_groups_near_identical_vectors() {
        let e = vec![
            vec_of(&[1.0, 0.0, 0.0]),
            vec_of(&[1.0, 0.001, 0.0]),
            vec_of(&[0.0, 1.0, 0.0]),
        ];
        let groups = cluster_by_embedding(&e, 0.95);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].len(), 2);
        assert!(groups[0].contains(&0) && groups[0].contains(&1));
    }

    #[test]
    fn cluster_leaves_dissimilar_alone() {
        let e = vec![
            vec_of(&[1.0, 0.0, 0.0]),
            vec_of(&[0.0, 1.0, 0.0]),
            vec_of(&[0.0, 0.0, 1.0]),
        ];
        assert!(cluster_by_embedding(&e, 0.9).is_empty());
    }

    #[test]
    fn cluster_handles_single_and_empty() {
        assert!(cluster_by_embedding(&[], 0.8).is_empty());
        assert!(cluster_by_embedding(&[vec_of(&[1.0, 2.0])], 0.8).is_empty());
    }

    #[test]
    fn cluster_threshold_is_inclusive() {
        // 相似度正好等于阈值时应该成组（和 Python 的 `>=` 一致）
        let e = vec![vec_of(&[1.0, 0.0]), vec_of(&[1.0, 0.5])];
        let sim = cosine_similarity(&e[0], &e[1]);
        assert_eq!(cluster_by_embedding(&e, sim).len(), 1);
        assert!(cluster_by_embedding(&e, sim + 0.01).is_empty());
    }

    /// 暴力参考实现：显式 n×n 矩阵 + 每步全扫描最近对 + 建完整树再按高度切。
    ///
    /// 和 `cluster_by_embedding` 的差别只在实现路径（压缩矩阵 / 提前切断），
    /// 用来交叉验证聚类结构本身是对的。
    fn reference_cluster(embeddings: &[Vec<f32>], similarity_threshold: f32) -> Vec<Vec<usize>> {
        let n = embeddings.len();
        if n < 2 {
            return Vec::new();
        }
        let unit: Vec<Vec<f32>> = embeddings.iter().map(|e| normalize(e)).collect();
        let mut d = vec![vec![0.0f32; n]; n];
        for i in 0..n {
            for j in (i + 1)..n {
                let dot: f32 = unit[i].iter().zip(&unit[j]).map(|(x, y)| x * y).sum();
                d[i][j] = 1.0 - dot;
                d[j][i] = d[i][j];
            }
        }

        let mut alive = vec![true; n];
        let mut sizes = vec![1usize; n];
        let mut groups: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();
        let mut edges: Vec<(f32, usize, usize)> = Vec::new();

        loop {
            let mut best = f32::INFINITY;
            let (mut bi, mut bj) = (usize::MAX, usize::MAX);
            for i in 0..n {
                if !alive[i] {
                    continue;
                }
                for j in (i + 1)..n {
                    if !alive[j] {
                        continue;
                    }
                    if d[i][j] < best {
                        best = d[i][j];
                        bi = i;
                        bj = j;
                    }
                }
            }
            if bi == usize::MAX {
                break;
            }
            edges.push((best, bi, bj));
            for k in 0..n {
                if k == bi || k == bj || !alive[k] {
                    continue;
                }
                let merged =
                    (sizes[bi] as f32 * d[bi][k] + sizes[bj] as f32 * d[bj][k])
                        / (sizes[bi] + sizes[bj]) as f32;
                d[bi][k] = merged;
                d[k][bi] = merged;
            }
            sizes[bi] += sizes[bj];
            let taken = std::mem::take(&mut groups[bj]);
            groups[bi].extend(taken);
            alive[bj] = false;
        }

        // 按高度切：高度 <= 阈值的边把两端连起来。
        let cutoff = 1.0 - similarity_threshold;
        let mut parent: Vec<usize> = (0..n).collect();
        fn find(parent: &mut Vec<usize>, x: usize) -> usize {
            let mut x = x;
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        }
        for (h, a, b) in edges {
            if h <= cutoff {
                let ra = find(&mut parent, a);
                let rb = find(&mut parent, b);
                if ra != rb {
                    parent[ra] = rb;
                }
            }
        }
        let mut buckets: std::collections::HashMap<usize, Vec<usize>> =
            std::collections::HashMap::new();
        for i in 0..n {
            let r = find(&mut parent, i);
            buckets.entry(r).or_default().push(i);
        }
        buckets
            .into_values()
            .filter(|g| g.len() > 1)
            .collect()
    }

    #[test]
    fn cluster_matches_brute_force_reference() {
        // 用一个固定种子的伪随机序列造数据（不引 rand 依赖）。
        let mut seed: u64 = 0x2545F4914F6CDD1D;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            ((seed >> 11) as f32 / (1u64 << 53) as f32) - 0.5
        };

        for trial in 0..12 {
            let n = 5 + trial;
            let e: Vec<Vec<f32>> = (0..n)
                .map(|_| (0..16).map(|_| next()).collect())
                .collect();
            for thr in [0.3f32, 0.6, 0.85, 0.95] {
                let fast = cluster_by_embedding(&e, thr);
                let slow = reference_cluster(&e, thr);
                // 比较「哪些点在一起」，不比较组内顺序。
                let key = |gs: &Vec<Vec<usize>>| {
                    let mut v: Vec<Vec<usize>> = gs
                        .iter()
                        .map(|g| {
                            let mut g = g.clone();
                            g.sort_unstable();
                            g
                        })
                        .collect();
                    v.sort();
                    v
                };
                assert_eq!(
                    key(&fast),
                    key(&slow),
                    "trial={} thr={} 快速实现和暴力实现结果不一致",
                    trial,
                    thr
                );
            }
        }
    }

    #[test]
    fn store_roundtrip() {
        let dir = std::env::temp_dir().join("photoanalyzer_embedding_store_test");
        let _ = std::fs::remove_dir_all(&dir);
        let store = EmbeddingStore::under(&dir, EmbeddingModel::MobileNet);

        let emb = vec![0.1f32; 576];
        store.set("C:/a/b.jpg", 100.0, &emb).expect("写入应成功");

        let got = store.get("C:/a/b.jpg", 100.0).expect("应能读回");
        assert_eq!(got.len(), 576);
        assert!((got[0] - 0.1).abs() < 1e-6);

        // mtime 变了 → 键变了 → 读不到
        assert!(store.get("C:/a/b.jpg", 101.0).is_none());

        let entries = store.list();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].model, "mobilenet");
        assert_eq!(entries[0].file_path, "C:/a/b.jpg");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn store_rejects_other_model() {
        let dir = std::env::temp_dir().join("photoanalyzer_embedding_store_model_test");
        let _ = std::fs::remove_dir_all(&dir);
        let mnet = EmbeddingStore::under(&dir, EmbeddingModel::MobileNet);
        mnet.set("C:/a.jpg", 1.0, &vec![0.5; 576]).unwrap();

        // 用另一个模型去读同一个文件 —— 键里带了模型名，压根不是一个文件。
        let clip = EmbeddingStore::under(&dir, EmbeddingModel::Clip);
        assert!(clip.get("C:/a.jpg", 1.0).is_none());

        // 就算文件名撞上了，model 字段对不上也不能用。
        let bad = dir.join("embeddings").join(format!(
            "{}_clip.json",
            path_key("C:/a.jpg", 1.0)
        ));
        std::fs::write(&bad, r#"{"model":"mobilenet","file_path":"C:/a.jpg","mtime":1.0,"embedding":[0.5]}"#)
            .unwrap();
        assert!(clip.get("C:/a.jpg", 1.0).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn store_rejects_wrong_dimension() {
        let dir = std::env::temp_dir().join("photoanalyzer_embedding_store_dim_test");
        let _ = std::fs::remove_dir_all(&dir);
        let store = EmbeddingStore::under(&dir, EmbeddingModel::Clip);
        // 维度不对的缓存不能被当成有效特征用。
        store.set("C:/a.jpg", 1.0, &vec![0.5; 10]).unwrap();
        assert!(store.get("C:/a.jpg", 1.0).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn condensed_index_is_unique() {
        let n = 6;
        let mut seen = std::collections::HashSet::new();
        for i in 0..n {
            for j in (i + 1)..n {
                assert!(seen.insert(condensed_index(n, i, j)));
            }
        }
        assert_eq!(seen.len(), n * (n - 1) / 2);
        // 对称性
        assert_eq!(condensed_index(n, 3, 1), condensed_index(n, 1, 3));
    }

    #[test]
    fn similarities_to_anchor_first_is_one() {
        let e = vec![vec_of(&[1.0, 0.0]), vec_of(&[0.0, 1.0])];
        let sims = similarities_to_anchor(&e, &[0, 1]);
        assert_eq!(sims.len(), 2);
        assert!((sims[0] - 1.0).abs() < 1e-6);
        assert!(sims[1].abs() < 1e-6);
    }

    #[test]
    fn find_embedding_dirs_finds_nested_cache() {
        let base = std::env::temp_dir().join("photoanalyzer_find_emb_dirs_test");
        let _ = std::fs::remove_dir_all(&base);
        // 嵌套结构：<base>/子目录/.photoanalyzer/embeddings/
        let emb = base
            .join("子目录")
            .join(crate::paths::FOLDER_CACHE_DIR_NAME)
            .join("embeddings");
        std::fs::create_dir_all(&emb).unwrap();
        std::fs::write(emb.join("x.json"), "{}").unwrap();

        let found = find_embedding_dirs(&[base.clone()]);
        assert_eq!(found.len(), 1, "应该找到嵌套在子目录里的 embeddings");
        assert!(found[0].ends_with("embeddings"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn find_embedding_dirs_ignores_unrelated_dirs() {
        let base = std::env::temp_dir().join("photoanalyzer_find_emb_dirs_neg_test");
        let _ = std::fs::remove_dir_all(&base);
        // 名字叫 embeddings 但父目录不是 .photoanalyzer —— 不该算
        std::fs::create_dir_all(base.join("随便一个目录").join("embeddings")).unwrap();
        assert!(find_embedding_dirs(&[base.clone()]).is_empty());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_file_finds_model_in_directory() {
        let dir = std::env::temp_dir().join("photoanalyzer_resolve_dir_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(EmbeddingModel::MobileNet.filename());
        std::fs::write(&file, b"x").unwrap();

        let got = EmbeddingModel::MobileNet.resolve_file(Some(&dir));
        assert_eq!(got, Some(file));
        // 目录里没有这个模型的文件 → 解析不出来（调用方退回默认来源）
        assert_eq!(EmbeddingModel::Clip.resolve_file(Some(&dir)), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_file_accepts_direct_file() {
        let dir = std::env::temp_dir().join("photoanalyzer_resolve_file_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("随便起的名字.onnx");
        std::fs::write(&file, b"x").unwrap();

        // 直接给文件就用它，文件名不必和标准名一致
        assert_eq!(
            EmbeddingModel::Clip.resolve_file(Some(&file)),
            Some(file)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_file_returns_none_for_missing_path() {
        let missing = std::env::temp_dir().join("photoanalyzer_不存在的路径");
        assert_eq!(EmbeddingModel::MobileNet.resolve_file(Some(&missing)), None);
        assert_eq!(EmbeddingModel::MobileNet.resolve_file(None), None);
    }

    #[test]
    fn same_path_ignores_separator_and_case() {
        assert!(same_path("G:/合肥/a.JPG", "G:\\合肥\\a.JPG"));
        assert!(same_path("G:/合肥/A.JPG", "g:/合肥/a.jpg"));
        assert!(!same_path("G:/合肥/a.JPG", "G:/合肥/b.JPG"));
    }

    #[test]
    fn cache_key_is_separator_insensitive() {
        // 同一个文件的两种写法必须算出同一个键，
        // 否则会存出两份缓存，搜索时还会把它跟自己配成 100% 相似。
        let dir = std::env::temp_dir().join("photoanalyzer_embedding_key_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = EmbeddingStore::under(&dir, EmbeddingModel::MobileNet);

        let real = dir.join("a.jpg");
        std::fs::write(&real, b"x").unwrap();
        let alt = dir.join("a.jpg").to_string_lossy().replace('\\', "/");

        store.set(&real.to_string_lossy(), 1.0, &vec![0.5; 576]).unwrap();
        // 换个分隔符再取，应该拿到同一个条目
        assert!(store.get(&alt, 1.0).is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
