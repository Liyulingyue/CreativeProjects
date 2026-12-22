use crate::error::{AppError, AppResult};
use crate::state::{AppState, EmbeddingConfig, LlmConfig};
use base64::Engine;
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::future::Future;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

fn endpoint(base: &str, suffix: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    if base.ends_with(suffix) {
        return base.to_string();
    }
    if base.ends_with("/v1") {
        return format!("{base}{suffix}");
    }
    format!("{base}/v1{suffix}")
}

const NO_EMBEDDING: &str = "还没有配置向量服务：可以在「设置 → 模型服务」里添加一个";

/// Turn texts into vectors with the provider that builds the index.
pub async fn embed_texts(state: &AppState, texts: &[String]) -> AppResult<Vec<Vec<f32>>> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    let Some(cfg) = state.index_embedding_config()? else {
        return Err(AppError::ServiceUnavailable(NO_EMBEDDING.into()));
    };
    embed_with(state, &cfg, texts).await
}

/// The same call for a query, which goes to the Search provider when
/// there is one. That provider has to be the model the index was built
/// with, or the vectors cannot be compared.
pub async fn embed_query(state: &AppState, text: &str) -> AppResult<Vec<f32>> {
    let Some(cfg) = state.search_embedding_config()? else {
        return Err(AppError::ServiceUnavailable(NO_EMBEDDING.into()));
    };
    let mut out = embed_with(state, &cfg, &[text.to_string()]).await?;
    out.pop()
        .ok_or_else(|| AppError::ServiceUnavailable("embedding 返回了空向量".into()))
}

async fn embed_with(
    state: &AppState,
    cfg: &EmbeddingConfig,
    texts: &[String],
) -> AppResult<Vec<Vec<f32>>> {
    let url = endpoint(&cfg.base_url, "/embeddings");
    let mut request = state.http.post(&url).json(&json!({
        "model": cfg.model,
        "input": texts,
    }));
    if !cfg.api_key.trim().is_empty() {
        request = request.bearer_auth(&cfg.api_key);
    }
    let response = request
        .send()
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("连不上 embedding 服务 {url}: {e}")))?;
    let status = response.status();
    let body: Value = response
        .json()
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("embedding 服务返回的不是 JSON: {e}")))?;
    if !status.is_success() {
        return Err(AppError::ServiceUnavailable(format!(
            "embedding 服务返回 {status}: {}",
            body.to_string().chars().take(300).collect::<String>()
        )));
    }
    let data = body
        .get("data")
        .and_then(|v| v.as_array())
        .ok_or_else(|| AppError::ServiceUnavailable("embedding 服务没有返回 data".into()))?;
    if data.len() != texts.len() {
        return Err(AppError::ServiceUnavailable(format!(
            "embedding 服务返回了 {} 条向量，期望 {} 条",
            data.len(),
            texts.len()
        )));
    }
    let mut out = Vec::with_capacity(data.len());
    for item in data {
        let vector = item
            .get("embedding")
            .and_then(|v| v.as_array())
            // A vector with nothing in it would score zero against
            // everything, quietly, for the rest of the index's life.
            .filter(|v| !v.is_empty())
            .ok_or_else(|| AppError::ServiceUnavailable("embedding 返回了空向量".into()))?;
        out.push(
            vector
                .iter()
                .map(|v| v.as_f64().unwrap_or(0.0) as f32)
                .collect(),
        );
    }
    Ok(out)
}

/// How many tokens one reply may use.
///
/// A provider can carry its own ceiling ("最大生成 tokens" on the
/// provider row). When it does not, the global limit from the settings
/// page applies, so that limit is a default rather than decoration.
pub fn reply_limit(state: &AppState, cfg: &LlmConfig) -> Option<i64> {
    if let Some(limit) = cfg.max_tokens {
        return Some(limit);
    }
    let limit = state.settings.get().max_output_tokens;
    if limit > 0 {
        Some(limit as i64)
    } else {
        None
    }
}

pub async fn chat_completion(
    state: &AppState,
    messages: Vec<Value>,
    temperature: f64,
    provider: Option<LlmConfig>,
) -> AppResult<Value> {
    let Some(cfg) = provider.or(state.main_llm_provider()?) else {
        return Err(AppError::ServiceUnavailable(
            "还没有可用的 LLM provider；请到设置里添加".into(),
        ));
    };
    let mut body = json!({
        "model": cfg.model,
        "messages": messages,
        "temperature": temperature,
        "stream": false,
    });
    if let Some(max_tokens) = reply_limit(state, &cfg) {
        body["max_tokens"] = json!(max_tokens);
    }
    chat_completion_value(state, body, Some(cfg)).await
}

/// Send an already-assembled chat-completions body. The agent uses this
/// to add `tools` / `tool_choice` without duplicating transport code.
pub async fn chat_completion_value(
    state: &AppState,
    mut body: Value,
    provider: Option<LlmConfig>,
) -> AppResult<Value> {
    let Some(cfg) = provider.or(state.main_llm_provider()?) else {
        return Err(AppError::ServiceUnavailable(
            "还没有可用的 LLM provider；请到设置里添加".into(),
        ));
    };
    body["model"] = json!(cfg.model);
    body["stream"] = json!(false);
    // A body that came in without a ceiling gets the global one, unless
    // the caller has already decided otherwise.
    if body.get("max_tokens").is_none() {
        if let Some(max_tokens) = reply_limit(state, &cfg) {
            body["max_tokens"] = json!(max_tokens);
        }
    }
    let url = endpoint(&cfg.base_url, "/chat/completions");
    let mut request = state.http.post(&url).json(&body);
    if !cfg.api_key.trim().is_empty() {
        request = request.bearer_auth(&cfg.api_key);
    }
    let response = request
        .send()
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("连不上 LLM 服务 {url}: {e}")))?;
    let status = response.status();
    let body: Value = response
        .json()
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("LLM 服务返回的不是 JSON: {e}")))?;
    if !status.is_success() {
        return Err(AppError::ServiceUnavailable(format!(
            "LLM 服务返回 {status}: {}",
            body.to_string().chars().take(300).collect::<String>()
        )));
    }
    Ok(body)
}

pub enum StreamEvent {
    Content(String),
    Reasoning(String),
}

/// Stream one chat completion. Returns the assembled assistant message and
/// whether the caller asked to stop. The callback receives content and
/// reasoning deltas as they arrive; returning false cancels the stream.
pub async fn stream_chat_completion<F>(
    state: &AppState,
    mut body: Value,
    provider: Option<LlmConfig>,
    mut on_event: F,
) -> AppResult<(Value, bool)>
where
    F: FnMut(StreamEvent) -> bool,
{
    let Some(cfg) = provider.or(state.main_llm_provider()?) else {
        return Err(AppError::ServiceUnavailable(
            "还没有可用的 LLM provider；请到设置里添加".into(),
        ));
    };
    body["model"] = json!(cfg.model);
    body["stream"] = json!(true);
    // The streaming path builds its own body, so it needs the same
    // ceiling the one-shot path gets.
    if body.get("max_tokens").is_none() {
        if let Some(max_tokens) = reply_limit(state, &cfg) {
            body["max_tokens"] = json!(max_tokens);
        }
    }
    let url = endpoint(&cfg.base_url, "/chat/completions");
    let mut request = state.http.post(&url).json(&body);
    if !cfg.api_key.trim().is_empty() {
        request = request.bearer_auth(&cfg.api_key);
    }
    let response = request
        .send()
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("连不上 LLM 服务 {url}: {e}")))?;
    let status = response.status();
    if !status.is_success() {
        let text = response.text().await.unwrap_or_default();
        return Err(AppError::ServiceUnavailable(format!(
            "LLM 服务返回 {status}: {}",
            text.chars().take(300).collect::<String>()
        )));
    }

    let is_sse = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.contains("text/event-stream"))
        .unwrap_or(false);
    if !is_sse {
        let value: Value = response
            .json()
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("LLM 服务返回的不是 JSON: {e}")))?;
        let message = value
            .pointer("/choices/0/message")
            .cloned()
            .unwrap_or_else(|| json!({}));
        if let Some(content) = message.get("content").and_then(|v| v.as_str()) {
            if !content.is_empty() && !on_event(StreamEvent::Content(content.to_string())) {
                return Ok((message, true));
            }
        }
        return Ok((message, false));
    }

    let mut stream = response.bytes_stream();
    // Keep raw bytes: an HTTP chunk can split a multi-byte UTF-8
    // character, and decoding each chunk on its own turns Chinese into
    // replacement characters.
    let mut buffer: Vec<u8> = Vec::new();
    let mut content = String::new();
    let mut reasoning = String::new();
    let mut tool_calls: std::collections::BTreeMap<usize, (String, String, String)> =
        std::collections::BTreeMap::new();
    let mut cancelled = false;
    'outer: while let Some(chunk) = stream.next().await {
        let chunk =
            chunk.map_err(|e| AppError::ServiceUnavailable(format!("读取 LLM 流失败: {e}")))?;
        buffer.extend_from_slice(&chunk);
        loop {
            let Some(position) = buffer.windows(2).position(|pair| pair == b"\n\n") else {
                break;
            };
            let frame_bytes: Vec<u8> = buffer.drain(..position + 2).collect();
            let frame = String::from_utf8_lossy(&frame_bytes);
            for line in frame.lines() {
                let Some(data) = line.strip_prefix("data:") else {
                    continue;
                };
                let data = data.trim();
                if data == "[DONE]" {
                    break 'outer;
                }
                let Ok(value) = serde_json::from_str::<Value>(data) else {
                    continue;
                };
                let Some(delta) = value.pointer("/choices/0/delta") else {
                    continue;
                };
                if let Some(text) = delta.get("content").and_then(|v| v.as_str()) {
                    if !text.is_empty() {
                        content.push_str(text);
                        if !on_event(StreamEvent::Content(text.to_string())) {
                            cancelled = true;
                            break 'outer;
                        }
                    }
                }
                if let Some(text) = delta.get("reasoning_content").and_then(|v| v.as_str()) {
                    if !text.is_empty() {
                        reasoning.push_str(text);
                        if !on_event(StreamEvent::Reasoning(text.to_string())) {
                            cancelled = true;
                            break 'outer;
                        }
                    }
                }
                if let Some(calls) = delta.get("tool_calls").and_then(|v| v.as_array()) {
                    for call in calls {
                        let index =
                            call.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                        let entry = tool_calls
                            .entry(index)
                            .or_insert_with(|| (String::new(), String::new(), String::new()));
                        if let Some(id) = call.get("id").and_then(|v| v.as_str()) {
                            entry.0 = id.to_string();
                        }
                        if let Some(name) = call.pointer("/function/name").and_then(|v| v.as_str())
                        {
                            if entry.1.is_empty() {
                                entry.1 = name.to_string();
                            }
                        }
                        if let Some(args) =
                            call.pointer("/function/arguments").and_then(|v| v.as_str())
                        {
                            entry.2.push_str(args);
                        }
                    }
                }
            }
        }
    }

    let mut message = json!({"role": "assistant", "content": content});
    if !reasoning.is_empty() {
        message["reasoning_content"] = json!(reasoning);
    }
    if !tool_calls.is_empty() {
        let calls: Vec<Value> = tool_calls
            .into_iter()
            .map(|(_, (id, name, arguments))| {
                json!({
                    "id": id,
                    "type": "function",
                    "function": {"name": name, "arguments": arguments}
                })
            })
            .collect();
        message["tool_calls"] = Value::Array(calls);
    }
    Ok((message, cancelled))
}

pub async fn chat_text(
    state: &AppState,
    messages: Vec<Value>,
    temperature: f64,
) -> AppResult<String> {
    let body = chat_completion(state, messages, temperature, None).await?;
    Ok(body
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string())
}

/// A chat with an explicit ceiling. The digest is allowed to write
/// longer than a conversation reply, and the settings page keeps a
/// separate number for it.
pub async fn chat_text_with_limit(
    state: &AppState,
    messages: Vec<Value>,
    temperature: f64,
    max_tokens: Option<i64>,
) -> AppResult<String> {
    let Some(cfg) = state.main_llm_provider()? else {
        return Err(AppError::ServiceUnavailable(
            "还没有可用的 LLM provider；请到设置里添加".into(),
        ));
    };
    let mut body = json!({
        "model": cfg.model,
        "messages": messages,
        "temperature": temperature,
        "stream": false,
    });
    if let Some(limit) = max_tokens.or_else(|| reply_limit(state, &cfg)) {
        body["max_tokens"] = json!(limit);
    }
    let body = chat_completion_value(state, body, Some(cfg)).await?;
    Ok(body
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string())
}

pub const NO_OCR: &str = "还没有配置 OCR 服务：可以在「设置 → 模型服务」里填写";
pub const NO_IMAGE_EMBEDDING: &str =
    "还没有配置图片向量服务：以文搜图需要它，可以在「设置 → 模型服务」里填写";

/// The OCR address with no surrounding whitespace; empty when there is none.
pub fn ocr_base(state: &AppState) -> String {
    state.ocr_config().base_url.trim().to_string()
}

/// The image-embedding address with no surrounding whitespace; empty
/// when there is none.
pub fn image_embedding_base(state: &AppState) -> String {
    state.image_embedding_base_url().trim().to_string()
}

pub async fn ocr_image(state: &AppState, image: &[u8]) -> AppResult<String> {
    let config = state.ocr_config();
    let base = config.base_url.trim();
    if base.is_empty() {
        return Err(AppError::ServiceUnavailable(NO_OCR.into()));
    }
    let key = config.api_key.trim();
    let url = format!("{}/ocr", base.trim_end_matches('/'));
    let payload = json!({
        "image_base64": base64::engine::general_purpose::STANDARD.encode(image),
        "lang": "ch",
    });
    let mut request = state.http.post(&url).json(&payload);
    if !key.is_empty() {
        request = request.bearer_auth(key);
    }
    let response = request
        .send()
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("连不上 OCR 服务 {url}: {e}")))?;
    let status = response.status();
    let body: Value = response
        .json()
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("OCR 服务返回的不是 JSON: {e}")))?;
    if !status.is_success() {
        return Err(AppError::ServiceUnavailable(format!(
            "OCR 服务返回 {status}: {}",
            body.to_string().chars().take(300).collect::<String>()
        )));
    }
    // A blank page legitimately reads as an empty string. A reply with
    // no `text` at all is not an empty page but a service speaking some
    // other format, and taking it for "" would file every page as read.
    body.get("text")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| {
            AppError::ServiceUnavailable(
                "OCR 服务应答里没有 text 字段：它用的不是约定的接口格式".into(),
            )
        })
}

pub async fn embed_image(state: &AppState, image: &[u8]) -> AppResult<Vec<f32>> {
    let base = image_embedding_base(state);
    if base.is_empty() {
        return Err(AppError::ServiceUnavailable(NO_IMAGE_EMBEDDING.into()));
    }
    let base = base.trim_end_matches('/');
    let marker = image_marker(state, base).await?;
    let url = format!("{base}/embeddings");
    let payload = json!({
        "content": [{
            "prompt_string": marker,
            "multimodal_data": [base64::engine::general_purpose::STANDARD.encode(image)],
        }]
    });
    let response = state
        .http
        .post(&url)
        .json(&payload)
        .send()
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("连不上图片 embedding 服务: {e}")))?;
    let status = response.status();
    let body: Value = response.json().await.map_err(|e| {
        AppError::ServiceUnavailable(format!("图片 embedding 返回的不是 JSON: {e}"))
    })?;
    if !status.is_success() {
        return Err(AppError::ServiceUnavailable(format!(
            "图片 embedding 服务返回 {status}: {}",
            body.to_string().chars().take(300).collect::<String>()
        )));
    }
    let rows = body
        .get(0)
        .and_then(|v| v.get("embedding"))
        .ok_or_else(|| AppError::ServiceUnavailable("无法解析图片向量".into()))?;
    let vector = rows
        .get(0)
        .filter(|v| v.is_array())
        .unwrap_or(rows)
        .as_array()
        .ok_or_else(|| AppError::ServiceUnavailable("图片向量为空".into()))?;
    Ok(vector
        .iter()
        .map(|v| v.as_f64().unwrap_or(0.0) as f32)
        .collect())
}

async fn image_marker(state: &AppState, base: &str) -> AppResult<String> {
    let response = state
        .http
        .get(format!("{base}/props"))
        .send()
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("连不上图片 embedding 服务: {e}")))?;
    let body: Value = response
        .json()
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("图片服务 /props 不是 JSON: {e}")))?;
    body.get("media_marker")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| AppError::ServiceUnavailable("图片服务没有返回 media_marker".into()))
}

/// Text query against the image-embedding service. The jina server exposes
/// the same OpenAI-compatible `/v1/embeddings` route for text.
pub async fn embed_image_text(state: &AppState, text: &str) -> AppResult<Vec<f32>> {
    let base = image_embedding_base(state);
    if base.is_empty() {
        return Err(AppError::ServiceUnavailable(
            NO_IMAGE_EMBEDDING.into(),
        ));
    }
    let url = format!("{}/v1/embeddings", base.trim_end_matches('/'));
    let response = state
        .http
        .post(&url)
        .json(&json!({"input": [text]}))
        .send()
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("连不上图片 embedding 服务: {e}")))?;
    let status = response.status();
    let body: Value = response.json().await.map_err(|e| {
        AppError::ServiceUnavailable(format!("图片 embedding 返回的不是 JSON: {e}"))
    })?;
    if !status.is_success() {
        return Err(AppError::ServiceUnavailable(format!(
            "图片 embedding 服务返回 {status}: {}",
            body.to_string().chars().take(300).collect::<String>()
        )));
    }
    let vector = body
        .pointer("/data/0/embedding")
        .and_then(|v| v.as_array())
        .ok_or_else(|| AppError::ServiceUnavailable("图片 embedding 没有返回向量".into()))?;
    Ok(vector
        .iter()
        .map(|v| v.as_f64().unwrap_or(0.0) as f32)
        .collect())
}

const UNCONFIGURED: &str = "未配置";

/// How much memory the machine has left.
///
/// The kernel starts killing processes when it runs out, and the one it
/// kills first is this service. On a small box the warning is worth
/// having, so it is read from the system rather than left as a field
/// nobody fills in.
pub fn memory_health() -> Value {
    #[cfg(target_os = "linux")]
    {
        let Ok(text) = std::fs::read_to_string("/proc/meminfo") else {
            return json!({ "ok": true, "detail": "读不到内存信息" });
        };
        let mut total_kb = 0u64;
        let mut available_kb = 0u64;
        for line in text.lines() {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let kb: u64 = value
                .trim()
                .trim_end_matches(" kB")
                .trim()
                .parse()
                .unwrap_or(0);
            match key {
                "MemTotal" => total_kb = kb,
                "MemAvailable" => available_kb = kb,
                _ => {}
            }
        }
        if total_kb == 0 {
            return json!({ "ok": true, "detail": "读不到内存信息" });
        }
        let total_mb = total_kb / 1024;
        let available_mb = available_kb / 1024;
        // A tenth of the machine left is the point where the next large
        // request can tip it over.
        let ok = available_kb * 10 >= total_kb;
        json!({
            "ok": ok,
            "total_mb": total_mb,
            "available_mb": available_mb,
            "detail": format!("可用 {available_mb} MB / 共 {total_mb} MB"),
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        json!({ "ok": true, "detail": "这个系统上读不到内存信息" })
    }
}

/// Whether each service has an address. That is all it says: an address
/// can be typed here and still be wrong, which is what `probe_services`
/// is for.
pub fn service_health(state: &AppState) -> Value {
    let llm = state.main_llm_provider().ok().flatten();
    let embedding = state.index_embedding_config().ok().flatten();
    let ocr = ocr_base(state);
    let image = image_embedding_base(state);
    json!({
        "llm": {
            "ok": llm.is_some(),
            "detail": llm.map(|c| format!("{} @ {}", c.model, c.base_url)).unwrap_or_else(|| UNCONFIGURED.into()),
        },
        "embedding": {
            "ok": embedding.is_some(),
            "detail": embedding.map(|c: EmbeddingConfig| format!("{} @ {}", c.model, c.base_url)).unwrap_or_else(|| UNCONFIGURED.into()),
        },
        "ocr": {
            "ok": !ocr.is_empty(),
            "detail": if ocr.is_empty() { UNCONFIGURED.to_string() } else { ocr },
        },
        "image_embedding": {
            "ok": !image.is_empty(),
            "detail": if image.is_empty() { UNCONFIGURED.to_string() } else { image },
        },
        "memory": memory_health(),
    })
}

/// How long one probe waits for an answer before it gives up on the service.
const PROBE_LIMIT: Duration = Duration::from_secs(30);

/// A 150×44 picture of the words "TEST 123": 734 bytes of PNG. The probes
/// send it to the OCR and the image-embedding services, so each is asked
/// to do its real job on a real image.
const PROBE_IMAGE_B64: &str = concat!(
    "iVBORw0KGgoAAAANSUhEUgAAAJYAAAAsCAAAAACiOx4tAAACpUlEQVR42u2WTWgTQRTH/2nS5tNajTWNVaMRIqZEsAWjRIzVlh",
    "aiLW3AS0GKH6eCKIJfRSIoKh4aBFGk6kGNKFatBw9WUS8VPZVSrdTWiCgSv5CqibWxWSe7m08S2TVzUJj/Zd57vHn7m5mdtwvu",
    "nxQYFsNiWAyLYTEshvW/YCFTmREfnzK4xarWO/Z9zJ2e1KC3DP6kd8NjKp5Re1H0Hm+yarS2jqBkLA8vOyAY/JPtHlGBeMZxJe",
    "bVOophHsqZLmp8h5JgJrCiG6GwucuBtljc7VTA5HYoobsj7xD9aQtH2pqJeqC8RGq/qMHCSK50QZfNgDc1cy/M/QRuF3CGeN1Q",
    "dU+R7bTCOE4Ly4l2fgyW8I/Ig0W2+F5q5hc1rsfH2DJUc9yvuTjCh/uAHlpYWhwSDBea82OVdkXTZl5BGX943G5oOW4AeMt735",
    "FaWaFYpWgRjPejb/JjhTJm+i1tgnEQJo57d61X8ILAQ1pYTcCp2B/SM07SnxWpR12atxXVMVpYwzMB2/77E3+D1Q/0JuxPDxpR",
    "9bqQm5hsEMLWNynI1Te0P5eN9cGChsT2+EgNV4grBCu7W77q8ugB1QmZWN+WY9HnhBOoqyqC7iq1viUoco40pluysMJuVIxlXI",
    "vNwG26WBz3chpWycGKrEX506wEF1ZQwnpyN1F7G/QysH7UY/aQYHbuSWzaYWgoYbVigfjWHoVBOtZEIyqeibYNx0TrAIyUsC4A",
    "5wWrBWskY/1cD3Py5nZg8VfemLTDSwkrWgP1afJhCfug6JOKNdmMypFkeEyD1QNkHGmAbphG34o3rpATMLpWTof6rOQG0QosTS",
    "txUwfMcVqKMP8Rlb7FB6cCGypLtEu2j0pvp9klgjsdBtWsdSfD7F+eYTEshsWwGBbDkqDfRkCaC47Jz5EAAAAASUVORK5CYII=",
);

static PROBE_IMAGE: LazyLock<Vec<u8>> = LazyLock::new(|| {
    base64::engine::general_purpose::STANDARD
        .decode(PROBE_IMAGE_B64)
        .unwrap_or_default()
});

/// One probe's result as the settings page reads it. `latency_ms` is
/// only there when the service was actually called.
fn probe(ok: bool, detail: impl Into<String>, latency_ms: Option<u64>) -> Value {
    match latency_ms {
        Some(latency_ms) => json!({ "ok": ok, "detail": detail.into(), "latency_ms": latency_ms }),
        None => json!({ "ok": ok, "detail": detail.into() }),
    }
}

fn elapsed_ms(started: Instant) -> u64 {
    started.elapsed().as_millis() as u64
}

/// Run one call and turn whatever happened into a line for the page,
/// giving up on it after `PROBE_LIMIT`.
async fn timed<T>(call: impl Future<Output = AppResult<T>>) -> Result<T, String> {
    match tokio::time::timeout(PROBE_LIMIT, call).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err(format!("{} 秒内没有应答", PROBE_LIMIT.as_secs())),
    }
}

/// One text-embedding service after being asked for a vector.
struct EmbeddingProbe {
    cfg: EmbeddingConfig,
    /// Set when a vector came back.
    dims: Option<usize>,
    ok: bool,
    latency_ms: u64,
    detail: String,
}

impl EmbeddingProbe {
    fn into_json(self) -> Value {
        json!({ "ok": self.ok, "detail": self.detail, "latency_ms": self.latency_ms })
    }
}

/// Ask every configured service for the one thing this program asks of
/// it, through the same call the feature itself makes. A green badge
/// then means "a chat will get an answer", not "an address was typed".
/// A service without an address is `null`: it gets no badge.
pub async fn probe_services(state: &AppState) -> Value {
    let (llm, index, mut search, ocr, image) = tokio::join!(
        probe_llm(state),
        probe_embedding(state, false),
        probe_embedding(state, true),
        probe_ocr(state),
        probe_image_embedding(state),
    );
    if let (Some(index), Some(search)) = (&index, &mut search) {
        if index.ok && search.ok {
            // A query vector is only comparable with the stored ones when
            // the same model produced both.
            match (index.dims, search.dims) {
                (Some(a), Some(b)) if a != b => {
                    search.ok = false;
                    search.detail = format!(
                        "它返回 {b} 维向量，建索引用的是 {a} 维：不是同一个模型，搜出来的结果对不上。请把 Search 换成建索引的那个模型"
                    );
                }
                _ if index.cfg.model != search.cfg.model => {
                    search.detail.push_str("（模型名和 Index 的不同，请确认是同一个模型）");
                }
                _ => {}
            }
        }
    }
    json!({
        "llm": llm,
        "embedding": index.map(EmbeddingProbe::into_json),
        "embedding_search": search.map(EmbeddingProbe::into_json),
        "ocr": ocr,
        "image_embedding": image,
    })
}

async fn probe_llm(state: &AppState) -> Value {
    let Ok(Some(cfg)) = state.main_llm_provider() else {
        return Value::Null;
    };
    // The shortest exchange there is: one token of a one-word reply.
    let body = json!({ "messages": [{"role": "user", "content": "ping"}], "max_tokens": 1 });
    let started = Instant::now();
    match timed(chat_completion_value(state, body, Some(cfg.clone()))).await {
        Ok(_) => probe(true, format!("{} @ {}", cfg.model, cfg.base_url), Some(elapsed_ms(started))),
        Err(e) => probe(false, e, Some(elapsed_ms(started))),
    }
}

/// Probe one role of the text-embedding service. The Search role yields
/// nothing when it resolves to the same provider as Index, because the
/// other probe already covered it.
async fn probe_embedding(state: &AppState, search: bool) -> Option<EmbeddingProbe> {
    let cfg = match if search {
        state.search_embedding_config()
    } else {
        state.index_embedding_config()
    } {
        Ok(Some(cfg)) => cfg,
        _ => return None,
    };
    if search {
        let index = state.index_embedding_config().ok().flatten();
        if index.is_some_and(|index| same_service(&index, &cfg)) {
            return None;
        }
    }
    let started = Instant::now();
    let result = embed_with(state, &cfg, &["测试".to_string()]).await;
    let latency_ms = elapsed_ms(started);
    Some(match result {
        Ok(vectors) => {
            let dims = vectors.first().map_or(0, |v| v.len());
            let detail = format!("{dims} 维 · {} @ {}", cfg.model, cfg.base_url);
            EmbeddingProbe {
                cfg,
                dims: Some(dims),
                ok: true,
                latency_ms,
                detail,
            }
        }
        Err(e) => EmbeddingProbe {
            cfg,
            dims: None,
            ok: false,
            latency_ms,
            detail: e.to_string(),
        },
    })
}

fn same_service(a: &EmbeddingConfig, b: &EmbeddingConfig) -> bool {
    fn root(url: &str) -> &str {
        url.trim().trim_end_matches('/')
    }
    root(&a.base_url) == root(&b.base_url) && a.model.trim() == b.model.trim()
}

async fn probe_ocr(state: &AppState) -> Value {
    let base = ocr_base(state);
    if base.is_empty() {
        return Value::Null;
    }
    let started = Instant::now();
    match timed(ocr_image(state, &PROBE_IMAGE)).await {
        // The picture says "TEST 123". Quoting what came back shows at a
        // glance whether the service read it or merely answered.
        Ok(text) => {
            let text: String = text.chars().take(40).collect();
            let read = if text.trim().is_empty() {
                format!("应答正常，但没有读出图片上的字 · {base}")
            } else {
                format!("读出「{text}」 · {base}")
            };
            probe(true, read, Some(elapsed_ms(started)))
        }
        Err(e) => probe(false, e, Some(elapsed_ms(started))),
    }
}

async fn probe_image_embedding(state: &AppState) -> Value {
    let base = image_embedding_base(state);
    if base.is_empty() {
        return Value::Null;
    }
    let started = Instant::now();
    // Both halves of "search pictures with a sentence": the picture side
    // and the sentence side. They only work together when they produce
    // vectors of the same size.
    let (picture, sentence) = tokio::join!(
        timed(embed_image(state, &PROBE_IMAGE)),
        timed(embed_image_text(state, "测试"))
    );
    let latency_ms = elapsed_ms(started);
    let result = match (picture, sentence) {
        (Ok(picture), Ok(sentence)) if picture.len() != sentence.len() => Err(format!(
            "图片是 {} 维向量，文字是 {} 维：两边对不上，以文搜图没法工作",
            picture.len(),
            sentence.len()
        )),
        (Ok(picture), Ok(_)) => Ok(format!("{} 维 · {base}", picture.len())),
        (Err(e), _) | (_, Err(e)) => Err(e),
    };
    match result {
        Ok(detail) => probe(true, detail, Some(latency_ms)),
        Err(e) => probe(false, e, Some(latency_ms)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_probe_picture_is_a_png() {
        assert!(PROBE_IMAGE.starts_with(b"\x89PNG\r\n\x1a\n"), "probe image did not decode");
    }
}
