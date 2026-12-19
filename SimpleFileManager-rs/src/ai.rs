use crate::error::{AppError, AppResult};
use crate::state::{AppState, EmbeddingConfig, LlmConfig};
use base64::Engine;
use futures_util::StreamExt;
use serde_json::{json, Value};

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

pub async fn embed_texts(state: &AppState, texts: &[String]) -> AppResult<Vec<Vec<f32>>> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    let Some(cfg) = state.current_embedding_config()? else {
        return Err(AppError::ServiceUnavailable(
            "还没有配置向量服务：可以在「设置 → 模型服务」里添加一个".into(),
        ));
    };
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

pub async fn embed_text(state: &AppState, text: &str) -> AppResult<Vec<f32>> {
    let mut out = embed_texts(state, &[text.to_string()]).await?;
    out.pop()
        .ok_or_else(|| AppError::ServiceUnavailable("embedding 返回了空向量".into()))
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

pub async fn ocr_image(state: &AppState, image: &[u8]) -> AppResult<String> {
    let base = state.cfg.ocr_base_url.trim();
    if base.is_empty() {
        return Err(AppError::ServiceUnavailable(
            "还没有配置 OCR 服务".into(),
        ));
    }
    let url = format!("{}/ocr", base.trim_end_matches('/'));
    let payload = json!({
        "image_base64": base64::engine::general_purpose::STANDARD.encode(image),
        "lang": "ch",
    });
    let mut request = state.http.post(&url).json(&payload);
    if !state.cfg.ocr_api_key.trim().is_empty() {
        request = request.bearer_auth(&state.cfg.ocr_api_key);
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
    Ok(body
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string())
}

pub async fn embed_image(state: &AppState, image: &[u8]) -> AppResult<Vec<f32>> {
    let base = state.cfg.image_embedding_base_url.trim();
    if base.is_empty() {
        return Err(AppError::ServiceUnavailable(
            "还没有配置图片向量服务：以文搜图需要一个图片 embedding 服务，由部署的人在服务端设置 IMAGE_EMBEDDING_BASE_URL 后重启".into(),
        ));
    }
    let marker = image_marker(state).await?;
    let url = format!("{}/embeddings", base.trim_end_matches('/'));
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

async fn image_marker(state: &AppState) -> AppResult<String> {
    let base = state
        .cfg
        .image_embedding_base_url
        .trim()
        .trim_end_matches('/');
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
    let base = state.cfg.image_embedding_base_url.trim();
    if base.is_empty() {
        return Err(AppError::ServiceUnavailable(
            "还没有配置图片向量服务：以文搜图需要一个图片 embedding 服务，由部署的人在服务端设置 IMAGE_EMBEDDING_BASE_URL 后重启".into(),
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

pub fn service_health(state: &AppState) -> Value {
    let llm = state.main_llm_provider().ok().flatten();
    let embedding = state.current_embedding_config().ok().flatten();
    json!({
        "llm": {
            "ok": llm.is_some(),
            "detail": llm.map(|c| format!("{} @ {}", c.model, c.base_url)).unwrap_or_else(|| "未配置".into()),
        },
        "embedding": {
            "ok": embedding.is_some(),
            "detail": embedding.map(|c: EmbeddingConfig| format!("{} @ {}", c.model, c.base_url)).unwrap_or_else(|| "未配置".into()),
        },
        "ocr": {
            "ok": !state.cfg.ocr_base_url.trim().is_empty(),
            "detail": if state.cfg.ocr_base_url.trim().is_empty() { "未配置".to_string() } else { state.cfg.ocr_base_url.clone() },
        },
        "image_embedding": {
            "ok": !state.cfg.image_embedding_base_url.trim().is_empty(),
            "detail": if state.cfg.image_embedding_base_url.trim().is_empty() { "未配置".to_string() } else { state.cfg.image_embedding_base_url.clone() },
        },
    })
}
