//! 精选模型清单 — 全部来自引擎 `docs/develop/SUPPORTED_MODELS.md` 的 Verified 模型,
//! 且在 ModelScope 上实测存在（文件名与大小为 2026-11 列文件 API 实测值）。

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CuratedModel {
    pub id: String,
    pub repo_id: String,
    pub file: String,
    pub size_bytes: u64,
    pub label: String,
    pub description: String,
    pub recommended: bool,
}

pub fn curated() -> Vec<CuratedModel> {
    vec![
        CuratedModel {
            id: "lfm2.5-230m".into(),
            repo_id: "LiquidAI/LFM2.5-230M-GGUF".into(),
            file: "LFM2.5-230M-Q4_K_M.gguf".into(),
            size_bytes: 153_406_304,
            label: "LFM2.5 230M".into(),
            description: "超轻量 · 低端机秒答 · 首次试跑首选".into(),
            recommended: false,
        },
        CuratedModel {
            id: "qwen3-0.6b".into(),
            repo_id: "unsloth/Qwen3-0.6B-GGUF".into(),
            file: "Qwen3-0.6B-Q4_K_M.gguf".into(),
            size_bytes: 396_705_472,
            label: "Qwen3 0.6B".into(),
            description: "中文对话主力 · 引擎主验证路径".into(),
            recommended: true,
        },
        CuratedModel {
            id: "lfm2.5-1.2b".into(),
            repo_id: "unsloth/LFM2.5-1.2B-Instruct-GGUF".into(),
            file: "LFM2.5-1.2B-Instruct-Q4_K_M.gguf".into(),
            size_bytes: 730_895_584,
            label: "LFM2.5 1.2B".into(),
            description: "质量与速度平衡 · 引擎量化档验证最全".into(),
            recommended: false,
        },
        CuratedModel {
            id: "lfm3-1.7b".into(),
            repo_id: "LiquidAI/LFM3-1.7B-GGUF".into(),
            file: "LFM3-1.7B-Q4_K_M.gguf".into(),
            size_bytes: 1_099_627_808,
            label: "LFM3 1.7B".into(),
            description: "更高质量 · 建议 8GB+ 内存设备".into(),
            recommended: false,
        },
        CuratedModel {
            id: "qwen2.5-1.5b".into(),
            repo_id: "Qwen/Qwen2.5-1.5B-Instruct-GGUF".into(),
            file: "qwen2.5-1.5b-instruct-q4_k_m.gguf".into(),
            size_bytes: 1_117_320_736,
            label: "Qwen2.5 1.5B".into(),
            description: "Qwen 官方仓库兜底 · 注意文件名全小写".into(),
            recommended: false,
        },
    ]
}

pub fn by_id(id: &str) -> Option<CuratedModel> {
    curated().into_iter().find(|m| m.id == id)
}
