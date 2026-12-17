//! Web/WASM 入口：通过 wasm-bindgen 暴露 Embedder 的加载与推理，供浏览器 demo 调用。
//!
//! 仅在 `wasm32` 目标下编译。浏览器侧用 `fetch` 拉取模型（由 onnxruntime-web 完成），
//! 推理走 `ort` 的异步 wasm 后端（`commit_from_url` + `run_async`）。

use std::sync::OnceLock;
use wasm_bindgen::prelude::*;

use crate::Embedder;

static EMBEDDER: OnceLock<Embedder> = OnceLock::new();

/// 从模型 URL 加载嵌入器（异步，由 onnxruntime-web fetch 模型）。
#[wasm_bindgen]
pub async fn load_embedder(url: &str) -> Result<(), JsValue> {
    let embedder = Embedder::from_url(url)
        .await
        .map_err(|e| JsValue::from_str(&format!("load model: {}", e)))?;
    EMBEDDER
        .set(embedder)
        .map_err(|_| JsValue::from_str("embedder already loaded"))?;
    Ok(())
}

/// 对 RGBA 像素运行嵌入，返回 576 维向量（异步）。
///
/// `pixels` 为 RGBA 序、每像素 4 字节，长度需为 width*height*4。
#[wasm_bindgen]
pub async fn embed_rgba(pixels: &[u8], width: u32, height: u32) -> Result<Vec<f32>, JsValue> {
    let embedder = EMBEDDER
        .get()
        .ok_or_else(|| JsValue::from_str("embedder not loaded; call load_embedder first"))?;

    // RGBA -> RGB（模型期望 RGB 三通道）
    let mut rgb = Vec::with_capacity((width * height * 3) as usize);
    for i in 0..(width * height) as usize {
        let base = i * 4;
        rgb.push(pixels[base]);
        rgb.push(pixels[base + 1]);
        rgb.push(pixels[base + 2]);
    }

    embedder
        .infer_async(&rgb, width, height)
        .await
        .map_err(|e| JsValue::from_str(&format!("inference: {}", e)))
}

/// 计算两个嵌入的余弦相似度。
#[wasm_bindgen]
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    Embedder::cosine_similarity(a, b)
}
