//! Handing the skill to another agent.
//!
//! Three ways in, and they answer different questions:
//!
//! - `GET /api/connect/skill` -- what this is and how to install it.
//! - `GET /api/connect/skill/list` -- the same, plus the file list.
//! - `GET /api/connect/skill/file/{path}` -- one file of it.
//!
//! The first two are the same document.  The shorter path exists so
//! that the sentence a person says to their agent -- "install
//! http://host/api/connect/skill, the key is sfm_..." -- is a URL
//! that can be fetched as it stands.

use crate::error::AppResult;
use crate::models::AuthUser;
use crate::state::AppState;
use axum::body::Body;
use axum::extract::{Extension, Path as AxumPath, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::Value;
use std::sync::Arc;

/// What the skill is, what is in it, and how to install it.
pub async fn connect_skill(
    State(_state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    Ok(Json(crate::connect::manifest()))
}

/// The same document, under the name the file list is usually asked
/// for by.
pub async fn connect_skill_list(
    State(_state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    Ok(Json(crate::connect::manifest()))
}

/// One file of the skill.
///
/// The path may name a file in a subdirectory -- `scripts/sfm.py` --
/// because that is how the skill refers to its own parts.
pub async fn connect_skill_file(
    State(_state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
    AxumPath(path): AxumPath<String>,
) -> AppResult<Response> {
    let (mime, data) = crate::connect::file(&path)?;
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, mime),
            // The files change when the service does, and the agent
            // that fetched one wants the newest one next time.
            (header::CACHE_CONTROL, "no-cache".to_string()),
        ],
        Body::from(data),
    )
        .into_response())
}
