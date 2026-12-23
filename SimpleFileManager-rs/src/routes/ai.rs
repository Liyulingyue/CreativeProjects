use crate::error::{AppError, AppResult};
use crate::models::AuthUser;
use crate::models::*;
use crate::state::AppState;
use crate::util::*;
use axum::body::Body;
use axum::extract::{Extension, Multipart, Path as AxumPath, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use bytes::Bytes;
use futures_util::stream;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;


static IMAGE_RUNNING: AtomicBool = AtomicBool::new(false);
static IMAGE_PAUSED: AtomicBool = AtomicBool::new(false);
static OCR_RUNNING: AtomicBool = AtomicBool::new(false);
static OCR_PAUSED: AtomicBool = AtomicBool::new(false);

fn vector_blob(vector: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vector.len() * 4);
    for value in vector {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

fn sse_frame(event: &str, data: Value) -> Bytes {
    Bytes::from(format!("event: {event}\ndata: {data}\n\n"))
}

fn sse_response(frames: Vec<Bytes>) -> Response {
    let body = Body::from_stream(stream::iter(
        frames.into_iter().map(Ok::<Bytes, std::io::Error>),
    ));
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .header(header::CONNECTION, "keep-alive")
        .body(body)
        .unwrap()
}

// ---- providers -------------------------------------------------------

fn provider_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<LlmProvider> {
    Ok(LlmProvider {
        id: row.get(0)?,
        name: row.get(1)?,
        base_url: row.get(2)?,
        model: row.get(3)?,
        api_key: row.get(4)?,
        is_main: row.get::<_, i64>(5)? != 0,
        max_tokens: row.get(6)?,
        reasoning_budget: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

const PROVIDER_SELECT: &str = "SELECT id, name, base_url, model, api_key, is_main, max_tokens, reasoning_budget, created_at, updated_at FROM llm_providers";

pub async fn providers_list(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Vec<LlmProvider>>> {
    crate::auth::ensure_admin(&user)?;
    let rows = state.db.call_sync(|conn| {
        let mut stmt = conn.prepare(&format!("{PROVIDER_SELECT} ORDER BY created_at ASC"))?;
        let rows = stmt
            .query_map([], provider_from_row)?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct ProviderCreate {
    pub name: String,
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub max_tokens: Option<i64>,
    #[serde(default = "default_reasoning_budget")]
    pub reasoning_budget: i64,
}

fn default_reasoning_budget() -> i64 {
    1024
}

pub async fn providers_create(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<ProviderCreate>,
) -> AppResult<Json<LlmProvider>> {
    crate::auth::ensure_admin(&user)?;
    let id = random_hex(16);
    let now = now_millis();
    let id_for_db = id.clone();
    state.db.call_sync(move |conn| {
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM llm_providers", [], |row| row.get(0))?;
        conn.execute(
            "INSERT INTO llm_providers (id, name, base_url, model, api_key, is_main, max_tokens, reasoning_budget, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
            rusqlite::params![
                id_for_db,
                req.name,
                req.base_url,
                req.model,
                req.api_key,
                if count == 0 { 1 } else { 0 },
                req.max_tokens,
                req.reasoning_budget,
                now
            ],
        )?;
        Ok(())
    })?;
    let provider =
        get_provider(&state, &id)?.ok_or_else(|| AppError::internal("创建后读不到 provider"))?;
    Ok(Json(provider))
}

fn get_provider(state: &AppState, id: &str) -> AppResult<Option<LlmProvider>> {
    state.db.call_sync(|conn| {
        let row = conn
            .query_row(
                &format!("{PROVIDER_SELECT} WHERE id = ?1"),
                [id],
                provider_from_row,
            )
            .ok();
        Ok(row)
    })
}

pub async fn providers_update(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(id): AxumPath<String>,
    Json(patch): Json<Value>,
) -> AppResult<Json<LlmProvider>> {
    crate::auth::ensure_admin(&user)?;
    let current = get_provider(&state, &id)?
        .ok_or_else(|| AppError::NotFound("找不到这个 provider".into()))?;
    let name = patch
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(&current.name)
        .to_string();
    let base_url = patch
        .get("base_url")
        .and_then(|v| v.as_str())
        .unwrap_or(&current.base_url)
        .to_string();
    let model = patch
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or(&current.model)
        .to_string();
    let api_key = patch
        .get("api_key")
        .and_then(|v| v.as_str())
        .unwrap_or(&current.api_key)
        .to_string();
    let max_tokens = patch
        .get("max_tokens")
        .map(|v| v.as_i64())
        .unwrap_or(current.max_tokens);
    let reasoning_budget = patch
        .get("reasoning_budget")
        .and_then(|v| v.as_i64())
        .unwrap_or(current.reasoning_budget);
    let is_main = patch.get("is_main").and_then(|v| v.as_bool());
    let now = now_millis();
    let id_for_db = id.clone();
    state.db.call_sync(move |conn| {
        if is_main == Some(true) {
            conn.execute("UPDATE llm_providers SET is_main = 0", [])?;
        }
        conn.execute(
            "UPDATE llm_providers SET name = ?1, base_url = ?2, model = ?3, api_key = ?4,
             max_tokens = ?5, reasoning_budget = ?6,
             is_main = COALESCE(?7, is_main), updated_at = ?8 WHERE id = ?9",
            rusqlite::params![
                name,
                base_url,
                model,
                api_key,
                max_tokens,
                reasoning_budget,
                is_main.map(|v| if v { 1 } else { 0 }),
                now,
                id_for_db
            ],
        )?;
        Ok(())
    })?;
    let provider = get_provider(&state, &id)?
        .ok_or_else(|| AppError::NotFound("找不到这个 provider".into()))?;
    Ok(Json(provider))
}

pub async fn providers_delete(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    state.db.call_sync(move |conn| {
        let was_main: i64 = conn
            .query_row("SELECT is_main FROM llm_providers WHERE id = ?1", [&id], |row| row.get(0))
            .unwrap_or(0);
        conn.execute("DELETE FROM llm_providers WHERE id = ?1", [&id])?;
        if was_main != 0 {
            conn.execute(
                "UPDATE llm_providers SET is_main = 1 WHERE id = (SELECT id FROM llm_providers ORDER BY created_at ASC LIMIT 1)",
                [],
            )?;
        }
        Ok(())
    })?;
    Ok(Json(json!({"success": true})))
}

pub async fn providers_set_main(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(id): AxumPath<String>,
) -> AppResult<Json<LlmProvider>> {
    crate::auth::ensure_admin(&user)?;
    let id_for_db = id.clone();
    state.db.call_sync(move |conn| {
        conn.execute("UPDATE llm_providers SET is_main = 0", [])?;
        let changed = conn.execute(
            "UPDATE llm_providers SET is_main = 1 WHERE id = ?1",
            [&id_for_db],
        )?;
        if changed == 0 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(())
    })?;
    let provider = get_provider(&state, &id)?
        .ok_or_else(|| AppError::NotFound("找不到这个 provider".into()))?;
    Ok(Json(provider))
}

// ---- embedding providers --------------------------------------------

fn embedding_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<EmbeddingProvider> {
    Ok(EmbeddingProvider {
        id: row.get(0)?,
        name: row.get(1)?,
        base_url: row.get(2)?,
        model: row.get(3)?,
        dim: row.get(4)?,
        api_key: row.get(5)?,
        is_index: row.get::<_, i64>(6)? != 0,
        is_search: row.get::<_, i64>(7)? != 0,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

const EMBEDDING_SELECT: &str = "SELECT id, name, base_url, model, dim, api_key, is_index, is_search, created_at, updated_at FROM embedding_providers";

pub async fn embedding_providers_list(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Vec<EmbeddingProvider>>> {
    crate::auth::ensure_admin(&user)?;
    let rows = state.db.call_sync(|conn| {
        let mut stmt = conn.prepare(&format!("{EMBEDDING_SELECT} ORDER BY created_at ASC"))?;
        let rows = stmt
            .query_map([], embedding_from_row)?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct EmbeddingCreate {
    pub name: String,
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_dim")]
    pub dim: String,
}

fn default_dim() -> String {
    "AUTO".into()
}

pub async fn embedding_providers_create(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<EmbeddingCreate>,
) -> AppResult<Json<EmbeddingProvider>> {
    crate::auth::ensure_admin(&user)?;
    let id = random_hex(16);
    let now = now_millis();
    let id_for_db = id.clone();
    state.db.call_sync(move |conn| {
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM embedding_providers", [], |row| row.get(0))?;
        conn.execute(
            "INSERT INTO embedding_providers (id, name, base_url, model, dim, api_key, is_index, is_search, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?8)",
            rusqlite::params![
                id_for_db,
                req.name,
                req.base_url,
                req.model,
                req.dim,
                req.api_key,
                if count == 0 { 1 } else { 0 },
                now
            ],
        )?;
        Ok(())
    })?;
    let provider = get_embedding(&state, &id)?
        .ok_or_else(|| AppError::internal("创建后读不到 embedding provider"))?;
    Ok(Json(provider))
}

fn get_embedding(state: &AppState, id: &str) -> AppResult<Option<EmbeddingProvider>> {
    state.db.call_sync(|conn| {
        let row = conn
            .query_row(
                &format!("{EMBEDDING_SELECT} WHERE id = ?1"),
                [id],
                embedding_from_row,
            )
            .ok();
        Ok(row)
    })
}

pub async fn embedding_providers_update(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(id): AxumPath<String>,
    Json(patch): Json<Value>,
) -> AppResult<Json<EmbeddingProvider>> {
    crate::auth::ensure_admin(&user)?;
    let current = get_embedding(&state, &id)?
        .ok_or_else(|| AppError::NotFound("找不到这个 embedding provider".into()))?;
    let name = patch
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(&current.name)
        .to_string();
    let base_url = patch
        .get("base_url")
        .and_then(|v| v.as_str())
        .unwrap_or(&current.base_url)
        .to_string();
    let model = patch
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or(&current.model)
        .to_string();
    let dim = patch
        .get("dim")
        .and_then(|v| v.as_str())
        .unwrap_or(&current.dim)
        .to_string();
    let api_key = patch
        .get("api_key")
        .and_then(|v| v.as_str())
        .unwrap_or(&current.api_key)
        .to_string();
    let is_index = patch.get("is_index").and_then(|v| v.as_bool());
    let is_search = patch.get("is_search").and_then(|v| v.as_bool());
    let now = now_millis();
    let id_for_db = id.clone();
    state.db.call_sync(move |conn| {
        if is_index == Some(true) {
            conn.execute("UPDATE embedding_providers SET is_index = 0", [])?;
        }
        if is_search == Some(true) {
            conn.execute("UPDATE embedding_providers SET is_search = 0", [])?;
        }
        conn.execute(
            "UPDATE embedding_providers SET name = ?1, base_url = ?2, model = ?3, dim = ?4,
             api_key = ?5, is_index = COALESCE(?6, is_index), is_search = COALESCE(?7, is_search),
             updated_at = ?8 WHERE id = ?9",
            rusqlite::params![
                name,
                base_url,
                model,
                dim,
                api_key,
                is_index.map(|v| if v { 1 } else { 0 }),
                is_search.map(|v| if v { 1 } else { 0 }),
                now,
                id_for_db
            ],
        )?;
        Ok(())
    })?;
    let provider = get_embedding(&state, &id)?
        .ok_or_else(|| AppError::NotFound("找不到这个 embedding provider".into()))?;
    Ok(Json(provider))
}

pub async fn embedding_providers_delete(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    state.db.call_sync(move |conn| {
        let was_index: i64 = conn
            .query_row("SELECT is_index FROM embedding_providers WHERE id = ?1", [&id], |row| row.get(0))
            .unwrap_or(0);
        conn.execute("DELETE FROM embedding_providers WHERE id = ?1", [&id])?;
        if was_index != 0 {
            conn.execute(
                "UPDATE embedding_providers SET is_index = 1 WHERE id = (SELECT id FROM embedding_providers ORDER BY created_at ASC LIMIT 1)",
                [],
            )?;
        }
        Ok(())
    })?;
    Ok(Json(json!({"success": true})))
}

// ---- chat history ----------------------------------------------------

fn session_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ChatSession> {
    Ok(ChatSession {
        id: row.get(0)?,
        title: row.get(1)?,
        session_type: row.get(2)?,
        updated_at: row.get(3)?,
        provider_id: row.get(4)?,
        owner: row.get(5)?,
        messages: None,
    })
}

fn messages_for(state: &AppState, session_id: &str) -> AppResult<Vec<ChatMessage>> {
    state.db.call_sync(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, session_id, role, content, reasoning, activity, sources, timestamp,
                    ttft_ms, total_ms, tokens, tps, use_fast, provider_id
             FROM chat_messages WHERE session_id = ?1 ORDER BY timestamp ASC",
        )?;
        let rows = stmt
            .query_map([session_id], |row| {
                let activity_text: String = row.get(5)?;
                let sources_text: Option<String> = row.get(6)?;
                Ok(ChatMessage {
                    id: row.get(0)?,
                    session_id: row.get(1)?,
                    role: row.get(2)?,
                    content: row.get(3)?,
                    reasoning: row.get(4)?,
                    activity: serde_json::from_str(&activity_text).unwrap_or_else(|_| json!([])),
                    sources: sources_text.and_then(|s| serde_json::from_str(&s).ok()),
                    timestamp: row.get(7)?,
                    ttft_ms: row.get(8)?,
                    total_ms: row.get(9)?,
                    tokens: row.get(10)?,
                    tps: row.get(11)?,
                    use_fast: row.get::<_, i64>(12)? != 0,
                    provider_id: row.get(13)?,
                })
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })
}

#[derive(Deserialize)]
pub struct SessionsQuery {
    #[serde(default)]
    pub session_type: Option<String>,
}

pub async fn chat_sessions_list(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<SessionsQuery>,
) -> AppResult<Json<Value>> {
    let owner = user.username.clone();
    let sessions: Vec<ChatSession> = state.db.call_sync(move |conn| {
        let rows = if let Some(session_type) = q.session_type {
            let mut stmt = conn.prepare(
                "SELECT id, title, session_type, updated_at, provider_id, owner
                 FROM chat_sessions WHERE owner = ?1 AND session_type = ?2
                 ORDER BY updated_at DESC",
            )?;
            let rows = stmt
                .query_map(rusqlite::params![owner, session_type], session_from_row)?
                .filter_map(Result::ok)
                .collect();
            rows
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, title, session_type, updated_at, provider_id, owner
                 FROM chat_sessions WHERE owner = ?1 ORDER BY updated_at DESC",
            )?;
            let rows = stmt
                .query_map([owner], session_from_row)?
                .filter_map(Result::ok)
                .collect();
            rows
        };
        Ok(rows)
    })?;
    let mut out = Vec::new();
    for mut session in sessions {
        session.messages = Some(messages_for(&state, &session.id)?);
        out.push(session);
    }
    let current = out.first().map(|s| s.id.clone());
    Ok(Json(json!({
        "sessions": out,
        "current_session_id": current,
    })))
}

#[derive(Deserialize)]
pub struct CreateSessionRequest {
    #[serde(default = "default_session_type")]
    pub session_type: String,
}

fn default_session_type() -> String {
    "chat".into()
}

pub async fn chat_sessions_create(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<CreateSessionRequest>,
) -> AppResult<Json<ChatSession>> {
    let id = random_hex(16);
    let now = now_millis();
    let owner = user.username.clone();
    let provider_id = state.main_llm_provider()?;
    let provider_id = provider_id.and_then(|_| {
        state
            .db
            .call_sync(|conn| {
                let row = conn
                    .query_row(
                        "SELECT id FROM llm_providers WHERE is_main = 1",
                        [],
                        |row| row.get::<_, String>(0),
                    )
                    .ok();
                Ok(row)
            })
            .ok()
            .flatten()
    });
    let id_for_db = id.clone();
    let session_type = req.session_type.clone();
    state.db.call_sync(move |conn| {
        conn.execute(
            "INSERT INTO chat_sessions (id, title, session_type, updated_at, provider_id, owner)
             VALUES (?1, '', ?2, ?3, ?4, ?5)",
            rusqlite::params![id_for_db, session_type, now, provider_id, owner],
        )?;
        Ok(())
    })?;
    Ok(Json(ChatSession {
        id,
        title: String::new(),
        session_type: req.session_type,
        updated_at: now,
        provider_id: None,
        owner: user.username,
        messages: Some(Vec::new()),
    }))
}

/// Whether `session_id` is a conversation that belongs to `user`.
///
/// Messages are keyed by the session only. Every route that adds,
/// renames or removes them therefore has to check the session's owner
/// first, or anybody who learns a session id -- they are not secret --
/// can write into or wipe somebody else's conversation.
fn own_session(state: &AppState, user: &AuthUser, session_id: &str) -> AppResult<bool> {
    let owner = user.username.clone();
    let session_id = session_id.to_string();
    state.db.call_sync(move |conn| {
        let n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM chat_sessions WHERE id = ?1 AND owner = ?2",
            rusqlite::params![session_id, owner],
            |row| row.get(0),
        )?;
        Ok(n > 0)
    })
}

fn require_own_session(state: &AppState, user: &AuthUser, session_id: &str) -> AppResult<()> {
    if own_session(state, user, session_id)? {
        Ok(())
    } else {
        Err(AppError::NotFound("找不到这个对话".into()))
    }
}

pub async fn chat_sessions_delete(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    require_own_session(&state, &user, &id)?;
    let owner = user.username.clone();
    state.db.call_sync(move |conn| {
        conn.execute("DELETE FROM chat_messages WHERE session_id = ?1", [&id])?;
        conn.execute(
            "DELETE FROM chat_sessions WHERE id = ?1 AND owner = ?2",
            rusqlite::params![id, owner],
        )?;
        Ok(())
    })?;
    Ok(Json(json!({"success": true})))
}

#[derive(Deserialize)]
pub struct TitleRequest {
    pub title: String,
}

pub async fn chat_sessions_title(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<TitleRequest>,
) -> AppResult<Json<Value>> {
    require_own_session(&state, &user, &id)?;
    state.db.call_sync(move |conn| {
        conn.execute(
            "UPDATE chat_sessions SET title = ?1 WHERE id = ?2",
            rusqlite::params![req.title, id],
        )?;
        Ok(())
    })?;
    Ok(Json(json!({"success": true})))
}

#[derive(Deserialize)]
pub struct MessageRequest {
    pub session_id: String,
    pub role: String,
    pub content: String,
    #[serde(default)]
    pub reasoning: String,
    #[serde(default)]
    pub activity: Value,
    #[serde(default)]
    pub sources: Option<Value>,
    #[serde(default)]
    pub ttft_ms: i64,
    #[serde(default)]
    pub total_ms: i64,
    #[serde(default)]
    pub tokens: i64,
    #[serde(default)]
    pub tps: f64,
    #[serde(default)]
    pub provider_id: Option<String>,
}

pub async fn chat_messages_add(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<MessageRequest>,
) -> AppResult<Json<ChatMessage>> {
    require_own_session(&state, &user, &req.session_id)?;
    let id = random_hex(16);
    let now = now_millis();
    let activity = if req.activity.is_null() {
        json!([])
    } else {
        req.activity
    };
    let activity_text = activity.to_string();
    let sources_text = req.sources.as_ref().map(|v| v.to_string());
    let id_for_db = id.clone();
    let session_id = req.session_id.clone();
    let role = req.role.clone();
    let content = req.content.clone();
    let reasoning = req.reasoning.clone();
    let provider_id = req.provider_id.clone();
    let ttft = req.ttft_ms;
    let total = req.total_ms;
    let tokens = req.tokens;
    let tps = req.tps;
    state.db.call_sync(move |conn| {
        conn.execute(
            "INSERT INTO chat_messages (id, session_id, role, content, reasoning, activity, sources,
             timestamp, ttft_ms, total_ms, tokens, tps, use_fast, provider_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 0, ?13)",
            rusqlite::params![
                id_for_db,
                session_id,
                role,
                content,
                reasoning,
                activity_text,
                sources_text,
                now,
                ttft,
                total,
                tokens,
                tps,
                provider_id
            ],
        )?;
        conn.execute(
            "UPDATE chat_sessions SET updated_at = ?1 WHERE id = ?2",
            rusqlite::params![now, session_id],
        )?;
        Ok(())
    })?;
    Ok(Json(ChatMessage {
        id,
        session_id: req.session_id,
        role: req.role,
        content: req.content,
        reasoning: req.reasoning,
        activity,
        sources: req.sources,
        timestamp: now,
        ttft_ms: req.ttft_ms,
        total_ms: req.total_ms,
        tokens: req.tokens,
        tps: req.tps,
        use_fast: false,
        provider_id: req.provider_id,
    }))
}

// ---- agent -----------------------------------------------------------

fn skills_state_path(state: &AppState) -> std::path::PathBuf {
    state.cfg.data_dir.join("skills.json")
}

fn default_skills_state() -> Value {
    json!({
        "master": false,
        "skills": {
            "organize": {
                "id": "organize",
                "label": "整理文件",
                "description": "按类型、日期整理杂乱的目录",
                "instruction": "整理文件的方法：\n1. 先用 list_directory 看清目录结构\n2. 按文件类型或修改日期分组（图片、文档、视频等）\n3. 必要时用 create_folder 创建子目录\n4. 用 move_file 把文件移入对应目录\n5. 每一步都告诉用户你做了什么\n永远不要未经用户确认就删除任何文件。",
                "enabled": true,
                "builtin": true
            },
            "deduplicate": {
                "id": "deduplicate",
                "label": "去重清理",
                "description": "找出重复文件并清理多余副本",
                "instruction": "去重的方法：\n1. 用 list_directory 或 search_content 扫描目录\n2. 用 file_info 对比大小和修改时间\n3. 列出重复文件让用户确认\n4. 确认后用 delete_file 删除多余副本\n删除前必须得到用户明确同意。",
                "enabled": true,
                "builtin": true
            },
            "summarize": {
                "id": "summarize",
                "label": "内容摘要",
                "description": "总结一个文件或目录的内容",
                "instruction": "总结内容的方法：\n1. 先 list_directory 了解目录下有哪些文件\n2. read_file 读取关键文件\n3. 用简洁的中文给用户一个总结",
                "enabled": true,
                "builtin": true
            },
            "find_old": {
                "id": "find_old",
                "label": "旧文件搜寻",
                "description": "按时间、名称等条件搜寻老旧文件",
                "instruction": "找旧文件的方法：\n1. 用 list_directory 或 search_content 缩小范围\n2. 用 file_info 查看修改时间\n3. 帮用户定位很久没动过的文件或特定时间段的文件\n按修改时间排序展示结果。",
                "enabled": false,
                "builtin": true
            }
        },
        "tools": {
            "write_file": {"enabled": true, "executable": true},
            "create_folder": {"enabled": true, "executable": true},
            "move_file": {"enabled": true, "executable": true},
            "delete_file": {"enabled": true, "executable": true},
            "copy_file": {"enabled": true, "executable": true},
            "run_command": {"enabled": true, "executable": true}
        }
    })
}

fn load_skills_state(state: &AppState) -> Value {
    let mut value = std::fs::read_to_string(skills_state_path(state))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or_else(default_skills_state);
    let defaults = default_skills_state();
    if value.get("master").is_none() {
        value["master"] = json!(false);
    }
    if value.get("skills").is_none() {
        value["skills"] = json!({});
    }
    if let Some(builtins) = defaults["skills"].as_object() {
        for (id, skill) in builtins {
            if value["skills"].get(id).is_none() {
                value["skills"][id] = skill.clone();
            }
        }
    }
    if value.get("tools").is_none() {
        value["tools"] = defaults["tools"].clone();
    } else if let Some(tools) = defaults["tools"].as_object() {
        for (name, tool) in tools {
            if value["tools"].get(name).is_none() {
                value["tools"][name] = tool.clone();
            }
        }
    }
    value
}

fn save_skills_state(state: &AppState, value: &Value) -> AppResult<()> {
    let path = skills_state_path(state);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_string_pretty(value).map_err(AppError::internal)?,
    )?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

fn skills_master_enabled(state: &AppState) -> bool {
    load_skills_state(state)
        .get("master")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

fn skills_tool_config(state: &AppState, name: &str) -> (bool, bool) {
    let value = load_skills_state(state);
    let enabled = value
        .pointer(&format!("/tools/{name}/enabled"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let executable = value
        .pointer(&format!("/tools/{name}/executable"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    (enabled, executable)
}

fn skill_json(id: &str, skill: &Value) -> Value {
    json!({
        "id": id,
        "label": skill.get("label").and_then(|v| v.as_str()).unwrap_or(id),
        "description": skill.get("description").and_then(|v| v.as_str()).unwrap_or(""),
        "instruction": skill.get("instruction").and_then(|v| v.as_str()).unwrap_or(""),
        "enabled": skill.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
        "builtin": skill.get("builtin").and_then(|v| v.as_bool()).unwrap_or(false),
        "source": if skill.get("builtin").and_then(|v| v.as_bool()).unwrap_or(false) { "builtin" } else { "inline" },
    })
}

fn enabled_skill_instructions(state: &AppState) -> String {
    if !skills_master_enabled(state) {
        return String::new();
    }
    let value = load_skills_state(state);
    let mut parts = Vec::new();
    if let Some(skills) = value.get("skills").and_then(|v| v.as_object()) {
        for (id, skill) in skills {
            let enabled = skill
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let instruction = skill
                .get("instruction")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if enabled && !instruction.trim().is_empty() {
                let label = skill.get("label").and_then(|v| v.as_str()).unwrap_or(id);
                parts.push(format!(
                    "【{label}】
{instruction}"
                ));
            }
        }
    }
    let text = parts.join(
        "

",
    );
    text.chars().take(8000).collect()
}

pub async fn agent_tools(Extension(_user): Extension<AuthUser>) -> Json<Value> {
    let definitions = agent_tool_definitions();
    let names: Vec<String> = definitions
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    item.pointer("/function/name")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                })
                .collect()
        })
        .unwrap_or_default();
    let display = json!([
        {
            "name": "list_directory",
            "risk_label": "只读",
            "display": {
                "title": "列出目录",
                "summary": "列出一个目录下的文件和子目录",
                "risk": "read",
                "params": {"path": "目录路径"}
            }
        },
        {
            "name": "read_file",
            "risk_label": "只读",
            "display": {
                "title": "读取文件",
                "summary": "读取文本或文档文件的内容",
                "risk": "read",
                "params": {"path": "文件路径", "limit": "最多读取字符数"}
            }
        },
        {
            "name": "find_files",
            "risk_label": "只读",
            "display": {
                "title": "按名字找文件",
                "summary": "按文件名做不区分大小写的子串匹配",
                "risk": "read",
                "params": {"pattern": "文件名关键词"}
            }
        },
        {
            "name": "search_content",
            "risk_label": "只读",
            "display": {
                "title": "按内容搜索",
                "summary": "按文件内容搜索，返回命中的路径和片段",
                "risk": "read",
                "params": {"pattern": "要搜索的文字"}
            }
        },
        {
            "name": "semantic_search",
            "risk_label": "只读",
            "display": {
                "title": "语义检索",
                "summary": "按意思找文件，而不只是关键词",
                "risk": "read",
                "params": {"query": "要查找的意思", "top_k": "返回条数"}
            }
        },
        {
            "name": "file_info",
            "risk_label": "只读",
            "display": {
                "title": "文件信息",
                "summary": "查看文件大小、修改时间、类型",
                "risk": "read",
                "params": {"path": "文件路径"}
            }
        },
        {
            "name": "search_images",
            "risk_label": "只读",
            "display": {
                "title": "以文搜图",
                "summary": "用一句话描述要找的图片",
                "risk": "read",
                "params": {"query": "图片描述", "top_k": "返回条数"}
            }
        },
        {
            "name": "find_similar_images",
            "risk_label": "只读",
            "display": {
                "title": "找相似图片",
                "summary": "找和某张图片相似的其他图片",
                "risk": "read",
                "params": {"path": "参考图片路径", "top_k": "返回条数"}
            }
        },
        {
            "name": "submit_plan",
            "risk_label": "需审批",
            "display": {
                "title": "提交整理计划",
                "summary": "提交一份待用户审批的文件整理计划",
                "risk": "approval",
                "params": {"title": "计划标题", "summary": "计划说明", "actions": "动作列表"}
            }
        }
    ]);
    Json(json!({
        "tools": names,
        "definitions": definitions,
        "display": display,
        "skills": [],
    }))
}

#[derive(Deserialize)]
pub struct AgentRequest {
    pub message: String,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub provider_id: Option<String>,
}

fn estimate_tokens(text: &str) -> usize {
    let mut cjk = 0usize;
    let mut other = 0usize;
    for ch in text.chars() {
        if (ch as u32) >= 0x2E80 {
            cjk += 1;
        } else {
            other += 1;
        }
    }
    other / 4 + cjk + 1
}

fn estimate_messages_tokens(messages: &[Value]) -> usize {
    messages
        .iter()
        .map(|message| {
            let content = message
                .get("content")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let tool_calls = message
                .get("tool_calls")
                .map(|v| v.to_string())
                .unwrap_or_default();
            estimate_tokens(content) + estimate_tokens(&tool_calls)
        })
        .sum()
}

async fn summarize_older(
    state: &AppState,
    provider: Option<crate::state::LlmConfig>,
    older: &[Value],
) -> String {
    let text = older
        .iter()
        .map(|message| {
            let role = message
                .get("role")
                .and_then(|v| v.as_str())
                .unwrap_or("user");
            let content = message
                .get("content")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            format!("{role}: {content}")
        })
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(12_000)
        .collect::<String>();
    let body = json!({
        "messages": [
            {"role": "system", "content": "把下面的对话压缩成一段简洁的工作记忆。保留用户目标、已确认的决定、已做过的操作和未完成的事项。不要编造。"},
            {"role": "user", "content": text}
        ],
        "temperature": 0.2,
    });
    match crate::ai::chat_completion_value(state, body, provider).await {
        Ok(result) => result
            .pointer("/choices/0/message/content")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .chars()
            .take(2000)
            .collect(),
        Err(_) => format!("（较早的 {} 条对话已省略）", older.len()),
    }
}

async fn build_history(
    state: &AppState,
    session_id: &str,
    provider: Option<crate::state::LlmConfig>,
) -> AppResult<Vec<Value>> {
    let messages = messages_for(state, session_id)?;
    let master = skills_master_enabled(state);
    let mut system = String::from(
        "你是一个本地文件管理助手。回答要简洁；涉及删除、移动等改动时，先提出计划让用户确认。",
    );
    system.push_str(if master {
        "\n当前技能总开关已开启：你可以使用写操作工具，但删除/移动前要说明原因；标为「仅计划」的工具必须走 submit_plan。"
    } else {
        "\n当前技能总开关已关闭：你只能读取文件；任何修改都请用 submit_plan 提交计划。"
    });
    let instructions = enabled_skill_instructions(state);
    if !instructions.is_empty() {
        system.push_str("\n\n你可以参考以下技能方法论：\n");
        system.push_str(&instructions);
    }

    let mut history: Vec<Value> = messages
        .into_iter()
        .filter(|message| message.role == "user" || message.role == "assistant")
        .rev()
        .take(100)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|message| json!({"role": message.role, "content": message.content}))
        .collect();

    let budget = state
        .settings
        .get()
        .max_context_tokens
        .saturating_sub(4096)
        .max(1024);
    let mut out = vec![json!({"role": "system", "content": system})];

    if estimate_messages_tokens(&history) + estimate_messages_tokens(&out) > budget
        && history.len() > 4
    {
        let split = history.len() / 2;
        let older: Vec<Value> = history.drain(..split).collect();
        let summary = summarize_older(state, provider, &older).await;
        out.push(json!({
            "role": "system",
            "content": format!("工作记忆摘要（较早的对话）：\n{summary}")
        }));
    }

    out.extend(history);
    // If the summary itself is still too large, drop the oldest turns
    // rather than letting the provider reject the request.
    while estimate_messages_tokens(&out) > budget && out.len() > 3 {
        out.remove(1);
    }
    Ok(out)
}

fn ensure_session(
    state: &AppState,
    user: &AuthUser,
    session_id: Option<&str>,
) -> AppResult<String> {
    if let Some(id) = session_id {
        if !id.is_empty() {
            return Ok(id.to_string());
        }
    }
    let id = random_hex(16);
    let now = now_millis();
    let owner = user.username.clone();
    let id_for_db = id.clone();
    state.db.call_sync(move |conn| {
        conn.execute(
            "INSERT INTO chat_sessions (id, title, session_type, updated_at, provider_id, owner)
             VALUES (?1, '', 'agent', ?2, NULL, ?3)",
            rusqlite::params![id_for_db, now, owner],
        )?;
        Ok(())
    })?;
    Ok(id)
}

fn save_message(
    state: &AppState,
    session_id: &str,
    role: &str,
    content: &str,
    reasoning: &str,
    activity: Value,
) {
    let id = random_hex(16);
    let now = now_millis();
    let session_id = session_id.to_string();
    let role = role.to_string();
    let content = content.to_string();
    let reasoning = reasoning.to_string();
    let activity = activity.to_string();
    let _ = state.db.call_sync(move |conn| {
        conn.execute(
            "INSERT INTO chat_messages (id, session_id, role, content, reasoning, activity, timestamp)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![id, session_id, role, content, reasoning, activity, now],
        )?;
        conn.execute(
            "UPDATE chat_sessions SET updated_at = ?1 WHERE id = ?2",
            rusqlite::params![now, session_id],
        )?;
        Ok(())
    });
}

pub async fn agent_chat(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<AgentRequest>,
) -> AppResult<Json<Value>> {
    let session_id = ensure_session(&state, &user, req.session_id.as_deref())?;
    save_message(&state, &session_id, "user", &req.message, "", json!([]));
    let provider = resolve_llm_config(&state, req.provider_id.as_deref())?;
    let mut messages = build_history(&state, &session_id, provider.clone()).await?;
    messages.push(json!({"role": "user", "content": req.message}));
    let started = std::time::Instant::now();
    let result = crate::ai::chat_completion_value(
        &state,
        json!({"messages": messages, "temperature": 0.7}),
        provider,
    )
    .await?;
    let answer = result
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    save_message(&state, &session_id, "assistant", &answer, "", json!([]));
    Ok(Json(json!({
        "session_id": session_id,
        "response": answer,
        "steps_used": 1,
        "total_ms": started.elapsed().as_millis() as i64,
    })))
}

fn resolve_llm_config(
    state: &AppState,
    provider_id: Option<&str>,
) -> AppResult<Option<crate::state::LlmConfig>> {
    let Some(id) = provider_id.filter(|id| !id.trim().is_empty()) else {
        return state.main_llm_provider();
    };
    let id = id.to_string();
    state.db.call_sync(move |conn| {
        let row = conn
            .query_row(
                "SELECT base_url, model, api_key, max_tokens FROM llm_providers WHERE id = ?1",
                [id],
                |row| {
                    Ok(crate::state::LlmConfig {
                        base_url: row.get(0)?,
                        model: row.get(1)?,
                        api_key: row.get(2)?,
                        max_tokens: row.get(3)?,
                    })
                },
            )
            .ok();
        Ok(row)
    })
}

fn agent_tool_definitions() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": "list_directory",
                "description": "列出一个目录下的文件和子目录。路径相对于存储根目录，空字符串表示根目录。",
                "parameters": {
                    "type": "object",
                    "properties": {"path": {"type": "string", "description": "目录路径"}},
                    "required": ["path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "read_file",
                "description": "读取一个文本或文档文件的内容。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string", "description": "文件路径"},
                        "limit": {"type": "integer", "description": "最多读取字符数，默认 4000"}
                    },
                    "required": ["path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "find_files",
                "description": "按文件名查找文件（不区分大小写的子串匹配）。",
                "parameters": {
                    "type": "object",
                    "properties": {"pattern": {"type": "string", "description": "文件名里的关键词"}},
                    "required": ["pattern"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "search_content",
                "description": "按文件内容搜索，返回命中的路径和片段。",
                "parameters": {
                    "type": "object",
                    "properties": {"pattern": {"type": "string", "description": "要搜索的文字"}},
                    "required": ["pattern"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "semantic_search",
                "description": "按语义查找文件。适合“合同”“预算表”这类描述，而不只是精确关键词。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string", "description": "要查找的意思"},
                        "top_k": {"type": "integer", "description": "返回条数，默认 5"}
                    },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "file_info",
                "description": "查看一个文件或文件夹的大小、修改时间、类型。",
                "parameters": {
                    "type": "object",
                    "properties": {"path": {"type": "string", "description": "路径"}},
                    "required": ["path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "search_images",
                "description": "用一句描述查找图片。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string", "description": "图片描述"},
                        "top_k": {"type": "integer", "description": "返回条数，默认 8"}
                    },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "find_similar_images",
                "description": "找和某张图片相似的其他图片。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string", "description": "参考图片路径"},
                        "top_k": {"type": "integer", "description": "返回条数，默认 8"}
                    },
                    "required": ["path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "submit_plan",
                "description": "提交一个待用户审批的文件整理计划。只有用户批准后才会执行。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "title": {"type": "string", "description": "计划标题"},
                        "summary": {"type": "string", "description": "计划说明"},
                        "actions": {
                            "type": "array",
                            "description": "要执行的动作",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "action_type": {"type": "string", "enum": ["move", "rename", "copy", "delete", "create_folder"]},
                                    "source_path": {"type": "string"},
                                    "target_path": {"type": "string"},
                                    "reason": {"type": "string"}
                                },
                                "required": ["action_type"]
                            }
                        }
                    },
                    "required": ["title", "actions"]
                }
            }
        }
    ])
}

fn agent_tool_definitions_with_skills(master: bool) -> Value {
    let mut tools = agent_tool_definitions()
        .as_array()
        .cloned()
        .unwrap_or_default();
    if master {
        tools.extend(skill_tool_definitions());
    }
    Value::Array(tools)
}

fn skill_tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "write_file",
                "description": "写入一个文本文件。已存在的文件会先保留旧版本，再被覆盖。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string", "description": "文件路径"},
                        "content": {"type": "string", "description": "要写入的文字"}
                    },
                    "required": ["path", "content"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "create_folder",
                "description": "创建一个文件夹。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string", "description": "文件夹路径"}
                    },
                    "required": ["path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "move_file",
                "description": "移动或重命名一个文件/文件夹。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "source": {"type": "string", "description": "原路径"},
                        "target": {"type": "string", "description": "目标路径"}
                    },
                    "required": ["source", "target"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "delete_file",
                "description": "把文件/文件夹移到回收站。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string", "description": "要删除的路径"}
                    },
                    "required": ["path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "copy_file",
                "description": "复制文件或文件夹。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "source": {"type": "string", "description": "原路径"},
                        "target": {"type": "string", "description": "目标路径"}
                    },
                    "required": ["source", "target"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "list_skill_files",
                "description": "列出一个技能包里的资源文件。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "skill_id": {"type": "string", "description": "技能 ID"}
                    },
                    "required": ["skill_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "read_skill",
                "description": "读取技能的 SKILL.md 或资源文件。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "skill_id": {"type": "string", "description": "技能 ID"},
                        "file": {"type": "string", "description": "资源路径，默认 SKILL.md"}
                    },
                    "required": ["skill_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "run_command",
                "description": "在沙箱里执行 shell 命令。存储目录挂载在 /storage，技能资源在 /skills 只读，不能联网。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": {"type": "string", "description": "要执行的命令"},
                        "cwd": {"type": "string", "description": "工作目录，相对于存储根，默认 /"},
                        "timeout": {"type": "integer", "description": "超时秒数，默认 30，最多 120"}
                    },
                    "required": ["command"]
                }
            }
        }),
    ]
}

fn safe_skill_rel(name: &str) -> Option<String> {
    let name = name.replace('\\', "/");
    let mut parts = Vec::new();
    for part in name.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        parts.push(part);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn skill_is_builtin(state: &AppState, skill_id: &str) -> bool {
    skill_instruction(state, skill_id)
        .and_then(|skill| skill.get("builtin").and_then(|v| v.as_bool()))
        .unwrap_or(false)
}

fn write_skill_tree(
    state: &AppState,
    skill_id: &str,
    entries: Vec<(String, Vec<u8>)>,
) -> AppResult<Value> {
    if !skill_id_valid(skill_id) {
        return Err(AppError::BadRequest("技能 ID 不合法".into()));
    }
    if skill_is_builtin(state, skill_id) || skill_dir(state, skill_id)?.exists() {
        return Err(AppError::Conflict("这个技能 ID 已经存在".into()));
    }
    let Some((_, md)) = entries
        .iter()
        .find(|(name, _)| name.rsplit('/').next() == Some("SKILL.md"))
    else {
        return Err(AppError::BadRequest("技能包必须包含 SKILL.md".into()));
    };
    if entries.len() > 200 {
        return Err(AppError::BadRequest("技能包文件数超过 200".into()));
    }
    let total: usize = entries.iter().map(|(_, data)| data.len()).sum();
    if total > 50 * 1024 * 1024 {
        return Err(AppError::PayloadTooLarge("技能包超过 50 MB".into()));
    }
    let dir = skill_dir(state, skill_id)?;
    if dir.exists() {
        return Err(AppError::Conflict("这个技能 ID 已经存在".into()));
    }
    std::fs::create_dir_all(&dir)?;
    for (name, data) in &entries {
        let target = skill_resource_path(state, skill_id, name)?;
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(target, data)?;
    }
    let md_text = String::from_utf8_lossy(md).to_string();
    let label = md_text
        .lines()
        .find_map(|line| line.trim().strip_prefix("# ").map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| skill_id.to_string());
    let instruction: String = md_text.chars().take(8000).collect();
    let mut value = load_skills_state(state);
    value["skills"][skill_id] = json!({
        "id": skill_id,
        "label": label,
        "description": "从技能包导入",
        "instruction": instruction,
        "enabled": true,
        "builtin": false,
    });
    save_skills_state(state, &value)?;
    let skill = value["skills"][skill_id].clone();
    Ok(skill_json(skill_id, &skill))
}

fn add_skill_resources(
    state: &AppState,
    skill_id: &str,
    files: Vec<(String, Vec<u8>)>,
) -> AppResult<Value> {
    if skill_is_builtin(state, skill_id) {
        return Err(AppError::Forbidden("内置技能不能修改资源".into()));
    }
    if files.is_empty() {
        return Err(AppError::BadRequest("没有收到文件".into()));
    }
    let total: usize = files.iter().map(|(_, data)| data.len()).sum();
    if total > 50 * 1024 * 1024 {
        return Err(AppError::PayloadTooLarge("资源总大小超过 50 MB".into()));
    }
    let dir = skill_dir(state, skill_id)?;
    std::fs::create_dir_all(&dir)?;
    let mut added = Vec::new();
    for (name, data) in files {
        let Some(rel) = safe_skill_rel(&name) else {
            return Err(AppError::BadRequest("资源路径不合法".into()));
        };
        if rel == "SKILL.md" {
            continue;
        }
        let target = skill_resource_path(state, skill_id, &rel)?;
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(target, data)?;
        added.push(rel);
    }
    Ok(json!({"files": added, "count": added.len()}))
}

fn import_zip_skill(state: &AppState, data: &[u8], requested_id: &str) -> AppResult<Value> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(data))
        .map_err(|_| AppError::BadRequest("不是有效的 ZIP 文件".into()))?;
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut total = 0usize;
    for index in 0..archive.len() {
        let mut file = archive
            .by_index(index)
            .map_err(|e| AppError::BadRequest(format!("读取 ZIP 失败：{e}")))?;
        if file.is_dir() {
            continue;
        }
        let Some(name) = safe_skill_rel(file.name()) else {
            return Err(AppError::BadRequest("ZIP 中包含不安全的路径".into()));
        };
        // A compressed entry can say anything about its size, and the
        // true size is only known once it has been decompressed. Read
        // with a hard cap on top of the remaining budget so a 1 MB
        // archive cannot make the service materialise a gigabyte before
        // the check below ever runs.
        const SKILL_PACK_LIMIT: usize = 50 * 1024 * 1024;
        let remaining = SKILL_PACK_LIMIT.saturating_sub(total);
        if file.size() as usize > remaining {
            return Err(AppError::PayloadTooLarge("技能包超过 50 MB".into()));
        }
        let mut buffer = Vec::new();
        let read = std::io::Read::read_to_end(
            &mut std::io::Read::take(&mut file, remaining as u64 + 1),
            &mut buffer,
        )?;
        if read > remaining {
            return Err(AppError::PayloadTooLarge("技能包超过 50 MB".into()));
        }
        total += buffer.len();
        entries.push((name, buffer));
        if entries.len() > 200 {
            return Err(AppError::BadRequest("技能包文件数超过 200".into()));
        }
    }
    let Some(md_name) = entries
        .iter()
        .find(|(name, _)| name.rsplit('/').next() == Some("SKILL.md"))
        .map(|(name, _)| name.clone())
    else {
        return Err(AppError::BadRequest("ZIP 中缺少 SKILL.md".into()));
    };
    let prefix = md_name
        .rsplit_once('/')
        .map(|(prefix, _)| prefix.to_string())
        .unwrap_or_default();
    let entries: Vec<(String, Vec<u8>)> = entries
        .into_iter()
        .map(|(name, data)| {
            let rel = if prefix.is_empty() {
                name
            } else {
                name.strip_prefix(&format!("{prefix}/"))
                    .unwrap_or(&name)
                    .to_string()
            };
            (rel, data)
        })
        .filter(|(name, _)| !name.is_empty())
        .collect();
    let skill_id = if requested_id.trim().is_empty() {
        prefix
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("skill-{}", random_hex(3)))
    } else {
        requested_id.trim().to_string()
    };
    write_skill_tree(state, &skill_id, entries)
}

fn import_files_skill(
    state: &AppState,
    files: Vec<(String, Vec<u8>)>,
    requested_id: &str,
) -> AppResult<Value> {
    let entries: Vec<(String, Vec<u8>)> = files
        .into_iter()
        .filter_map(|(name, data)| safe_skill_rel(&name).map(|rel| (rel, data)))
        .collect();
    let Some(md_name) = entries
        .iter()
        .find(|(name, _)| name.rsplit('/').next() == Some("SKILL.md"))
        .map(|(name, _)| name.clone())
    else {
        return Err(AppError::BadRequest("请选择包含 SKILL.md 的文件".into()));
    };
    let prefix = md_name
        .rsplit_once('/')
        .map(|(prefix, _)| prefix.to_string())
        .unwrap_or_default();
    let entries: Vec<(String, Vec<u8>)> = entries
        .into_iter()
        .map(|(name, data)| {
            let rel = if prefix.is_empty() {
                name
            } else {
                name.strip_prefix(&format!("{prefix}/"))
                    .unwrap_or(&name)
                    .to_string()
            };
            (rel, data)
        })
        .filter(|(name, _)| !name.is_empty())
        .collect();
    let skill_id = if requested_id.trim().is_empty() {
        prefix
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("skill-{}", random_hex(3)))
    } else {
        requested_id.trim().to_string()
    };
    write_skill_tree(state, &skill_id, entries)
}

fn skill_dir(state: &AppState, skill_id: &str) -> AppResult<std::path::PathBuf> {
    if !skill_id_valid(skill_id) {
        return Err(AppError::BadRequest("技能 ID 不合法".into()));
    }
    Ok(state.cfg.data_dir.join("skills").join(skill_id))
}

fn skill_resource_path(
    state: &AppState,
    skill_id: &str,
    file: &str,
) -> AppResult<std::path::PathBuf> {
    let base = skill_dir(state, skill_id)?;
    let mut out = base.clone();
    for part in file.trim().trim_matches('/').split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err(AppError::Forbidden("资源路径越界".into()));
        }
        out.push(part);
    }
    if !out.starts_with(&base) {
        return Err(AppError::Forbidden("资源路径越界".into()));
    }
    Ok(out)
}

fn skill_instruction(state: &AppState, skill_id: &str) -> Option<Value> {
    let value = load_skills_state(state);
    value.get("skills").and_then(|v| v.get(skill_id)).cloned()
}

fn list_skill_files_value(state: &AppState, skill_id: &str) -> AppResult<Value> {
    let dir = skill_dir(state, skill_id)?;
    let mut files = Vec::new();
    if dir.exists() {
        for entry in walkdir::WalkDir::new(&dir)
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok)
        {
            if !entry.file_type().is_file() {
                continue;
            }
            if let Ok(rel) = entry.path().strip_prefix(&dir) {
                files.push(rel.to_string_lossy().replace('\\', "/"));
            }
            if files.len() >= 200 {
                break;
            }
        }
    }
    let builtin = skill_instruction(state, skill_id)
        .and_then(|skill| skill.get("builtin").and_then(|v| v.as_bool()))
        .unwrap_or(false);
    if builtin && files.is_empty() {
        files.push("SKILL.md".into());
    }
    Ok(json!({
        "skill_id": skill_id,
        "files": files,
        "total": files.len(),
        "builtin": builtin,
    }))
}

fn read_skill_value(state: &AppState, skill_id: &str, file: &str) -> AppResult<Value> {
    let file = if file.trim().is_empty() {
        "SKILL.md"
    } else {
        file.trim()
    };
    let path = skill_resource_path(state, skill_id, file)?;
    if path.is_file() {
        let raw = std::fs::read(&path)?;
        let text = String::from_utf8_lossy(&raw)
            .chars()
            .take(20_000)
            .collect::<String>();
        return Ok(json!({
            "skill_id": skill_id,
            "file": file,
            "content": text,
            "builtin": false,
        }));
    }
    if let Some(skill) = skill_instruction(state, skill_id) {
        if skill
            .get("builtin")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            return Ok(json!({
                "skill_id": skill_id,
                "file": "SKILL.md",
                "content": skill.get("instruction").and_then(|v| v.as_str()).unwrap_or(""),
                "builtin": true,
            }));
        }
    }
    Err(AppError::NotFound("找不到这个技能资源".into()))
}

async fn image_search_tool(
    state: &Arc<AppState>,
    user: &AuthUser,
    query: Option<&str>,
    image_path: Option<&str>,
    top_k: usize,
) -> AppResult<Value> {
    let vector = if let Some(query) = query {
        crate::ai::embed_image_text(state, query).await?
    } else if let Some(path) = image_path {
        let target = crate::util::resolve_under_root(&state.cfg.storage_root, path)?;
        crate::permissions::check_access(
            state,
            user,
            &target,
            crate::permissions::AccessMode::Read,
        )?;
        let data = std::fs::read(&target)?;
        crate::ai::embed_image(state, &data).await?
    } else {
        return Err(AppError::BadRequest("缺少 query 或 path".into()));
    };
    let rows: Vec<(String, Vec<u8>)> = state.db.call_sync(|conn| {
        let mut stmt = conn.prepare("SELECT file_path, vector FROM image_vectors")?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;
    let mut scored: Vec<(String, f32)> = rows
        .into_iter()
        .map(|(rel, blob)| {
            let other: Vec<f32> = blob
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect();
            let mut dot = 0.0;
            let mut na = 0.0;
            let mut nb = 0.0;
            for i in 0..vector.len().min(other.len()) {
                dot += vector[i] * other[i];
                na += vector[i] * vector[i];
                nb += other[i] * other[i];
            }
            let score = if na > 0.0 && nb > 0.0 {
                dot / (na.sqrt() * nb.sqrt())
            } else {
                0.0
            };
            (rel, score)
        })
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored.truncate(top_k.clamp(1, 50));
    let mut results = Vec::new();
    for (rel, score) in scored {
        let target = state.cfg.storage_root.join(&rel);
        if !target.exists() {
            continue;
        }
        if !crate::permissions::can_access(
            state,
            user,
            &target,
            crate::permissions::AccessMode::Read,
        ) {
            continue;
        }
        if let Ok(node) = crate::files::file_node(state, &target) {
            results.push(json!({
                "path": format!("/{rel}"),
                "name": node.name,
                "score": score,
            }));
        }
    }
    Ok(json!({"results": results, "total": results.len()}))
}

fn cap_tool_result(value: Value) -> Value {
    let text = value.to_string();
    if text.chars().count() > 8000 {
        json!({
            "truncated": true,
            "preview": text.chars().take(8000).collect::<String>(),
        })
    } else {
        value
    }
}

async fn execute_agent_tool(
    state: &Arc<AppState>,
    user: &AuthUser,
    name: &str,
    args: &Value,
) -> AppResult<Value> {
    let is_skill_tool = matches!(
        name,
        "write_file" | "create_folder" | "move_file" | "delete_file" | "copy_file" | "run_command"
    );
    if is_skill_tool {
        if !skills_master_enabled(state) {
            return Err(AppError::BadRequest(
                "技能总开关没有开启，写操作不可用".into(),
            ));
        }
        let (enabled, executable) = skills_tool_config(state, name);
        if !enabled {
            return Err(AppError::BadRequest(format!("工具 {name} 已被关闭")));
        }
        if !executable {
            return Err(AppError::BadRequest(format!(
                "工具 {name} 没有直接执行权限，请用 submit_plan 提交计划"
            )));
        }
    }
    match name {
        "list_directory" => {
            let requested = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let target = crate::util::resolve_under_root(&state.cfg.storage_root, requested)?;
            crate::permissions::check_access(
                state,
                user,
                &target,
                crate::permissions::AccessMode::Read,
            )?;
            if !target.is_dir() {
                return Err(AppError::BadRequest("不是一个目录".into()));
            }
            let mut items = Vec::new();
            for entry in std::fs::read_dir(&target)?.flatten().take(200) {
                let path = entry.path();
                if crate::util::is_hidden(&path) {
                    continue;
                }
                if !crate::permissions::can_access(
                    state,
                    user,
                    &path,
                    crate::permissions::AccessMode::Read,
                ) {
                    continue;
                }
                let meta = match entry.metadata() {
                    Ok(meta) => meta,
                    Err(_) => continue,
                };
                items.push(json!({
                    "name": entry.file_name().to_string_lossy(),
                    "is_dir": meta.is_dir(),
                    "size": if meta.is_file() { meta.len() } else { 0 },
                }));
            }
            Ok(json!({"path": requested, "items": items}))
        }
        "read_file" => {
            let requested = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(4000) as usize;
            let target = crate::util::resolve_under_root(&state.cfg.storage_root, requested)?;
            crate::permissions::check_access(
                state,
                user,
                &target,
                crate::permissions::AccessMode::Read,
            )?;
            if !target.is_file() {
                return Err(AppError::BadRequest("不是一个文件".into()));
            }
            let text = if crate::doc_extract::is_document(&target) {
                crate::doc_extract::extract_text(&target).map_err(AppError::Unsupported)?
            } else {
                let raw = std::fs::read(&target)?;
                String::from_utf8_lossy(&raw).to_string()
            };
            let total = text.chars().count();
            let content: String = text.chars().take(limit.clamp(1, 20_000)).collect();
            let truncated = total > content.chars().count();
            Ok(
                json!({"path": requested, "content": content, "total_chars": total, "truncated": truncated}),
            )
        }
        "find_files" => {
            let pattern = args
                .get("pattern")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();
            if pattern.is_empty() {
                return Err(AppError::BadRequest("pattern 不能为空".into()));
            }
            let root = state.cfg.storage_root.clone();
            let mut items = Vec::new();
            for entry in walkdir::WalkDir::new(&root)
                .follow_links(false)
                .into_iter()
                .filter_entry(|e| {
                    e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.')
                })
                .filter_map(Result::ok)
            {
                if !entry.file_type().is_file() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if !name.contains(&pattern) {
                    continue;
                }
                if !crate::permissions::can_access(
                    state,
                    user,
                    entry.path(),
                    crate::permissions::AccessMode::Read,
                ) {
                    continue;
                }
                if let Ok(rel) = entry.path().strip_prefix(&root) {
                    items.push(rel.to_string_lossy().replace('\\', "/"));
                }
                if items.len() >= 50 {
                    break;
                }
            }
            Ok(json!({"pattern": pattern, "files": items}))
        }
        "search_content" => {
            let pattern = args.get("pattern").and_then(|v| v.as_str()).unwrap_or("");
            if pattern.trim().is_empty() {
                return Err(AppError::BadRequest("pattern 不能为空".into()));
            }
            crate::search::hybrid_search(state, user, pattern, "keyword", "", 10).await
        }
        "semantic_search" => {
            let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
            if query.trim().is_empty() {
                return Err(AppError::BadRequest("query 不能为空".into()));
            }
            let top_k = args.get("top_k").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
            crate::search::hybrid_search(state, user, query, "semantic", "", top_k).await
        }
        "file_info" => {
            let requested = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let target = crate::util::resolve_under_root(&state.cfg.storage_root, requested)?;
            crate::permissions::check_access(
                state,
                user,
                &target,
                crate::permissions::AccessMode::Read,
            )?;
            serde_json::to_value(crate::files::file_node(state, &target)?)
                .map_err(AppError::internal)
        }
        "search_images" => {
            let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
            if query.trim().is_empty() {
                return Err(AppError::BadRequest("query 不能为空".into()));
            }
            let top_k = args.get("top_k").and_then(|v| v.as_u64()).unwrap_or(8) as usize;
            image_search_tool(state, user, Some(query), None, top_k).await
        }
        "find_similar_images" => {
            let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let top_k = args.get("top_k").and_then(|v| v.as_u64()).unwrap_or(8) as usize;
            image_search_tool(state, user, None, Some(path), top_k).await
        }
        "submit_plan" => {
            let title = args
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("文件整理计划");
            let summary = args.get("summary").and_then(|v| v.as_str()).unwrap_or("");
            let actions: Vec<PlanAction> =
                serde_json::from_value(args.get("actions").cloned().unwrap_or(json!([])))
                    .map_err(|e| AppError::BadRequest(format!("计划动作不合法：{e}")))?;
            if actions.is_empty() {
                return Err(AppError::BadRequest("计划里没有动作".into()));
            }
            for action in &actions {
                for path in [&action.source_path, &action.target_path]
                    .into_iter()
                    .flatten()
                {
                    if path.trim().is_empty() {
                        continue;
                    }
                    crate::util::resolve_under_root(&state.cfg.storage_root, path)?;
                }
            }
            let id = random_hex(16);
            let now = now_secs();
            let owner = user.username.clone();
            let actions_text = serde_json::to_string(&actions).map_err(AppError::internal)?;
            let id_for_db = id.clone();
            let title_owned = title.to_string();
            let summary_owned = summary.to_string();
            state.db.call_sync(move |conn| {
                conn.execute(
                    "INSERT INTO plans (id, title, summary, actions, status, source, owner, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, 'pending', 'agent', ?5, ?6, ?6)",
                    rusqlite::params![id_for_db, title_owned, summary_owned, actions_text, owner, now],
                )?;
                Ok(())
            })?;
            let plan =
                get_plan(state, &id)?.ok_or_else(|| AppError::internal("创建计划后读不到"))?;
            serde_json::to_value(plan).map_err(AppError::internal)
        }
        "write_file" => {
            let requested = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("");
            if content.len() > 2 * 1024 * 1024 {
                return Err(AppError::BadRequest("写入内容超过 2 MB".into()));
            }
            let target = crate::util::resolve_under_root(&state.cfg.storage_root, requested)?;
            crate::permissions::check_access(
                state,
                user,
                &target,
                crate::permissions::AccessMode::Write,
            )?;
            if target.is_dir() {
                return Err(AppError::BadRequest("目标是一个文件夹".into()));
            }
            if target.exists() {
                let _ = crate::versions::snapshot(state, &target, "被 Agent 写入覆盖")?;
            }
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let tmp = crate::util::temp_name_for(&target);
            std::fs::write(&tmp, content)?;
            crate::util::move_into_place(&tmp, &target, true)?;
            state.invalidate_size(&target);
            Ok(json!({
                "path": crate::util::virtual_path(&state.cfg.storage_root, &target),
                "size": content.len(),
            }))
        }
        "create_folder" => {
            let requested = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let target = crate::util::resolve_under_root(&state.cfg.storage_root, requested)?;
            crate::permissions::check_access(
                state,
                user,
                &target,
                crate::permissions::AccessMode::Write,
            )?;
            if target.exists() {
                return Err(AppError::Conflict("这个文件夹已经在了".into()));
            }
            std::fs::create_dir_all(&target)?;
            state.invalidate_size(&target);
            Ok(json!({
                "path": crate::util::virtual_path(&state.cfg.storage_root, &target),
                "created": true,
            }))
        }
        "move_file" => {
            let source = args.get("source").and_then(|v| v.as_str()).unwrap_or("");
            let target = args.get("target").and_then(|v| v.as_str()).unwrap_or("");
            // The same answer the copy tool gives: a name that is taken
            // is refused rather than quietly worked around.
            let op = crate::files::move_path(state, user, source, target, "never")?;
            Ok(json!({"path": op.path, "message": op.message}))
        }
        "delete_file" => {
            let requested = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let op = crate::files::delete_path(state, user, requested, false)?;
            Ok(json!({"message": op.message, "path": op.path}))
        }
        "copy_file" => {
            let source = args.get("source").and_then(|v| v.as_str()).unwrap_or("");
            let target = args.get("target").and_then(|v| v.as_str()).unwrap_or("");
            let op = crate::files::copy_path(state, user, source, target, "never")?;
            Ok(json!({"message": op.message, "path": op.path}))
        }
        "list_skill_files" => {
            let skill_id = args.get("skill_id").and_then(|v| v.as_str()).unwrap_or("");
            list_skill_files_value(state, skill_id)
        }
        "read_skill" => {
            let skill_id = args.get("skill_id").and_then(|v| v.as_str()).unwrap_or("");
            let file = args.get("file").and_then(|v| v.as_str()).unwrap_or("");
            read_skill_value(state, skill_id, file)
        }
        "run_command" => {
            // The sandbox gives a command the machine, so it is not
            // handed out by accident: a key gets it only when the
            // administrator says so for that key.  What the command
            // sees of the netdisk is the key's own view -- the sandbox
            // is narrowed to it, rather than the whole root.
            if user.is_key()
                && !(state.settings.get().key_sandbox_enabled && user.may_run_commands())
            {
                return Err(AppError::Forbidden(
                    "这个凭证不能执行命令：沙箱没有对它开放".into(),
                ));
            }
            let command = args.get("command").and_then(|v| v.as_str()).unwrap_or("");
            let cwd = args.get("cwd").and_then(|v| v.as_str()).unwrap_or("");
            let timeout = args
                .get("timeout")
                .and_then(|v| v.as_u64())
                .unwrap_or_else(crate::sandbox::default_timeout);
            // The working directory has to be somewhere the caller may
            // read, or the command would be working in a place it is
            // not allowed to look at.
            if !cwd.trim().is_empty() {
                let target = crate::util::resolve_under_root(&state.cfg.storage_root, cwd)?;
                crate::permissions::check_access(
                    &state,
                    &user,
                    &target,
                    crate::permissions::AccessMode::Read,
                )?;
            }
            let mut view = crate::permissions::grants(&state, &user)?;
            hide_the_service_dirs(&state, &user, &mut view);
            let result = crate::sandbox::run_command(
                &state.cfg.storage_root,
                &state.cfg.data_dir,
                command,
                cwd,
                timeout,
                &view,
            )
            .await;
            crate::audit::record(
                &state,
                &user,
                "sandbox.command",
                cwd,
                &format!(
                    "{} :: {}",
                    command.chars().take(900).collect::<String>(),
                    match &result {
                        Ok(value) => value
                            .get("exit_code")
                            .and_then(|v| v.as_i64())
                            .map(|c| c.to_string())
                            .unwrap_or_else(|| "运行中".into()),
                        Err(e) => format!("失败：{e}"),
                    }
                ),
            );
            result
        }
        other => Err(AppError::BadRequest(format!("不认识的工具：{other}"))),
    }
}

/// Take the service's own directories out of a key's sandbox.
///
/// The bin, the uploads and the versions are hidden from every listing
/// of the netdisk, and a command reads the filesystem directly: a key
/// that could read the bin would be reading what other people deleted.
/// The administrator at the keyboard keeps them: they are the
/// administrator's to look at.
fn hide_the_service_dirs(
    state: &AppState,
    user: &AuthUser,
    view: &mut crate::permissions::Grants,
) {
    if user.is_admin_session() {
        return;
    }
    for path in crate::permissions::internal_paths(state) {
        view.hide(&path);
    }
}

static CANCEL_FLAGS: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<String, Arc<AtomicBool>>>,
> = std::sync::OnceLock::new();

fn cancel_flags() -> &'static std::sync::Mutex<std::collections::HashMap<String, Arc<AtomicBool>>> {
    CANCEL_FLAGS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn cancel_flag(session_id: &str) -> Arc<AtomicBool> {
    let mut flags = cancel_flags().lock().unwrap();
    flags
        .entry(session_id.to_string())
        .or_insert_with(|| Arc::new(AtomicBool::new(false)))
        .clone()
}

fn request_cancel(session_id: &str) -> bool {
    let flags = cancel_flags().lock().unwrap();
    if let Some(flag) = flags.get(session_id) {
        flag.store(true, Ordering::SeqCst);
        true
    } else {
        false
    }
}

fn remove_cancel_flag(session_id: &str) {
    cancel_flags().lock().unwrap().remove(session_id);
}

/// How long a stream may stay open with no frame before a keep-alive
/// line is sent. Proxies and browsers close an idle connection after
/// about a minute; a model that is thinking for longer than that must
/// not come back to a dead socket.
const SSE_KEEPALIVE: std::time::Duration = std::time::Duration::from_secs(15);

/// The longest one agent turn may take, whatever happens upstream.
/// Each step allows the model a few minutes, so this is deliberately
/// generous; it exists so a stuck upstream cannot hold a task forever.
const SSE_MAX_LIFETIME: std::time::Duration = std::time::Duration::from_secs(30 * 60);

fn sse_response_stream(rx: tokio::sync::mpsc::UnboundedReceiver<Bytes>) -> Response {
    let started = std::time::Instant::now();
    let stream = stream::unfold(
        (rx, started),
        |(mut rx, started)| async move {
            if started.elapsed() > SSE_MAX_LIFETIME {
                // Stop producing: the body ends, and the task feeding the
                // channel sees `tx.is_closed()` on its next send.
                return None;
            }
            match tokio::time::timeout(SSE_KEEPALIVE, rx.recv()).await {
                // The receiver is gone: the turn is over.
                Ok(None) => None,
                Ok(Some(bytes)) => Some((Ok::<Bytes, std::io::Error>(bytes), (rx, started))),
                // A comment line: the browser ignores it, and it keeps
                // the connection from being reaped while the model is
                // still thinking. from_static is a borrowed slice, so
                // building it here each time costs nothing.
                Err(_) => Some((
                    Ok::<Bytes, std::io::Error>(Bytes::from_static(b": keep-alive\n\n")),
                    (rx, started),
                )),
            }
        },
    );
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        // Disable proxy buffering, or the frames queue up in the proxy
        // and the keep-alive is the only thing that gets through.
        .header(header::CONNECTION, "keep-alive")
        .header("X-Accel-Buffering", "no")
        .body(Body::from_stream(stream))
        .unwrap()
}

pub async fn agent_chat_stream(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<AgentRequest>,
) -> AppResult<Response> {
    let session_id = ensure_session(&state, &user, req.session_id.as_deref())?;
    save_message(&state, &session_id, "user", &req.message, "", json!([]));
    let provider = resolve_llm_config(&state, req.provider_id.as_deref())?;
    let master = skills_master_enabled(&state);
    let tools = agent_tool_definitions_with_skills(master);

    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Bytes>();
    let state_for_task = state.clone();
    let user_for_task = user.clone();
    let session_for_task = session_id.clone();
    let message_for_task = req.message.clone();

    tokio::spawn(async move {
        let cancel = cancel_flag(&session_for_task);
        cancel.store(false, Ordering::SeqCst);
        let started = std::time::Instant::now();
        let mut messages =
            match build_history(&state_for_task, &session_for_task, provider.clone()).await {
                Ok(messages) => messages,
                Err(e) => {
                    let _ = tx.send(sse_frame("error", json!({"message": e.to_string()})));
                    remove_cancel_flag(&session_for_task);
                    return;
                }
            };
        messages.push(json!({"role": "user", "content": message_for_task}));
        // The step ceiling is a setting the user can change in the
        // interface, so it is read from the settings store rather than
        // from the environment the process happened to start with.
        let max_steps = state_for_task.settings.get().max_agent_steps.max(1);
        let _ = tx.send(sse_frame("meta", json!({"steps_max": max_steps})));

        let mut activity = Vec::new();
        let mut plans: Vec<Value> = Vec::new();
        let mut final_text = String::new();
        let mut final_reasoning = String::new();
        let mut steps_used = 0usize;

        for step in 1..=max_steps {
            if cancel.load(Ordering::SeqCst) || tx.is_closed() {
                break;
            }
            if tx
                .send(sse_frame(
                    "step",
                    json!({"step": step, "of": max_steps}),
                ))
                .is_err()
            {
                break;
            }
            let body = json!({
                "messages": &messages,
                "tools": &tools,
                "tool_choice": "auto",
                "temperature": 0.4,
            });
            let streamed = crate::ai::stream_chat_completion(
                &state_for_task,
                body,
                provider.clone(),
                |event| {
                    if cancel.load(Ordering::SeqCst) {
                        return false;
                    }
                    match event {
                        crate::ai::StreamEvent::Content(text) => {
                            tx.send(sse_frame("token", json!({"text": text}))).is_ok()
                        }
                        crate::ai::StreamEvent::Reasoning(text) => tx
                            .send(sse_frame("reasoning", json!({"text": text})))
                            .is_ok(),
                    }
                },
            )
            .await;
            let (message, cancelled) = match streamed {
                Ok(value) => value,
                Err(e) => {
                    let _ = tx.send(sse_frame("error", json!({"message": e.to_string()})));
                    remove_cancel_flag(&session_for_task);
                    return;
                }
            };
            steps_used = step;
            let content = message
                .get("content")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let reasoning = message
                .get("reasoning_content")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if !reasoning.is_empty() {
                final_reasoning = reasoning.clone();
                activity.push(json!({"kind": "reasoning", "text": reasoning}));
            }
            let tool_calls = message
                .get("tool_calls")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();

            if cancelled {
                final_text = content;
                break;
            }
            if tool_calls.is_empty() {
                final_text = content;
                break;
            }

            messages.push(message.clone());
            for call in tool_calls {
                if cancel.load(Ordering::SeqCst) || tx.is_closed() {
                    break;
                }
                let call_id = call
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let name = call
                    .pointer("/function/name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let args_text = call
                    .pointer("/function/arguments")
                    .and_then(|v| v.as_str())
                    .unwrap_or("{}");
                let args: Value = serde_json::from_str(args_text).unwrap_or_else(|_| json!({}));
                let _ = tx.send(sse_frame("tool_start", json!({"tool": name, "args": args})));
                let result =
                    execute_agent_tool(&state_for_task, &user_for_task, &name, &args).await;
                let (ok, result_value) = match result {
                    Ok(value) => (true, cap_tool_result(value)),
                    Err(e) => (false, json!({"error": e.to_string()})),
                };
                if name == "submit_plan" && ok {
                    plans.push(result_value.clone());
                }
                let _ = tx.send(sse_frame(
                    "tool",
                    json!({"tool": name, "args": args, "result": result_value}),
                ));
                activity.push(json!({
                    "kind": "tool",
                    "tool": name,
                    "status": "done",
                    "args": args,
                    "result": result_value,
                }));
                messages.push(json!({
                    "role": "tool",
                    "tool_call_id": call_id,
                    "content": result_value.to_string(),
                }));
            }
        }

        if final_text.is_empty() {
            final_text = if cancel.load(Ordering::SeqCst) {
                "（已停止）".to_string()
            } else {
                "（模型没有给出文字回复）".to_string()
            };
        }
        save_message(
            &state_for_task,
            &session_for_task,
            "assistant",
            &final_text,
            &final_reasoning,
            Value::Array(activity),
        );
        let total = started.elapsed().as_millis() as i64;
        let _ = tx.send(sse_frame(
            "done",
            json!({
                "response": final_text,
                "reasoning": final_reasoning,
                "plans": plans,
                "steps_used": steps_used,
                "ttft_ms": total,
                "total_ms": total,
                "tokens": 0,
                "tps": 0.0,
                "session_id": session_for_task,
            }),
        ));
        remove_cancel_flag(&session_for_task);
    });

    Ok(sse_response_stream(rx))
}

pub async fn agent_abort(
    State(_state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
    Json(req): Json<Value>,
) -> AppResult<Json<Value>> {
    let session_id = req
        .get("session_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if session_id.is_empty() {
        return Err(AppError::BadRequest("缺少 session_id".into()));
    }
    let cancelled = request_cancel(&session_id);
    Ok(Json(json!({
        "success": true,
        "cancelled": cancelled,
        "saved_message_id": Value::Null,
    })))
}

pub async fn chat_query(
    State(state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
    Json(req): Json<Value>,
) -> AppResult<Json<Value>> {
    let message = req.get("message").and_then(|v| v.as_str()).unwrap_or("");
    let answer = crate::ai::chat_text(
        &state,
        vec![
            json!({"role": "system", "content": "你是一个文件管理助手。"}),
            json!({"role": "user", "content": message}),
        ],
        0.7,
    )
    .await?;
    Ok(Json(json!({"response": answer, "content": answer})))
}

// ---- rag -------------------------------------------------------------

pub async fn rag_status(
    State(state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
) -> Json<Value> {
    let totals = crate::search::index_totals(&state);
    Json(json!({
        "indexed_count": totals.files,
        "vector_count": totals.vectors,
        "total_chunks": totals.chunks,
        "semantic_percent": totals.semantic_percent(),
        // The same numbers under the names an earlier client used.
        "indexed_files": totals.files,
        "embedding_configured": state.index_embedding_config().ok().flatten().is_some(),
        "is_indexing": state.scan.running.load(std::sync::atomic::Ordering::SeqCst),
    }))
}

pub async fn rag_indexed_files(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    Ok(Json(
        json!({"files": crate::search::indexed_files(&state, &user)?}),
    ))
}

#[derive(Deserialize)]
pub struct RagDeleteQuery {
    pub path: String,
}

pub async fn rag_delete_file(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<RagDeleteQuery>,
) -> AppResult<Json<Value>> {
    // The index is shared, and the path is any path: this is the
    // administrator's button, the same as clearing the whole index.
    crate::auth::ensure_admin(&user)?;
    // The page hands back the netdisk path it was shown. It still has
    // to be a path of this netdisk: the index rows are filed under a
    // key, so anything else would quietly match nothing.
    let target = crate::util::resolve_under_root(&state.cfg.storage_root, &q.path)?;
    crate::search::remove_file(&state, &target)?;
    Ok(Json(json!({"success": true})))
}

pub async fn rag_clear(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    crate::search::clear(&state)?;
    Ok(Json(json!({"success": true})))
}

#[derive(Deserialize)]
pub struct RagQuery {
    pub question: String,
    #[serde(default = "default_top_k")]
    pub top_k: usize,
}

fn default_top_k() -> usize {
    3
}

async fn rag_answer(state: &AppState, question: &str, top_k: usize) -> AppResult<Value> {
    let query_vector = crate::ai::embed_query(state, question).await?;
    let rows: Vec<(String, Vec<u8>, String)> = state.db.call_sync(|conn| {
        let mut stmt = conn.prepare("SELECT file_path, vector, content FROM file_vectors")?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Vec<u8>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;
    let mut scored: Vec<(String, f32, String)> = rows
        .into_iter()
        .map(|(path, blob, content)| {
            let vector: Vec<f32> = blob
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect();
            let mut dot = 0.0;
            let mut na = 0.0;
            let mut nb = 0.0;
            for i in 0..query_vector.len().min(vector.len()) {
                dot += query_vector[i] * vector[i];
                na += query_vector[i] * query_vector[i];
                nb += vector[i] * vector[i];
            }
            let score = if na > 0.0 && nb > 0.0 {
                dot / (na.sqrt() * nb.sqrt())
            } else {
                0.0
            };
            (path, score, content)
        })
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored.truncate(top_k.clamp(1, 20));
    let context = scored
        .iter()
        .enumerate()
        .map(|(i, (path, _, content))| {
            format!(
                "【文档{}】({path}):\n{}",
                i + 1,
                content.chars().take(500).collect::<String>()
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let answer = crate::ai::chat_text(
        state,
        vec![
            json!({"role": "system", "content": "你是一个基于文档的问答助手。请根据提供的文档内容回答问题。"}),
            json!({"role": "user", "content": format!("基于以下文档内容回答问题。如果文档中没有相关信息，请说明无法回答。\n\n问题: {question}\n\n文档内容:\n{context}\n\n回答:")}),
        ],
        0.7,
    )
    .await?;
    Ok(json!({
        "answer": answer,
        "sources": scored.iter().map(|(path, score, _)| json!({"file_path": path, "score": score})).collect::<Vec<_>>(),
    }))
}

pub async fn rag_query(
    State(state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
    Json(req): Json<RagQuery>,
) -> AppResult<Json<Value>> {
    Ok(Json(rag_answer(&state, &req.question, req.top_k).await?))
}

pub async fn rag_query_stream(
    State(state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
    Json(req): Json<RagQuery>,
) -> AppResult<Response> {
    match rag_answer(&state, &req.question, req.top_k).await {
        Ok(result) => {
            let answer = result
                .get("answer")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let sources = result.get("sources").cloned().unwrap_or(json!([]));
            let frames = vec![
                sse_frame("token", json!({"text": answer})),
                sse_frame("sources", json!({"sources": sources})),
                sse_frame("done", json!({"answer": answer})),
            ];
            Ok(sse_response(frames))
        }
        Err(e) => Ok(sse_response(vec![sse_frame(
            "error",
            json!({"message": e.to_string()}),
        )])),
    }
}

// ---- images ----------------------------------------------------------

pub async fn images_search(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<Value>,
) -> AppResult<Json<Value>> {
    let query = req.get("query").and_then(|v| v.as_str()).unwrap_or("");
    let top_k = req.get("top_k").and_then(|v| v.as_u64()).unwrap_or(12) as usize;
    let vector = crate::ai::embed_image_text(&state, query).await?;
    let rows: Vec<(String, Vec<u8>)> = state.db.call_sync(|conn| {
        let mut stmt = conn.prepare("SELECT file_path, vector FROM image_vectors")?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;
    let mut scored: Vec<(String, f32)> = rows
        .into_iter()
        .map(|(path, blob)| {
            let other: Vec<f32> = blob
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect();
            let mut dot = 0.0;
            let mut na = 0.0;
            let mut nb = 0.0;
            for i in 0..vector.len().min(other.len()) {
                dot += vector[i] * other[i];
                na += vector[i] * vector[i];
                nb += other[i] * other[i];
            }
            let score = if na > 0.0 && nb > 0.0 {
                dot / (na.sqrt() * nb.sqrt())
            } else {
                0.0
            };
            (path, score)
        })
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored.truncate(top_k.clamp(1, 50));
    let mut results = Vec::new();
    for (rel, score) in scored {
        let target = state.cfg.storage_root.join(&rel);
        if !target.exists() {
            continue;
        }
        if !crate::permissions::can_access(
            &state,
            &user,
            &target,
            crate::permissions::AccessMode::Read,
        ) {
            continue;
        }
        if let Ok(node) = crate::files::file_node(&state, &target) {
            let parent = target.parent().unwrap_or(&state.cfg.storage_root);
            let token = state
                .auth
                .issue_directory_token(&parent.to_string_lossy(), 600)
                .0;
            let modified_at = target
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            results.push(json!({
                "path": format!("/{rel}"),
                "name": node.name,
                "score": score,
                "size": node.size,
                "modified_at": modified_at,
                "thumbnail_token": token,
                "is_source": false,
            }));
        }
    }
    Ok(Json(json!({"results": results})))
}

pub async fn images_search_similar(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<Value>,
) -> AppResult<Json<Value>> {
    let path = req.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let top_k = req.get("top_k").and_then(|v| v.as_u64()).unwrap_or(12) as usize;
    let target = crate::util::resolve_under_root(&state.cfg.storage_root, path)?;
    crate::permissions::check_access(&state, &user, &target, crate::permissions::AccessMode::Read)?;
    let source_rel =
        crate::util::relative_to_root(&state.cfg.storage_root, &target).unwrap_or_default();
    let data = std::fs::read(&target)?;
    let vector = crate::ai::embed_image(&state, &data).await?;
    let rows: Vec<(String, Vec<u8>)> = state.db.call_sync(|conn| {
        let mut stmt = conn.prepare("SELECT file_path, vector FROM image_vectors")?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;
    let mut scored: Vec<(String, f32)> = rows
        .into_iter()
        .map(|(rel, blob)| {
            let other: Vec<f32> = blob
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect();
            let mut dot = 0.0;
            let mut na = 0.0;
            let mut nb = 0.0;
            for i in 0..vector.len().min(other.len()) {
                dot += vector[i] * other[i];
                na += vector[i] * vector[i];
                nb += other[i] * other[i];
            }
            let score = if na > 0.0 && nb > 0.0 {
                dot / (na.sqrt() * nb.sqrt())
            } else {
                0.0
            };
            (rel, score)
        })
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored.truncate(top_k.clamp(1, 50));
    let mut results = Vec::new();
    for (rel, score) in scored {
        let target = state.cfg.storage_root.join(&rel);
        if !target.exists() {
            continue;
        }
        if !crate::permissions::can_access(
            &state,
            &user,
            &target,
            crate::permissions::AccessMode::Read,
        ) {
            continue;
        }
        if let Ok(node) = crate::files::file_node(&state, &target) {
            let parent = target.parent().unwrap_or(&state.cfg.storage_root);
            let token = state
                .auth
                .issue_directory_token(&parent.to_string_lossy(), 600)
                .0;
            let modified_at = target
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            results.push(json!({
                "path": format!("/{rel}"),
                "name": node.name,
                "score": score,
                "size": node.size,
                "modified_at": modified_at,
                "thumbnail_token": token,
                "is_source": rel == source_rel,
            }));
        }
    }
    Ok(Json(json!({"results": results})))
}

pub async fn images_status(
    State(state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
) -> Json<Value> {
    let indexed = state
        .db
        .call_sync(|conn| {
            conn.query_row("SELECT COUNT(*) FROM image_vectors", [], |row| {
                row.get::<_, i64>(0)
            })
        })
        .unwrap_or(0);
    Json(json!({
        "running": IMAGE_RUNNING.load(Ordering::SeqCst),
        "paused": IMAGE_PAUSED.load(Ordering::SeqCst),
        "total": 0,
        "done": indexed,
        "skipped": 0,
        "encoded": indexed,
        "deferred": 0,
        "failed": 0,
        "not_pictures": 0,
        "current": "",
        "last_encode_seconds": 0.0,
        "started_at": 0,
        "finished_at": 0,
        "last_error": "",
        "indexed": indexed,
        "available": !crate::ai::image_embedding_base(&state).is_empty(),
    }))
}

pub async fn images_start(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<Value>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    // Said here, where the click can see it, rather than in the job
    // that would start and quietly finish having done nothing.
    if crate::ai::image_embedding_base(&state).is_empty() {
        return Ok(Json(
            json!({"started": false, "reason": crate::ai::NO_IMAGE_EMBEDDING}),
        ));
    }
    if IMAGE_RUNNING.swap(true, Ordering::SeqCst) {
        return Ok(Json(json!({"started": false, "reason": "already running"})));
    }
    let rebuild = req
        .get("rebuild")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let limit = req.get("limit").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    IMAGE_PAUSED.store(false, Ordering::SeqCst);
    let state_clone = state.clone();
    tokio::spawn(async move {
        run_image_index(state_clone, limit, rebuild).await;
        IMAGE_RUNNING.store(false, Ordering::SeqCst);
    });
    Ok(Json(json!({"started": true})))
}

async fn run_image_index(state: Arc<AppState>, limit: usize, rebuild: bool) {
    if rebuild {
        let _ = state.db.call_sync(|conn| {
            conn.execute("DELETE FROM image_vectors", [])?;
            Ok(())
        });
        // The content hashes live in the index database, not next to
        // the vectors: they are what says "this picture is already
        // done", and without them every scan embeds every picture
        // again.
        let _ = state.index_db.call_sync(|conn| {
            conn.execute("DELETE FROM image_index", [])?;
            Ok(())
        });
    }
    if crate::ai::image_embedding_base(&state).is_empty() {
        tracing::warn!("image index requested but no image-embedding service is configured");
        return;
    }
    let root = state.cfg.storage_root.clone();
    let mut done = 0usize;
    for entry in walkdir::WalkDir::new(&root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'))
        .filter_map(Result::ok)
    {
        if IMAGE_PAUSED.load(Ordering::SeqCst) {
            break;
        }
        if limit > 0 && done >= limit {
            break;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let ext = crate::util::extension(path);
        if !crate::util::is_image_extension(&ext) {
            continue;
        }
        let Ok(rel) = path.strip_prefix(&root) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let digest = match crate::util::hash_file(path) {
            Ok(digest) => digest,
            Err(_) => continue,
        };
        let known: Option<String> = state
            .index_db
            .call_sync({
                let rel = rel.clone();
                move |conn| {
                    let row = conn
                        .query_row(
                            "SELECT content_hash FROM image_index WHERE path = ?1",
                            [rel],
                            |row| row.get::<_, String>(0),
                        )
                        .ok();
                    Ok(row)
                }
            })
            .unwrap_or(None);
        if known.as_deref() == Some(digest.as_str()) {
            continue;
        }
        let data = match std::fs::read(path) {
            Ok(data) => data,
            Err(_) => continue,
        };
        match crate::ai::embed_image(&state, &data).await {
            Ok(vector) => {
                let blob = vector_blob(&vector);
                let rel_for_db = rel.clone();
                let digest_for_db = digest.clone();
                let rel_for_index = rel.clone();
                let digest_for_index = digest.clone();
                let _ = state.db.call_sync(move |conn| {
                    conn.execute(
                        "INSERT OR REPLACE INTO image_vectors (id, file_path, content_hash, vector, updated_at)
                         VALUES (?1, ?1, ?2, ?3, ?4)",
                        rusqlite::params![rel_for_db, digest_for_db, blob, now_secs()],
                    )?;
                    Ok(())
                });
                // The hash of what was embedded goes into the index
                // database: it is what the next scan compares against
                // to decide that this picture does not have to be
                // embedded again.
                let _ = state.index_db.call_sync(move |conn| {
                    conn.execute(
                        "INSERT OR REPLACE INTO image_index (path, content_hash, indexed_at)
                         VALUES (?1, ?2, ?3)",
                        rusqlite::params![rel_for_index, digest_for_index, now_secs()],
                    )?;
                    Ok(())
                });
                done += 1;
            }
            Err(e) => {
                tracing::warn!("image embedding failed for {}: {e}", rel);
            }
        }
    }
    tracing::info!("image index finished: {done} pictures");
}

pub async fn images_pause(
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    IMAGE_PAUSED.store(true, Ordering::SeqCst);
    Ok(Json(json!({"running": IMAGE_RUNNING.load(Ordering::SeqCst), "paused": true})))
}

pub async fn images_resume(
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    IMAGE_PAUSED.store(false, Ordering::SeqCst);
    Ok(Json(json!({"running": IMAGE_RUNNING.load(Ordering::SeqCst), "paused": false})))
}

// ---- ocr -------------------------------------------------------------

pub async fn ocr_status(
    State(state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
) -> Json<Value> {
    let (total, done, failed, pages, chars, recognised) = state
        .db
        .call_sync(|conn| {
            let total: i64 =
                conn.query_row("SELECT COUNT(*) FROM ocr_text", [], |row| row.get(0))?;
            let done: i64 = conn.query_row(
                "SELECT COUNT(*) FROM ocr_text WHERE status = 'done'",
                [],
                |row| row.get(0),
            )?;
            let failed: i64 = conn.query_row(
                "SELECT COUNT(*) FROM ocr_text WHERE status = 'failed'",
                [],
                |row| row.get(0),
            )?;
            let pages: i64 =
                conn.query_row("SELECT COALESCE(SUM(pages), 0) FROM ocr_text", [], |row| {
                    row.get(0)
                })?;
            let chars: i64 =
                conn.query_row("SELECT COALESCE(SUM(chars), 0) FROM ocr_text", [], |row| {
                    row.get(0)
                })?;
            let mut stmt = conn.prepare(
                "SELECT path, pages, chars, status, updated_at FROM ocr_text
                 ORDER BY updated_at DESC LIMIT 100",
            )?;
            let recognised: Vec<Value> = stmt
                .query_map([], |row| {
                    Ok(json!({
                        "path": row.get::<_, String>(0)?,
                        "pages": row.get::<_, i64>(1)?,
                        "chars": row.get::<_, i64>(2)?,
                        "status": row.get::<_, String>(3)?,
                        "updated_at": row.get::<_, i64>(4)?,
                    }))
                })?
                .filter_map(Result::ok)
                .collect();
            Ok((total, done, failed, pages, chars, recognised))
        })
        .unwrap_or((0, 0, 0, 0, 0, Vec::new()));
    let ocr_base = crate::ai::ocr_base(&state);
    let ready = !ocr_base.is_empty();
    Json(json!({
        "enabled": true,
        // Read from the flags the queue itself keeps, so the sheet says
        // "running" while it is running.
        "running": OCR_RUNNING.load(Ordering::SeqCst),
        "paused": OCR_PAUSED.load(Ordering::SeqCst),
        "documents": total,
        "documents_done": done,
        "documents_failed": failed,
        "pages": pages,
        "pages_done": pages,
        "chars": chars,
        "current": "",
        "waiting": (total - done - failed).max(0),
        "waiting_paths": [],
        "engine_ready": ready,
        "engine_error": if ready { "" } else { crate::ai::NO_OCR },
        "documents_known": total,
        "recognised": recognised,
        "engine_available": ready,
        "engine_detail": if ready { ocr_base.as_str() } else { crate::ai::NO_OCR },
    }))
}

#[derive(Deserialize)]
pub struct OcrDocumentQuery {
    pub path: String,
}

pub async fn ocr_document(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<OcrDocumentQuery>,
) -> AppResult<Json<Value>> {
    let target = crate::util::resolve_under_root(&state.cfg.storage_root, &q.path)?;
    crate::permissions::check_access(&state, &user, &target, crate::permissions::AccessMode::Read)?;
    // The recognised text is filed under the key: recognising a
    // document costs money, and the answer must still be here after
    // the data moves to another machine.
    let key = crate::util::file_key(&state.cfg.storage_root, &target);
    let key_for_db = key.clone();
    let row = state.db.call_sync(move |conn| {
        let row = conn
            .query_row(
                "SELECT path, status, pages, chars, text, updated_at FROM ocr_text WHERE path = ?1",
                [key_for_db],
                |row| {
                    Ok(json!({
                        "path": row.get::<_, String>(0)?,
                        "status": row.get::<_, String>(1)?,
                        "pages": row.get::<_, i64>(2)?,
                        "chars": row.get::<_, i64>(3)?,
                        "text": row.get::<_, String>(4)?,
                        "updated_at": row.get::<_, i64>(5)?,
                    }))
                },
            )
            .ok();
        Ok(row)
    })?;
    Ok(Json(row.unwrap_or_else(|| {
        json!({
            "path": crate::util::virtual_from_key(&key),
            "status": "missing",
            "pages": 0,
            "chars": 0,
            "text": "",
            "updated_at": 0,
        })
    })))
}

#[derive(Deserialize)]
pub struct OcrStartRequest {
    #[serde(default)]
    pub limit: usize,
}

pub async fn ocr_start(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<OcrStartRequest>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    if crate::ai::ocr_base(&state).is_empty() {
        return Ok(Json(
            json!({"started": false, "reason": crate::ai::NO_OCR}),
        ));
    }
    if OCR_RUNNING.swap(true, Ordering::SeqCst) {
        return Ok(Json(json!({"started": false, "reason": "already running"})));
    }
    OCR_PAUSED.store(false, Ordering::SeqCst);
    let state_clone = state.clone();
    tokio::spawn(async move {
        run_ocr_queue(state_clone, req.limit).await;
        OCR_RUNNING.store(false, Ordering::SeqCst);
    });
    Ok(Json(json!({"started": true})))
}

fn pdftoppm_candidates() -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(bin) = std::env::var("PDFTOPPM_BIN") {
        if !bin.trim().is_empty() {
            out.push(std::path::PathBuf::from(bin));
        }
    }
    out.push(std::path::PathBuf::from("pdftoppm"));
    #[cfg(windows)]
    {
        if let Ok(output) = std::process::Command::new("where").arg("pdftoppm").output() {
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                if !line.trim().is_empty() {
                    out.push(std::path::PathBuf::from(line.trim()));
                }
            }
        }
        out.push(std::path::PathBuf::from(
            r"C:\Program Files\Git\mingw64\bin\pdftoppm.exe",
        ));
    }
    #[cfg(not(windows))]
    {
        if let Ok(output) = std::process::Command::new("which").arg("pdftoppm").output() {
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                if !line.trim().is_empty() {
                    out.push(std::path::PathBuf::from(line.trim()));
                }
            }
        }
    }
    out
}

async fn ocr_pdf_pages(state: &AppState, path: &std::path::Path) -> AppResult<Vec<String>> {
    let tmp = state
        .cfg
        .data_dir
        .join("tmp")
        .join(format!("ocr-{}", random_hex(6)));
    std::fs::create_dir_all(&tmp)?;
    let prefix = tmp.join("page");
    let mut last_error = String::from("pdftoppm 不可用");
    for bin in pdftoppm_candidates() {
        let output = std::process::Command::new(&bin)
            .arg("-r")
            .arg("150")
            .arg("-gray")
            .arg("-png")
            .arg("-f")
            .arg("1")
            .arg("-l")
            .arg("50")
            .arg(path)
            .arg(&prefix)
            .output();
        match output {
            Ok(out) if out.status.success() => {
                let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&tmp)?
                    .filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("png"))
                    .collect();
                files.sort();
                let mut texts = Vec::new();
                for file in files {
                    if OCR_PAUSED.load(Ordering::SeqCst) {
                        break;
                    }
                    let data = std::fs::read(&file)?;
                    match crate::ai::ocr_image(state, &data).await {
                        Ok(text) if !text.trim().is_empty() => texts.push(text),
                        Ok(_) => {}
                        Err(e) => {
                            last_error = e.to_string();
                        }
                    }
                }
                let _ = std::fs::remove_dir_all(&tmp);
                if texts.is_empty() {
                    return Err(AppError::ServiceUnavailable(last_error));
                }
                return Ok(texts);
            }
            Ok(out) => {
                last_error = String::from_utf8_lossy(&out.stderr)
                    .chars()
                    .take(200)
                    .collect();
            }
            Err(e) => {
                last_error = e.to_string();
            }
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    Err(AppError::ServiceUnavailable(last_error))
}

async fn run_ocr_queue(state: Arc<AppState>, limit: usize) {
    let root = state.cfg.storage_root.clone();
    let mut done = 0usize;
    for entry in walkdir::WalkDir::new(&root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'))
        .filter_map(Result::ok)
    {
        if OCR_PAUSED.load(Ordering::SeqCst) {
            break;
        }
        if limit > 0 && done >= limit {
            break;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let ext = crate::util::extension(path);
        let is_pdf = ext == ".pdf";
        if !is_pdf {
            if !crate::util::is_image_extension(&ext) {
                continue;
            }
            if !state.settings.get().ocr_images {
                continue;
            }
        }
        let meta = match path.metadata() {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let size = meta.len() as i64;
        // The recognised text is filed under the key: recognising a
        // document costs money, and the answer has to still be here
        // after the data moves to another machine.
        let key = crate::util::file_key(&state.cfg.storage_root, path);
        let known: Option<(f64, i64, String)> = state
            .db
            .call_sync({
                let key = key.clone();
                move |conn| {
                    let row = conn
                        .query_row(
                            "SELECT mtime, size, status FROM ocr_text WHERE path = ?1",
                            [key],
                            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                        )
                        .ok();
                    Ok(row)
                }
            })
            .unwrap_or(None);
        if let Some((known_mtime, known_size, status)) = known {
            if (known_mtime - mtime).abs() < 0.001 && known_size == size && status == "done" {
                continue;
            }
        }
        let outcome = if is_pdf {
            match ocr_pdf_pages(&state, path).await {
                Ok(pages) => Ok((pages.join("\n\n"), pages)),
                Err(e) => Err(e),
            }
        } else {
            match std::fs::read(path) {
                Ok(data) => match crate::ai::ocr_image(&state, &data).await {
                    Ok(text) => Ok((text.clone(), vec![text])),
                    Err(e) => Err(e),
                },
                Err(e) => Err(AppError::internal(e)),
            }
        };
        match outcome {
            Ok((text, pages)) => {
                let chars = text.chars().count() as i64;
                let page_count = pages.len() as i64;
                let abs_for_db = key.clone();
                let pages_for_db = pages.clone();
                let _ = state.db.call_sync(move |conn| {
                    conn.execute(
                        "INSERT INTO ocr_text (path, mtime, size, pages, chars, text, status, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'done', ?7)
                         ON CONFLICT(path) DO UPDATE SET mtime = excluded.mtime, size = excluded.size,
                         pages = excluded.pages, chars = excluded.chars, text = excluded.text,
                         status = 'done', updated_at = excluded.updated_at",
                        rusqlite::params![abs_for_db, mtime, size, page_count, chars, text, now_secs()],
                    )?;
                    conn.execute("DELETE FROM ocr_pages WHERE path = ?1", [&abs_for_db])?;
                    for (index, page) in pages_for_db.iter().enumerate() {
                        conn.execute(
                            "INSERT INTO ocr_pages (path, page_no, text) VALUES (?1, ?2, ?3)",
                            rusqlite::params![abs_for_db, (index + 1) as i64, page],
                        )?;
                    }
                    Ok(())
                });
                done += 1;
            }
            Err(e) => {
                let abs_for_db = key.clone();
                let message = e.to_string();
                let _ = state.db.call_sync(move |conn| {
                    conn.execute(
                        "INSERT INTO ocr_text (path, mtime, size, pages, chars, text, status, updated_at)
                         VALUES (?1, ?2, ?3, 0, 0, ?4, 'failed', ?5)
                         ON CONFLICT(path) DO UPDATE SET mtime = excluded.mtime, size = excluded.size,
                         text = excluded.text, status = 'failed', updated_at = excluded.updated_at",
                        rusqlite::params![abs_for_db, mtime, size, message, now_secs()],
                    )?;
                    Ok(())
                });
            }
        }
    }
    tracing::info!("OCR queue finished: {done} documents");
}

pub async fn ocr_pause(
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    OCR_PAUSED.store(true, Ordering::SeqCst);
    Ok(Json(json!({"running": OCR_RUNNING.load(Ordering::SeqCst), "paused": true})))
}

pub async fn ocr_resume(
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    OCR_PAUSED.store(false, Ordering::SeqCst);
    Ok(Json(json!({"running": OCR_RUNNING.load(Ordering::SeqCst), "paused": false})))
}

pub async fn ocr_stop(Extension(user): Extension<AuthUser>) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    OCR_PAUSED.store(true, Ordering::SeqCst);
    OCR_RUNNING.store(false, Ordering::SeqCst);
    Ok(Json(json!({"running": false})))
}

#[derive(Deserialize)]
pub struct OcrRecogniseRequest {
    pub path: String,
}

pub async fn ocr_recognise(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<OcrRecogniseRequest>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    let target = crate::util::resolve_under_root(&state.cfg.storage_root, &req.path)?;
    crate::permissions::check_access(&state, &user, &target, crate::permissions::AccessMode::Read)?;
    if !crate::util::is_image_extension(&crate::util::extension(&target)) {
        return Ok(Json(
            json!({"success": false, "error": "目前只支持图片文件；PDF 页渲染将在下一阶段接入"}),
        ));
    }
    let data = std::fs::read(&target)?;
    match crate::ai::ocr_image(&state, &data).await {
        Ok(text) => {
            // Filed under the key, like every other recognised document.
            let key = crate::util::file_key(&state.cfg.storage_root, &target);
            let chars = text.chars().count() as i64;
            let now = now_secs();
            state.db.call_sync(move |conn| {
                conn.execute(
                    "INSERT INTO ocr_text (path, mtime, size, pages, chars, text, status, updated_at)
                     VALUES (?1, 0, 0, 1, ?2, ?3, 'done', ?4)
                     ON CONFLICT(path) DO UPDATE SET chars = excluded.chars, text = excluded.text,
                     status = 'done', updated_at = excluded.updated_at",
                    rusqlite::params![key, chars, text, now],
                )?;
                Ok(())
            })?;
            Ok(Json(json!({"success": true, "chars": chars})))
        }
        Err(e) => Ok(Json(json!({"success": false, "error": e.to_string()}))),
    }
}

// ---- digest ----------------------------------------------------------

pub async fn digest_generate(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<DigestGenerateQuery>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    let date = q
        .date
        .unwrap_or_else(|| chrono::Local::now().format("%Y-%m-%d").to_string());
    let files: Vec<(String, i64)> = state.index_db.call_sync(|conn| {
        let mut stmt = conn.prepare(
            "SELECT path, indexed_at FROM file_index ORDER BY indexed_at DESC LIMIT 200",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;
    let list = files
        .iter()
        .map(|(path, _)| path.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let content = crate::ai::chat_text_with_limit(
        &state,
        vec![
            json!({"role": "system", "content": "你是一个知识日报编辑。用 Markdown 写一份简洁的日报。"}),
            json!({"role": "user", "content": format!("以下是最近变动的文件，请写一份 {date} 的知识日报：\n{list}")}),
        ],
        0.5,
        Some(state.settings.get().digest_max_tokens as i64),
    )
    .await
    .unwrap_or_else(|_| format!("# {date} 知识日报\n\n## 最近变动的文件\n\n{list}"));
    let created_at = now_secs();
    let date_for_db = date.clone();
    let content_for_db = content.clone();
    let count = files.len() as i64;
    state.db.call_sync(move |conn| {
        conn.execute(
            "INSERT INTO digests (date, content, created_at, files_count) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(date) DO UPDATE SET content = excluded.content, created_at = excluded.created_at,
             files_count = excluded.files_count",
            rusqlite::params![date_for_db, content_for_db, created_at, count],
        )?;
        Ok(())
    })?;
    Ok(Json(json!({
        "success": true,
        "date": date,
        "files_count": files.len(),
    })))
}

#[derive(Deserialize)]
pub struct DigestGenerateQuery {
    #[serde(default)]
    pub date: Option<String>,
}

pub async fn digest_latest(
    State(state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    let row = state.db.call_sync(|conn| {
        let row = conn
            .query_row(
                "SELECT date, content, created_at, files_count FROM digests ORDER BY created_at DESC LIMIT 1",
                [],
                |row| {
                    Ok(json!({
                        "date": row.get::<_, String>(0)?,
                        "content": row.get::<_, String>(1)?,
                        "created_at": row.get::<_, i64>(2)?,
                        "files_count": row.get::<_, i64>(3)?,
                        "generated_by": "llm",
                    }))
                },
            )
            .ok();
        Ok(row)
    })?;
    Ok(Json(row.unwrap_or_else(
        || json!({"date": "", "content": "", "created_at": 0, "files_count": 0}),
    )))
}

pub async fn digest_list(
    State(state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    let rows = state.db.call_sync(|conn| {
        let mut stmt = conn.prepare(
            "SELECT date, created_at, files_count FROM digests ORDER BY created_at DESC LIMIT 90",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok(json!({
                    "date": row.get::<_, String>(0)?,
                    "created_at": row.get::<_, i64>(1)?,
                    "files_count": row.get::<_, i64>(2)?,
                    "generated_by": "llm",
                }))
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;
    Ok(Json(Value::Array(rows)))
}

pub async fn digest_get(
    State(state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
    AxumPath(date): AxumPath<String>,
) -> AppResult<Json<Value>> {
    let row = state.db.call_sync(move |conn| {
        let row = conn
            .query_row(
                "SELECT date, content, created_at, files_count FROM digests WHERE date = ?1",
                [date],
                |row| {
                    Ok(json!({
                        "date": row.get::<_, String>(0)?,
                        "content": row.get::<_, String>(1)?,
                        "created_at": row.get::<_, i64>(2)?,
                        "files_count": row.get::<_, i64>(3)?,
                        "generated_by": "llm",
                    }))
                },
            )
            .ok();
        Ok(row)
    })?;
    Ok(Json(row.unwrap_or_else(
        || json!({"date": "", "content": "", "created_at": 0, "files_count": 0}),
    )))
}

// ---- organizer -------------------------------------------------------

/// The key a snapshot is stored under.
///
/// Two snapshots taken in the same second would otherwise share a key
/// and the second would replace the first, so a collision gets a short
/// suffix.
fn next_snapshot_key(state: &AppState) -> AppResult<String> {
    let base = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let taken = state.db.call_sync(|conn| {
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM snapshots WHERE date = ?1",
            [&base],
            |row| row.get(0),
        )?;
        Ok(count)
    })?;
    if taken == 0 {
        return Ok(base);
    }
    Ok(format!("{base}:{}", crate::util::random_hex(2)))
}

pub async fn organizer_snapshot(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    // To the second, not to the day. The page's whole purpose is
    // "take a snapshot, change some files, take another, compare", and
    // a key with only the date makes the second snapshot overwrite the
    // first: that comparison could never be made within one day.
    let date = next_snapshot_key(&state)?;
    let root = state.cfg.storage_root.clone();
    let entries: Vec<(String, bool, u64, f64)> = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        for entry in walkdir::WalkDir::new(&root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                if e.depth() == 0 {
                    return true;
                }
                let name = e.file_name().to_string_lossy();
                !matches!(
                    name.as_ref(),
                    ".simplefilemanager" | ".trash" | ".uploads" | ".versions"
                )
            })
            .filter_map(Result::ok)
        {
            if entry.path() == root {
                continue;
            }
            let meta = match entry.metadata() {
                Ok(meta) => meta,
                Err(_) => continue,
            };
            let rel = entry
                .path()
                .strip_prefix(&root)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0);
            out.push((rel, meta.is_dir(), meta.len(), modified));
        }
        out
    })
    .await
    .map_err(AppError::internal)?;

    let date_for_db = date.clone();
    let root_string = state.cfg.storage_root.to_string_lossy().to_string();
    state.db.call_sync(move |conn| {
        conn.execute("DELETE FROM snapshot_files WHERE date = ?1", [&date_for_db])?;
        conn.execute(
            "INSERT INTO snapshots (date, root_path, created_at, truncated) VALUES (?1, ?2, ?3, 0)
             ON CONFLICT(date) DO UPDATE SET created_at = excluded.created_at",
            rusqlite::params![date_for_db, root_string, now_secs()],
        )?;
        for (path, is_dir, size, modified) in entries {
            conn.execute(
                "INSERT OR REPLACE INTO snapshot_files (date, path, is_dir, size, modified)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![
                    date_for_db,
                    path,
                    if is_dir { 1 } else { 0 },
                    size as i64,
                    modified
                ],
            )?;
        }
        Ok(())
    })?;
    Ok(Json(json!({"success": true, "date": date})))
}

pub async fn organizer_latest(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    let row: Option<(String, i64)> = state.db.call_sync(|conn| {
        let row = conn
            .query_row(
                "SELECT date, created_at FROM snapshots ORDER BY created_at DESC LIMIT 1",
                [],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            )
            .ok();
        Ok(row)
    })?;
    // A date of "" is a thing the caller has to know how to read, so
    // the absence of a snapshot is said outright.
    let Some((date, created_at)) = row else {
        return Ok(Json(json!({"has_snapshot": false})));
    };
    let counts = crate::organizer::counts_by_date(&state)?;
    let counts = counts.get(&date).copied().unwrap_or_default();
    Ok(Json(json!({
        "has_snapshot": true,
        "date": date,
        "created_at": created_at,
        "files": counts.files,
        "dirs": counts.dirs,
    })))
}

#[derive(Deserialize)]
pub struct CompareQuery {
    pub date_from: String,
    pub date_to: String,
}

/// Compare two snapshots and say what could be done about the difference.
///
/// The names of the query parameters are the ones the page sends.
pub async fn organizer_compare(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<CompareQuery>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    let result = crate::organizer::compare(&state, &q.date_from, &q.date_to)?;
    Ok(Json(serde_json::to_value(result).map_err(AppError::internal)?))
}

/// The snapshots that have been taken, newest first.
pub async fn organizer_list(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    let counts = crate::organizer::counts_by_date(&state)?;
    let rows: Vec<(String, i64)> = state.db.call_sync(|conn| {
        let mut stmt = conn.prepare("SELECT date, created_at FROM snapshots ORDER BY created_at DESC")?;
        let rows = stmt
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;
    let snapshots: Vec<Value> = rows
        .into_iter()
        .map(|(date, created_at)| {
            let counts = counts.get(&date).copied().unwrap_or_default();
            json!({
                "date": date,
                "created_at": created_at,
                "file_count": counts.total(),
                "files": counts.files,
                "dirs": counts.dirs,
            })
        })
        .collect();
    Ok(Json(json!({ "snapshots": snapshots })))
}

pub async fn organizer_cleanup(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    let removed = state.db.call_sync(|conn| {
        // The snapshots are keyed "YYYY-MM-DD HH:MM:SS", so the cutoff
        // has to carry a time as well: a bare day would sort before
        // every snapshot taken on that day, and the day itself would
        // be thrown away with the rest.
        let cutoff = chrono::Local::now()
            .checked_sub_signed(chrono::Duration::days(30))
            .map(|d| d.format("%Y-%m-%d 00:00:00").to_string())
            .unwrap_or_default();
        conn.execute("DELETE FROM snapshot_files WHERE date < ?1", [&cutoff])?;
        let changed = conn.execute("DELETE FROM snapshots WHERE date < ?1", [&cutoff])?;
        Ok(changed)
    })?;
    Ok(Json(json!({"removed": removed})))
}

// ---- plans -----------------------------------------------------------

fn plan_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AgentPlan> {
    let actions_text: String = row.get(3)?;
    Ok(AgentPlan {
        id: row.get(0)?,
        title: row.get(1)?,
        summary: row.get(2)?,
        actions: serde_json::from_str(&actions_text).unwrap_or_default(),
        status: row.get(4)?,
        source: row.get(5)?,
        owner: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
        decided_at: row.get(9)?,
        executed_at: row.get(10)?,
        error: row.get(11)?,
    })
}

const PLAN_SELECT: &str = "SELECT id, title, summary, actions, status, source, owner, created_at, updated_at, decided_at, executed_at, error FROM plans";

#[derive(Deserialize)]
pub struct PlansQuery {
    #[serde(default)]
    pub status: Option<String>,
}

pub async fn plans_list(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<PlansQuery>,
) -> AppResult<Json<Value>> {
    let owner = user.username.clone();
    let rows: Vec<AgentPlan> = state.db.call_sync(move |conn| {
        let rows: Vec<AgentPlan> = if let Some(status) = q.status {
            let mut stmt = conn.prepare(&format!(
                "{PLAN_SELECT} WHERE owner = ?1 AND status = ?2 ORDER BY created_at DESC"
            ))?;
            let collected: Vec<AgentPlan> = stmt
                .query_map(rusqlite::params![owner, status], plan_from_row)?
                .filter_map(Result::ok)
                .collect();
            collected
        } else {
            let mut stmt = conn.prepare(&format!(
                "{PLAN_SELECT} WHERE owner = ?1 ORDER BY created_at DESC"
            ))?;
            let collected: Vec<AgentPlan> = stmt
                .query_map([owner], plan_from_row)?
                .filter_map(Result::ok)
                .collect();
            collected
        };
        Ok(rows)
    })?;
    Ok(Json(json!({"plans": rows})))
}

#[derive(Deserialize)]
pub struct PlanCreateRequest {
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub actions: Vec<PlanAction>,
}

pub async fn plans_create(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<PlanCreateRequest>,
) -> AppResult<Json<AgentPlan>> {
    let id = random_hex(16);
    let now = now_secs();
    let owner = user.username.clone();
    let actions_text = serde_json::to_string(&req.actions).map_err(AppError::internal)?;
    let id_for_db = id.clone();
    let title = req.title.clone();
    let summary = req.summary.clone();
    let source = req.source.clone();
    state.db.call_sync(move |conn| {
        conn.execute(
            "INSERT INTO plans (id, title, summary, actions, status, source, owner, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'pending', ?5, ?6, ?7, ?7)",
            rusqlite::params![id_for_db, title, summary, actions_text, source, owner, now],
        )?;
        Ok(())
    })?;
    let plan = get_plan(&state, &id)?.ok_or_else(|| AppError::internal("创建后读不到计划"))?;
    Ok(Json(plan))
}

fn get_plan(state: &AppState, id: &str) -> AppResult<Option<AgentPlan>> {
    state.db.call_sync(|conn| {
        let row = conn
            .query_row(&format!("{PLAN_SELECT} WHERE id = ?1"), [id], plan_from_row)
            .ok();
        Ok(row)
    })
}

/// One plan, for the person who owns it.
///
/// The list route filters by owner; the single-plan routes did not, so
/// knowing a plan id was enough to read somebody else's plan, delete
/// it, approve it, or -- the part that matters -- execute it. The
/// actions run with the caller's permissions, and one of the action
/// types is a shell command, so "approve and execute someone else's
/// plan" is a way to run a command that nobody approved. The
/// administrator is not restricted, as everywhere else in the service.
fn own_plan(state: &AppState, user: &AuthUser, id: &str) -> AppResult<AgentPlan> {
    let plan = get_plan(state, id)?
        .ok_or_else(|| AppError::NotFound("找不到这个计划".into()))?;
    if !user.is_admin_session() && plan.owner != user.username {
        // Not found, not forbidden: the id is not theirs to know about.
        return Err(AppError::NotFound("找不到这个计划".into()));
    }
    Ok(plan)
}

pub async fn plans_get(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(id): AxumPath<String>,
) -> AppResult<Json<AgentPlan>> {
    Ok(Json(own_plan(&state, &user, &id)?))
}

pub async fn plans_log(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    own_plan(&state, &user, &id)?;
    let rows: Vec<Value> = state.db.call_sync(move |conn| {
        let mut stmt = conn.prepare(
            "SELECT id, plan_id, action_index, action_type, ok, message, created_at
             FROM execution_log WHERE plan_id = ?1 ORDER BY id ASC",
        )?;
        let rows = stmt
            .query_map([id], |row| {
                let log_id: i64 = row.get(0)?;
                let action_index: i64 = row.get(2)?;
                Ok(json!({
                    "id": format!("{log_id}:{action_index}"),
                    "action_id": Value::Null,
                    "action_type": row.get::<_, String>(3)?,
                    "source_path": Value::Null,
                    "target_path": Value::Null,
                    "success": row.get::<_, i64>(4)? != 0,
                    "message": row.get::<_, String>(5)?,
                    "timestamp": row.get::<_, i64>(6)?,
                }))
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })?;
    Ok(Json(json!({"log": rows})))
}

fn set_plan_status(
    state: &AppState,
    user: &AuthUser,
    id: &str,
    status: &str,
) -> AppResult<AgentPlan> {
    own_plan(state, user, id)?;
    let id_for_db = id.to_string();
    let status_for_db = status.to_string();
    let now = now_secs();
    state.db.call_sync(move |conn| {
        let decided = matches!(status_for_db.as_str(), "approved" | "rejected");
        let executed = matches!(
            status_for_db.as_str(),
            "executed" | "executed_with_errors" | "failed"
        );
        conn.execute(
            "UPDATE plans SET status = ?1, updated_at = ?2,
             decided_at = CASE WHEN ?3 THEN COALESCE(decided_at, ?2) ELSE decided_at END,
             executed_at = CASE WHEN ?4 THEN COALESCE(executed_at, ?2) ELSE executed_at END
             WHERE id = ?5",
            rusqlite::params![status_for_db, now, decided, executed, id_for_db],
        )?;
        Ok(())
    })?;
    get_plan(state, id)?.ok_or_else(|| AppError::NotFound("找不到这个计划".into()))
}

pub async fn plans_approve(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(id): AxumPath<String>,
) -> AppResult<Json<AgentPlan>> {
    Ok(Json(set_plan_status(&state, &user, &id, "approved")?))
}

pub async fn plans_reject(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(id): AxumPath<String>,
) -> AppResult<Json<AgentPlan>> {
    Ok(Json(set_plan_status(&state, &user, &id, "rejected")?))
}

pub async fn plans_delete(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    own_plan(&state, &user, &id)?;
    state.db.call_sync(move |conn| {
        conn.execute("DELETE FROM plans WHERE id = ?1", [&id])?;
        conn.execute("DELETE FROM execution_log WHERE plan_id = ?1", [&id])?;
        Ok(())
    })?;
    Ok(Json(json!({"success": true})))
}

pub async fn plans_execute(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(id): AxumPath<String>,
) -> AppResult<Json<AgentPlan>> {
    let plan = own_plan(&state, &user, &id)?;
    if plan.status != "approved" && plan.status != "pending" {
        return Err(AppError::BadRequest("这个计划现在不能执行".into()));
    }
    let mut all_ok = true;
    for (index, action) in plan.actions.iter().enumerate() {
        let source = action.source_path.clone().unwrap_or_default();
        let target = action.target_path.clone().unwrap_or_default();
        let result = match action.action_type.as_str() {
            // A plan moves and copies the same way: a name that is taken
            // gets another one rather than failing the whole plan.
            "move" | "rename" => crate::files::move_path(&state, &user, &source, &target, "rename"),
            "copy" => crate::files::copy_path(&state, &user, &source, &target, "rename"),
            "delete" => crate::files::delete_path(&state, &user, &source, false),
            "create_folder" => {
                let parent = std::path::Path::new(&target)
                    .parent()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default();
                let name = std::path::Path::new(&target)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("");
                crate::files::create_folder(&state, &user, &parent, name)
            }
            "run" => {
                let command = action.command.clone().unwrap_or_default();
                let cwd = action.cwd.clone().unwrap_or_default();
                // The same rule as the agent's own tool: a key is not
                // given the machine unless the administrator says so.
                if user.is_key()
                    && !(state.settings.get().key_sandbox_enabled && user.may_run_commands())
                {
                    return Err(AppError::Forbidden(
                        "这个凭证不能执行命令：沙箱没有对它开放".into(),
                    ));
                }
                let mut view = crate::permissions::grants(&state, &user)?;
                hide_the_service_dirs(&state, &user, &mut view);
                crate::audit::record(
                    &state,
                    &user,
                    "sandbox.command",
                    &cwd,
                    &command.chars().take(900).collect::<String>(),
                );
                match crate::sandbox::run_command(
                    &state.cfg.storage_root,
                    &state.cfg.data_dir,
                    &command,
                    &cwd,
                    120,
                    &view,
                )
                .await
                {
                    Ok(value) => {
                        let code = value
                            .get("exit_code")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(-1);
                        if code == 0 {
                            Ok(FileOperation::ok(
                                format!(
                                    "命令执行完成：{}",
                                    value
                                        .get("stdout")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .chars()
                                        .take(200)
                                        .collect::<String>()
                                ),
                                None,
                            ))
                        } else {
                            Err(AppError::BadRequest(format!(
                                "命令退出码 {code}：{}",
                                value
                                    .get("stderr")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .chars()
                                    .take(300)
                                    .collect::<String>()
                            )))
                        }
                    }
                    Err(e) => Err(e),
                }
            }
            other => Err(AppError::BadRequest(format!("不支持的动作：{other}"))),
        };
        let (ok, message) = match result {
            Ok(op) => (true, op.message),
            Err(e) => {
                all_ok = false;
                (false, e.to_string())
            }
        };
        let plan_id = id.clone();
        let action_type = action.action_type.clone();
        state.db.call_sync(move |conn| {
            conn.execute(
                "INSERT INTO execution_log (plan_id, action_index, action_type, ok, message, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![plan_id, index as i64, action_type, if ok { 1 } else { 0 }, message, now_secs()],
            )?;
            Ok(())
        })?;
    }
    let status = if all_ok { "executed" } else { "failed" };
    Ok(Json(set_plan_status(&state, &user, &id, status)?))
}

// ---- skills ----------------------------------------------------------

pub async fn skills_list(
    State(state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    let value = load_skills_state(&state);
    let master = value
        .get("master")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let mut skills = Vec::new();
    if let Some(map) = value.get("skills").and_then(|v| v.as_object()) {
        for (id, skill) in map {
            let mut item = skill_json(id, skill);
            let builtin = skill
                .get("builtin")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !builtin {
                if let Ok(listing) = list_skill_files_value(&state, id) {
                    if let Some(files) = listing.get("files").cloned() {
                        let has_files = files
                            .as_array()
                            .map(|items| !items.is_empty())
                            .unwrap_or(false);
                        item["files"] = files;
                        if has_files {
                            item["source"] = json!("file");
                        }
                    }
                }
            }
            skills.push(item);
        }
    }
    skills.sort_by(|a, b| {
        a.get("label")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .cmp(b.get("label").and_then(|v| v.as_str()).unwrap_or(""))
    });

    let mut tools = Vec::new();
    for def in skill_tool_definitions() {
        let name = def
            .pointer("/function/name")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let (enabled, executable) = skills_tool_config(&state, name);
        let (label, danger, always_on, agent_builtin) = match name {
            "write_file" => ("写入文件", "low", false, false),
            "create_folder" => ("新建文件夹", "low", false, false),
            "move_file" => ("移动 / 重命名", "medium", false, false),
            "delete_file" => ("删除到回收站", "high", false, false),
            "copy_file" => ("复制文件", "medium", false, false),
            "run_command" => ("执行命令", "high", false, false),
            "read_skill" => ("读取技能", "safe", true, true),
            "list_skill_files" => ("列出技能文件", "safe", true, true),
            _ => (name, "medium", false, false),
        };
        tools.push(json!({
            "name": name,
            "label": label,
            "description": def.pointer("/function/description").and_then(|v| v.as_str()).unwrap_or(""),
            "danger": danger,
            "enabled": enabled,
            "always_on": always_on,
            "builtin_base": false,
            "agent_builtin": agent_builtin,
            "direct_executable": executable,
            "parameters": def.pointer("/function/parameters").cloned().unwrap_or(json!({})),
        }));
    }

    Ok(Json(json!({
        "master": master,
        "skills": skills,
        "tools": tools,
    })))
}

#[derive(Deserialize)]
pub struct MasterRequest {
    pub enabled: bool,
}

pub async fn skills_master(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<MasterRequest>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    let mut value = load_skills_state(&state);
    value["master"] = json!(req.enabled);
    save_skills_state(&state, &value)?;
    Ok(Json(json!({"master": req.enabled})))
}

fn skill_id_valid(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

pub async fn skills_add(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<Value>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    let id = req.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
    let label = req
        .get("label")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let instruction = req
        .get("instruction")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !skill_id_valid(id) {
        return Err(AppError::BadRequest(
            "技能 ID 只能包含字母、数字、下划线和短横线".into(),
        ));
    }
    if label.is_empty() {
        return Err(AppError::BadRequest("技能名称不能为空".into()));
    }
    if instruction.trim().is_empty() {
        return Err(AppError::BadRequest("技能指令不能为空".into()));
    }
    let mut value = load_skills_state(&state);
    if value.get("skills").and_then(|v| v.get(id)).is_some() {
        return Err(AppError::Conflict("这个技能 ID 已经存在".into()));
    }
    let skill = json!({
        "id": id,
        "label": label,
        "description": req.get("description").and_then(|v| v.as_str()).unwrap_or(""),
        "instruction": instruction,
        "enabled": true,
    });
    value["skills"][id] = skill.clone();
    save_skills_state(&state, &value)?;
    Ok(Json(skill_json(id, &skill)))
}

pub async fn skills_update(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<Value>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    if skill_is_builtin(&state, &id) {
        return Err(AppError::Forbidden("内置技能不能编辑".into()));
    }
    let mut value = load_skills_state(&state);
    if value.get("skills").and_then(|v| v.get(&id)).is_none() {
        return Err(AppError::NotFound("找不到这个技能".into()));
    }
    for key in ["label", "description", "instruction"] {
        if let Some(field) = req.get(key) {
            value["skills"][&id][key] = field.clone();
        }
    }
    let skill = value["skills"][&id].clone();
    save_skills_state(&state, &value)?;
    Ok(Json(skill_json(&id, &skill)))
}

pub async fn skills_delete(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    if skill_is_builtin(&state, &id) {
        return Err(AppError::Forbidden("内置技能不能删除".into()));
    }
    let mut value = load_skills_state(&state);
    let removed = value
        .get_mut("skills")
        .and_then(|v| v.as_object_mut())
        .and_then(|map| map.remove(&id));
    if removed.is_none() {
        return Err(AppError::NotFound("找不到这个技能".into()));
    }
    let _ = std::fs::remove_dir_all(skill_dir(&state, &id)?);
    save_skills_state(&state, &value)?;
    Ok(Json(json!({"success": true})))
}

pub async fn skills_toggle(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<Value>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    let enabled = req
        .get("enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let mut value = load_skills_state(&state);
    if value.get("skills").and_then(|v| v.get(&id)).is_none() {
        return Err(AppError::NotFound("找不到这个技能".into()));
    }
    value["skills"][&id]["enabled"] = json!(enabled);
    save_skills_state(&state, &value)?;
    Ok(Json(json!({"id": id, "enabled": enabled})))
}

pub async fn skills_tool_toggle(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(name): AxumPath<String>,
    Json(req): Json<Value>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    let enabled = req
        .get("enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let mut value = load_skills_state(&state);
    if value.get("tools").and_then(|v| v.get(&name)).is_none() {
        return Err(AppError::NotFound("找不到这个工具".into()));
    }
    value["tools"][&name]["enabled"] = json!(enabled);
    save_skills_state(&state, &value)?;
    Ok(Json(json!({"name": name, "enabled": enabled})))
}

pub async fn skills_tool_executable(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(name): AxumPath<String>,
    Json(req): Json<Value>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    let executable = req
        .get("executable")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let mut value = load_skills_state(&state);
    if value.get("tools").and_then(|v| v.get(&name)).is_none() {
        return Err(AppError::NotFound("找不到这个工具".into()));
    }
    value["tools"][&name]["executable"] = json!(executable);
    save_skills_state(&state, &value)?;
    Ok(Json(json!({"name": name, "executable": executable})))
}

#[derive(Deserialize)]
pub struct AllToolsRequest {
    pub enabled: bool,
}

/// The one tool the bulk switch does not touch.
///
/// "Show everything" is about letting the model *plan*, not about handing
/// it a shell. A command runner is switched on by hand, one click, on the
/// tool's own row, where the reason for it is written down next to it.
const BULK_TOGGLE_EXCLUDED: [&str; 1] = ["run_command"];

pub async fn skills_tools_all(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<AllToolsRequest>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    let mut value = load_skills_state(&state);
    let mut skipped: Vec<String> = Vec::new();
    if let Some(tools) = value.get_mut("tools").and_then(|v| v.as_object_mut()) {
        for (name, tool) in tools.iter_mut() {
            if BULK_TOGGLE_EXCLUDED.contains(&name.as_str()) {
                skipped.push(name.clone());
                continue;
            }
            tool["enabled"] = json!(req.enabled);
        }
    }
    save_skills_state(&state, &value)?;
    Ok(Json(json!({
        "all_enabled": req.enabled,
        // The page says the command runner is not part of the bulk
        // switch; this says which ones actually were left alone.
        "skipped": skipped,
    })))
}

// ---- skill resources -------------------------------------------------

pub async fn skills_files_list(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(skill_id): AxumPath<String>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    Ok(Json(list_skill_files_value(&state, &skill_id)?))
}

pub async fn skills_file_get(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath((skill_id, path)): AxumPath<(String, String)>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    let value = read_skill_value(&state, &skill_id, &path)?;
    let content = value
        .get("content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if content.as_bytes().iter().take(2048).any(|b| *b == 0) {
        return Err(AppError::BadRequest("二进制文件不支持在线编辑".into()));
    }
    Ok(Json(json!({
        "path": path,
        "content": content,
        "size": content.len(),
    })))
}

pub async fn skills_file_put(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath((skill_id, path)): AxumPath<(String, String)>,
    Json(req): Json<Value>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    if skill_is_builtin(&state, &skill_id) {
        return Err(AppError::Forbidden("内置技能不能修改资源".into()));
    }
    let content = req.get("content").and_then(|v| v.as_str()).unwrap_or("");
    if content.len() > 4 * 1024 * 1024 {
        return Err(AppError::PayloadTooLarge("资源超过 4 MB".into()));
    }
    let target = skill_resource_path(&state, &skill_id, &path)?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&target, content.as_bytes())?;
    Ok(Json(json!({"path": path, "size": content.len()})))
}

pub async fn skills_file_delete(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath((skill_id, path)): AxumPath<(String, String)>,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    if skill_is_builtin(&state, &skill_id) {
        return Err(AppError::Forbidden("内置技能不能修改资源".into()));
    }
    let target = skill_resource_path(&state, &skill_id, &path)?;
    if !target.is_file() {
        return Err(AppError::NotFound("找不到这个资源".into()));
    }
    std::fs::remove_file(&target)?;
    Ok(Json(json!({"deleted": path})))
}

pub async fn skills_files_upload(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath(skill_id): AxumPath<String>,
    mut multipart: Multipart,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    let mut files = Vec::new();
    let mut total = 0usize;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("读取上传内容失败：{e}")))?
    {
        let name = field.file_name().unwrap_or("").to_string();
        if name.is_empty() {
            continue;
        }
        let data = field
            .bytes()
            .await
            .map_err(|e| AppError::BadRequest(format!("读取上传内容失败：{e}")))?;
        total += data.len();
        if total > 50 * 1024 * 1024 {
            return Err(AppError::PayloadTooLarge("资源总大小超过 50 MB".into()));
        }
        files.push((name, data.to_vec()));
    }
    Ok(Json(add_skill_resources(&state, &skill_id, files)?))
}

pub async fn skills_file_download(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    AxumPath((skill_id, path)): AxumPath<(String, String)>,
) -> AppResult<Response> {
    crate::auth::ensure_admin(&user)?;
    let target = skill_resource_path(&state, &skill_id, &path)?;
    if !target.is_file() {
        return Err(AppError::NotFound("找不到这个资源".into()));
    }
    let data = std::fs::read(&target)?;
    let mime = mime_guess::from_path(&target)
        .first_or_octet_stream()
        .essence_str()
        .to_string();
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("download");
    let disposition = format!(
        "attachment; filename=\"{}\"; filename*=UTF-8''{}",
        name.replace('"', ""),
        percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC)
    );
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, mime),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        Body::from(data),
    )
        .into_response())
}

pub async fn skills_import_zip(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    mut multipart: Multipart,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    let mut data: Option<Vec<u8>> = None;
    let mut skill_id = String::new();
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("读取上传内容失败：{e}")))?
    {
        match field.name() {
            Some("skill_id") => {
                skill_id = field
                    .text()
                    .await
                    .map_err(|e| AppError::BadRequest(format!("读取 skill_id 失败：{e}")))?;
            }
            Some("file") => {
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|e| AppError::BadRequest(format!("读取 ZIP 失败：{e}")))?;
                data = Some(bytes.to_vec());
            }
            _ => {}
        }
    }
    let Some(data) = data else {
        return Err(AppError::BadRequest("没有收到 ZIP 文件".into()));
    };
    if data.len() > 50 * 1024 * 1024 {
        return Err(AppError::PayloadTooLarge("技能包超过 50 MB".into()));
    }
    Ok(Json(import_zip_skill(&state, &data, &skill_id)?))
}

pub async fn skills_import_files(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    mut multipart: Multipart,
) -> AppResult<Json<Value>> {
    crate::auth::ensure_admin(&user)?;
    let mut files = Vec::new();
    let mut skill_id = String::new();
    let mut total = 0usize;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("读取上传内容失败：{e}")))?
    {
        match field.name() {
            Some("skill_id") => {
                skill_id = field
                    .text()
                    .await
                    .map_err(|e| AppError::BadRequest(format!("读取 skill_id 失败：{e}")))?;
            }
            Some("files") => {
                let name = field.file_name().unwrap_or("").to_string();
                if name.is_empty() {
                    continue;
                }
                let data = field
                    .bytes()
                    .await
                    .map_err(|e| AppError::BadRequest(format!("读取文件失败：{e}")))?;
                total += data.len();
                if total > 50 * 1024 * 1024 {
                    return Err(AppError::PayloadTooLarge("技能包超过 50 MB".into()));
                }
                files.push((name, data.to_vec()));
            }
            _ => {}
        }
    }
    Ok(Json(import_files_skill(&state, files, &skill_id)?))
}
