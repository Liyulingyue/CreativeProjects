use crate::auth::ensure_admin;
use crate::error::{AppError, AppResult};
use crate::files::UploadManager;
use crate::models::AuthUser;
use crate::models::*;
use crate::permissions::{check_access, AccessMode};
use crate::state::{AppState, ServiceEndpoints};
use crate::util::*;
use axum::body::Bytes;
use axum::extract::{Extension, Multipart, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;


// ---- auth ------------------------------------------------------------

pub async fn auth_status(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "requires_auth": state.auth.auth_required(),
        "has_password": state.auth.user_count().unwrap_or(0) > 0,
    }))
}

#[derive(Deserialize)]
pub struct LoginRequest {
    #[serde(default)]
    pub username: String,
    pub password: String,
}

pub async fn login(
    State(state): State<Arc<AppState>>,
    Json(req): Json<LoginRequest>,
) -> AppResult<Json<Value>> {
    let Some(user) = state.auth.verify_login(&req.username, &req.password)? else {
        crate::audit::record_as(
            &state,
            if req.username.trim().is_empty() { "admin" } else { req.username.trim() },
            "person",
            "auth.login_failed",
            "",
            "密码不对",
        );
        return Err(AppError::Unauthorized("用户名或密码不正确".into()));
    };
    let token = state.auth.issue_token(&user.username)?;
    crate::audit::record_as(&state, &user.username, "session", "auth.login", "", "");
    Ok(Json(json!({
        "token": token,
        "requires_auth": true,
        "username": user.username,
        "role": user.role,
    })))
}

pub async fn verify(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    if !state.auth.auth_required() {
        return Ok(Json(json!({"valid": true, "requires_auth": false})));
    }
    let token = bearer(&headers).ok_or_else(|| AppError::Unauthorized("没有登录".into()))?;
    match state.auth.authenticate_token(&token)? {
        Some(_) => Ok(Json(json!({"valid": true, "requires_auth": true}))),
        None => Err(AppError::Unauthorized("没有登录".into())),
    }
}

pub async fn logout(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Json<Value> {
    if let Some(token) = bearer(&headers) {
        if let Some(user) = state.auth.authenticate_token(&token).ok().flatten() {
            crate::audit::record(&state, &user, "auth.logout", "", "");
        }
        let _ = state.auth.revoke_token(&token);
    }
    Json(json!({"success": true}))
}

#[derive(Deserialize)]
pub struct ChangePasswordRequest {
    #[serde(default)]
    pub old_password: String,
    pub new_password: String,
}

pub async fn change_password(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<ChangePasswordRequest>,
) -> AppResult<Json<Value>> {
    let token = state
        .auth
        .change_password(&user, &req.old_password, &req.new_password)?;
    crate::audit::record(&state, &user, "auth.password_changed", &user.username, "");
    Ok(Json(json!({
        "success": true,
        "token": token,
        "message": "密码已更新",
    })))
}

fn bearer(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|v| v.trim().to_string())
}

// ---- API tokens ------------------------------------------------------

#[derive(Deserialize)]
pub struct CreateApiTokenRequest {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub scopes: Vec<String>,
    #[serde(default = "default_token_expiry_days")]
    pub expires_days: i64,
    /// What the key sees where no rule says otherwise: "all" or
    /// "none".  A key that starts out seeing nothing is a key whose
    /// owner meant to hand out a narrow view.
    #[serde(default)]
    pub default_mode: String,
    /// The most this key may ever do: "read" or "write".
    ///
    /// A key that is born read-only stays read-only, whatever the
    /// rules below it say.
    #[serde(default)]
    pub max_mode: String,
    /// Whether the key may run commands inside the sandbox.
    ///
    /// Off unless it is asked for: the sandbox gives a command the
    /// machine, and the sandbox itself is narrowed to what this key
    /// may see.
    #[serde(default)]
    pub sandbox: bool,
    /// Whether the plaintext is kept so the key can be viewed again
    /// from the list.  Off by default: a key that only has a hash is a
    /// key a copy of the database cannot leak.
    #[serde(default)]
    pub revealable: bool,
    /// Whether the key may delete for good instead of moving things to
    /// the trash.  Off by default, and only an administrator can sign
    /// a key with it.
    #[serde(default)]
    pub allow_permanent_delete: bool,
}

#[derive(Deserialize)]
pub struct RenameApiTokenRequest {
    /// The new label.  An empty one falls back to the moment the key
    /// was made.
    #[serde(default)]
    pub name: String,
}

fn default_token_expiry_days() -> i64 {
    365
}

pub async fn api_tokens_create(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<CreateApiTokenRequest>,
) -> AppResult<Json<Value>> {
    // A key does not hand out keys.  Otherwise a key could give itself
    // a brother with a wider view, and the narrower view would be a
    // setting rather than a boundary.
    if user.is_key() {
        return Err(AppError::Forbidden(
            "一把 key 不能签发另一把 key：这是管理员在键盘前做的事".into(),
        ));
    }
    if req.allow_permanent_delete && !user.is_admin_session() {
        return Err(AppError::Forbidden(
            "只有管理员可以签发允许永久删除的 key".into(),
        ));
    }
    let (mut info, token) = state.auth.create_api_token(
        &user,
        &req.name,
        &req.scopes,
        req.expires_days,
        &req.default_mode,
        &req.max_mode,
        req.sandbox,
        req.revealable,
    )?;
    if req.allow_permanent_delete {
        state
            .auth
            .set_token_permanent_delete(&user.id, &info.id, true)?;
        info.allow_permanent_delete = true;
    }
    crate::audit::record(
        &state,
        &user,
        "token.created",
        &info.id,
        &format!(
            "名字：{}；权限：{}；默认可见：{}；密钥权限：{}；沙箱：{}；明文：{}；永久删除：{}",
            info.name,
            info.scopes.join(","),
            info.default_mode,
            info.max_mode,
            if info.sandbox { "开" } else { "关" },
            if info.revealable { "留存" } else { "不留" },
            if info.allow_permanent_delete { "允许" } else { "不允许" }
        ),
    );
    Ok(Json(json!({
        "id": info.id,
        "name": info.name,
        "prefix": info.prefix,
        "scopes": info.scopes,
        "default_mode": info.default_mode,
        "max_mode": info.max_mode,
        "sandbox": info.sandbox,
        "allow_permanent_delete": info.allow_permanent_delete,
        "revealable": info.revealable,
        "created_at": info.created_at,
        "expires_at": info.expires_at,
        "token": token,
        "warning": if info.revealable {
            "完整密钥已经保留，以后在列表里还能再看。"
        } else {
            "这个 token 只显示一次，请现在保存。"
        },
    })))
}

// ---- the view of a key ------------------------------------------------

#[derive(Deserialize)]
pub struct AclRuleRequest {
    /// The path the rule is about, in the netdisk's own form.
    #[serde(default)]
    pub path: String,
    /// "none" (not even visible), "read" or "write".
    #[serde(default)]
    pub mode: String,
    /// Whose rule it is: "token" for this key alone, "all" for every
    /// key.  A rule of every key is how a folder that no key may see
    /// is written down once.
    #[serde(default)]
    pub scope: String,
}

#[derive(Deserialize)]
pub struct AclDefaultRequest {
    /// "all" or "none".
    #[serde(default)]
    pub mode: String,
}

/// The ceiling of a key: how much it may ever do.
///
/// "read" means the key may never change anything, whatever the rules
/// below it say.  "write" leaves it to the rules.
#[derive(Deserialize)]
pub struct AclPermissionRequest {
    /// "read" or "write".
    #[serde(default)]
    pub mode: String,
}

pub async fn api_token_acl(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    if !state.auth.token_exists(&id)? {
        return Err(AppError::NotFound("没有这个密钥".into()));
    }
    let default_mode = state.auth.token_default_mode(&id)?;
    let max_mode = state.auth.token_max_mode(&id)?;
    let rules = rules_with_existence(&state, state.auth.token_rules(&id)?)?;
    let global_rules = rules_with_existence(&state, state.auth.global_token_rules()?)?;
    Ok(Json(json!({
        "token_id": id,
        "default_mode": default_mode,
        "max_mode": max_mode,
        "rules": rules,
        "global_rules": global_rules,
    })))
}

/// The rules, each with a note of whether the place it names is still there.
///
/// A rule about a folder that has been renamed or removed says nothing
/// about anything, and nobody notices until a key turns out to see
/// something it should not.  Saying so on the page is cheaper than
/// finding out later.
fn rules_with_existence(
    state: &AppState,
    rules: Vec<crate::models::TokenRule>,
) -> AppResult<Vec<Value>> {
    let root = state.cfg.storage_root.clone();
    Ok(rules
        .into_iter()
        .map(|rule| {
            let exists = crate::util::resolve_under_root(&root, &rule.path)
                .map(|p| p.exists())
                .unwrap_or(false);
            json!({
                "id": rule.id,
                "path": rule.path,
                "mode": rule.mode,
                "created_at": rule.created_at,
                "exists": exists,
            })
        })
        .collect())
}

pub async fn api_token_acl_set(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(req): Json<AclRuleRequest>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    if !state.auth.token_exists(&id)? {
        return Err(AppError::NotFound("没有这个密钥".into()));
    }
    let subject = match req.scope.trim().to_ascii_lowercase().as_str() {
        "all" | "global" | "every" => crate::auth::ALL_KEYS.to_string(),
        _ => id.clone(),
    };
    let rule = state.auth.set_token_rule(&subject, &req.path, &req.mode)?;
    crate::audit::record(
        &state,
        &user,
        "token.rule_set",
        &req.path,
        &format!(
            "对象：{}；可见范围：{}",
            if subject == crate::auth::ALL_KEYS { "所有 key" } else { &id },
            req.mode
        ),
    );
    Ok(Json(json!(rule)))
}

pub async fn api_token_acl_delete(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(rule_id): axum::extract::Path<String>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    if !state.auth.delete_token_rule(&rule_id)? {
        return Err(AppError::NotFound("没有这条规则".into()));
    }
    crate::audit::record(&state, &user, "token.rule_deleted", &rule_id, "");
    Ok(Json(json!({"success": true, "id": rule_id})))
}

/// The rules that hold for every key.
///
/// They have their own place in the page rather than being a choice
/// on every rule of every key: "no key may see this folder" is one
/// thing, not one thing per key.
pub async fn api_global_acl(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    let rules = rules_with_existence(&state, state.auth.global_token_rules()?)?;
    Ok(Json(json!({"rules": rules})))
}

/// Give a rule that holds for every key.
pub async fn api_global_acl_set(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<AclRuleRequest>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    let rule = state
        .auth
        .set_token_rule(crate::auth::ALL_KEYS, &req.path, &req.mode)?;
    crate::audit::record(
        &state,
        &user,
        "token.rule_set",
        &req.path,
        &format!("对象：所有 key；可见范围：{}", req.mode),
    );
    Ok(Json(json!(rule)))
}

pub async fn api_token_acl_default(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(req): Json<AclDefaultRequest>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    if !state.auth.token_exists(&id)? {
        return Err(AppError::NotFound("没有这个密钥".into()));
    }
    let mode = state.auth.set_token_default_mode(&id, &req.mode)?;
    Ok(Json(json!({"default_mode": mode})))
}

/// The scopes of a key: whether it may read, and whether it may write.
///
/// These were fixed when the key was issued, which meant a key handed
/// out read-only could never be widened -- the only way was a new key
/// and a new secret everywhere.  They are read from the row on every
/// request, so changing them takes hold at once.
#[derive(Deserialize)]
pub struct TokenScopesRequest {
    pub scopes: Vec<String>,
}

pub async fn api_token_scopes(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(req): Json<TokenScopesRequest>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    if !state.auth.token_exists(&id)? {
        return Err(AppError::NotFound("没有这个密钥".into()));
    }
    let scopes = state.auth.set_token_scopes(&user, &id, &req.scopes)?;
    crate::audit::record(
        &state,
        &user,
        "token.scopes_set",
        &id,
        &format!("读/写：{}", scopes.join("、")),
    );
    Ok(Json(json!({"scopes": scopes})))
}

/// The ceiling of a key: how much it may ever do.
pub async fn api_token_acl_permission(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(req): Json<AclPermissionRequest>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    if !state.auth.token_exists(&id)? {
        return Err(AppError::NotFound("没有这个密钥".into()));
    }
    let mode = state.auth.set_token_max_mode(&id, &req.mode)?;
    crate::audit::record(
        &state,
        &user,
        "token.permission_set",
        &id,
        &format!("密钥权限：{mode}"),
    );
    Ok(Json(json!({"max_mode": mode})))
}

/// The keys of this account.
///
/// A key sees only itself.  The account it was issued from may hold
/// other keys -- the one the agent is using, the one a colleague has --
/// and their names and prefixes are none of the key's business.
pub async fn api_tokens_list(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    let mut tokens = state.auth.list_api_tokens(&user.id)?;
    if let Some(token_id) = user.token_id.as_deref() {
        tokens.retain(|token| token.id == token_id);
    }
    Ok(Json(json!({"tokens": tokens, "count": tokens.len()})))
}

/// Give a key a new secret.
///
/// The key keeps its name, its scopes and its visible directories;
/// only the secret changes, and the old one stops working at once.
/// This is the way out of "the copy of the token is lost" without
/// re-doing the whole setup of the key.
///
/// The body is optional: `{"revealable": true|false}` flips whether
/// the new plaintext is kept for viewing again.  Left out, the key
/// keeps the choice it was signed with.
pub async fn api_token_rotate(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(id): axum::extract::Path<String>,
    body: Bytes,
) -> AppResult<Json<Value>> {
    // A key may rotate itself, and nothing else: the other keys of
    // the account it was issued from are not its to touch.
    if let Some(token_id) = user.token_id.as_deref() {
        if token_id != id {
            return Err(AppError::Forbidden("这把 key 只能换自己的".into()));
        }
    }
    #[derive(Deserialize, Default)]
    struct RotateRequest {
        #[serde(default)]
        revealable: Option<bool>,
    }
    let req: RotateRequest = if body.is_empty() {
        RotateRequest::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|_| AppError::BadRequest("请求体不是 JSON".into()))?
    };
    let Some(token) = state.auth.rotate_api_token(&user.id, &id, req.revealable)? else {
        return Err(AppError::NotFound("找不到这个 token".into()));
    };
    let revealable = state
        .auth
        .reveal_api_token(&user.id, &id)
        .map(|secret| matches!(secret, crate::auth::TokenSecret::Stored(_)))?;
    crate::audit::record(
        &state,
        &user,
        "token.rotated",
        &id,
        &format!("明文：{}", if revealable { "留存" } else { "不留" }),
    );
    Ok(Json(json!({
        "success": true,
        "id": id,
        "token": token,
        "revealable": revealable,
        "warning": if revealable {
            "旧密钥已经失效 —— 正在用它的脚本要换成这一把。新的明文已经保留，以后还能再看。"
        } else {
            "旧密钥已经失效 —— 正在用它的脚本要换成这一把。"
        },
    })))
}

/// Look at a key's plaintext again.
///
/// Only works for a key signed as "can be viewed again"; a "shown
/// once" key has only its hash, and the answer says so.
pub async fn api_token_secret(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> AppResult<Json<Value>> {
    if let Some(token_id) = user.token_id.as_deref() {
        if token_id != id {
            return Err(AppError::Forbidden("这把 key 只能看自己的".into()));
        }
    }
    match state.auth.reveal_api_token(&user.id, &id)? {
        crate::auth::TokenSecret::NotFound => {
            Err(AppError::NotFound("找不到这个 token".into()))
        }
        crate::auth::TokenSecret::ShowOnce => Err(AppError::Conflict(
            "这把 key 签发时选了单次可见，服务器只留了哈希，给不出明文 —— 想再看到它，点「换一把」。"
                .into(),
        )),
        crate::auth::TokenSecret::Stored(token) => Ok(Json(json!({
            "id": id,
            "token": token,
        }))),
    }
}

/// Stop keeping the plaintext.
///
/// The secret itself is not touched: the key keeps working exactly as
/// it did; it just cannot be looked at from the list any more.
pub async fn api_token_hide(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> AppResult<Json<Value>> {
    if let Some(token_id) = user.token_id.as_deref() {
        if token_id != id {
            return Err(AppError::Forbidden("这把 key 只能改自己的".into()));
        }
    }
    if !state.auth.hide_api_token(&user.id, &id)? {
        return Err(AppError::NotFound("找不到这个 token".into()));
    }
    crate::audit::record(&state, &user, "token.hidden", &id, "不再留存明文");
    Ok(Json(json!({"success": true, "id": id, "revealable": false})))
}

/// Rename a key.
///
/// The name is the only label a key carries, and it is what tells two
/// keys apart in the list -- so it is worth being able to fix one
/// that was named carelessly.  It grants nothing and takes nothing
/// away, which is why this is allowed where revoking is careful.
pub async fn api_token_rename(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(req): Json<RenameApiTokenRequest>,
) -> AppResult<Json<Value>> {
    // A key may rename itself, and nothing else: the other keys of
    // the account it was issued from are not its to touch.
    if let Some(token_id) = user.token_id.as_deref() {
        if token_id != id {
            return Err(AppError::Forbidden("这把 key 只能改自己的名字".into()));
        }
    }
    let (old, new) = state
        .auth
        .rename_api_token(&user.id, &id, &req.name)?
        .ok_or_else(|| AppError::NotFound("找不到这个 token".into()))?;
    crate::audit::record(&state, &user, "token.renamed", &id, &format!("{old} → {new}"));
    Ok(Json(json!({"success": true, "id": id, "name": new})))
}

/// Call a key back.
///
/// A key may call itself back, and nothing else: the keys of the
/// account it was issued from are not its to destroy.
pub async fn api_tokens_revoke(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> AppResult<Json<Value>> {
    if let Some(token_id) = user.token_id.as_deref() {
        if token_id != id {
            return Err(AppError::Forbidden("这把 key 只能吊销自己".into()));
        }
    }
    if !state.auth.revoke_api_token(&user.id, &id)? {
        return Err(AppError::NotFound("找不到这个 token".into()));
    }
    crate::audit::record(&state, &user, "token.revoked", &id, "");
    Ok(Json(json!({"success": true})))
}

/// Whether this key may run commands in the sandbox.
///
/// The sandbox gives a command the machine.  It is not handed out by
/// accident: it is off for every key, and the administrator turns it
/// on for the one key that needs it.  What the command sees of the
/// netdisk is that key's own view.
pub async fn api_token_sandbox(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(req): Json<SandboxRequest>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    if !state.auth.set_token_sandbox(&id, req.enabled)? {
        return Err(AppError::NotFound("找不到这个 token".into()));
    }
    crate::audit::record(
        &state,
        &user,
        "token.sandbox_changed",
        &id,
        if req.enabled { "开启沙箱" } else { "关闭沙箱" },
    );
    Ok(Json(json!({"success": true, "id": id, "sandbox": req.enabled})))
}

#[derive(Deserialize)]
pub struct SandboxRequest {
    pub enabled: bool,
}

/// Whether this key may delete for good instead of moving things to
/// the trash.
///
/// Off for every key until an administrator says otherwise: a key is
/// what an agent holds, and an agent that can skip the trash can empty
/// the netdisk with one call.
pub async fn api_token_permanent_delete(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(req): Json<SandboxRequest>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    if !state
        .auth
        .set_token_permanent_delete(&user.id, &id, req.enabled)?
    {
        return Err(AppError::NotFound("找不到这个 token".into()));
    }
    crate::audit::record(
        &state,
        &user,
        "token.permanent_delete_set",
        &id,
        if req.enabled {
            "允许永久删除"
        } else {
            "不允许永久删除"
        },
    );
    Ok(Json(json!({
        "success": true,
        "id": id,
        "allow_permanent_delete": req.enabled,
    })))
}

// ---- the audit log ----------------------------------------------------

#[derive(Deserialize)]
pub struct AuditQuery {
    #[serde(default)]
    pub limit: i64,
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub action: Option<String>,
}

/// The midnight at the start of a day, in this machine's own time.
///
/// The day is given as it is written on a calendar -- "2026-12-01" --
/// because that is how a person reads it.  The time of day is the
/// start of it: everything before that moment goes.
fn midnight_of(day: &str) -> AppResult<i64> {
    let day = day.trim();
    let mut parts = day.split('-');
    let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(AppError::BadRequest("日期写成 2026-12-01 这样的样子".into()));
    };
    if parts.next().is_some() {
        return Err(AppError::BadRequest("日期写成 2026-12-01 这样的样子".into()));
    }
    let (Ok(y), Ok(m), Ok(d)) = (
        y.parse::<i32>(),
        m.parse::<u32>(),
        d.parse::<u32>(),
    ) else {
        return Err(AppError::BadRequest("日期写成 2026-12-01 这样的样子".into()));
    };
    let Some(date) = chrono::NaiveDate::from_ymd_opt(y, m, d) else {
        return Err(AppError::BadRequest("没有这一天".into()));
    };
    let midnight = date
        .and_hms_opt(0, 0, 0)
        .ok_or_else(|| AppError::BadRequest("没有这一天".into()))?;
    use chrono::TimeZone;
    Ok(chrono::Local
        .from_local_datetime(&midnight)
        .earliest()
        .map(|dt| dt.timestamp())
        .unwrap_or_else(|| midnight.and_utc().timestamp()))
}

/// What was done, and by whom.
///
/// The administrator's own record: who deleted what, who was given
/// which key, who changed which rule.
pub async fn audit_list(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<AuditQuery>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    let entries = crate::audit::list(
        &state,
        q.limit.clamp(1, 1000),
        q.actor.as_deref(),
        q.action.as_deref(),
    )?;
    Ok(Json(json!({
        "entries": entries,
        "count": entries.len(),
        "total": crate::audit::count(&state),
    })))
}

/// Throw away the entries older than a day.
///
/// The administrator's own hand: the log is a record, and a record
/// that cannot be thrown away grows forever.  What goes is written
/// down, so the throwing away is on the record too.
pub async fn audit_delete(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<AuditDeleteQuery>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    let before = midnight_of(&q.before)?;
    let removed = crate::audit::delete_before(&state, before)?;
    crate::audit::record(
        &state,
        &user,
        "audit.pruned",
        &q.before,
        &format!("删掉了 {} 条更早的记录", removed),
    );
    Ok(Json(json!({"success": true, "removed": removed, "before": q.before})))
}

#[derive(Deserialize)]
pub struct AuditDeleteQuery {
    /// The day, written as it is on a calendar: "2026-12-01".
    #[serde(default)]
    pub before: String,
}

// ---- the storage root ------------------------------------------------

/// Whether the storage root is really there.
///
/// A disk of its own can be unplugged, and the path stays behind as
/// an empty directory on the system disk.  This says which of the two
/// it is, so that the page can say it out loud.
pub async fn fs_storage_status(
    State(state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
) -> Json<Value> {
    Json(json!({
        "storage": crate::storage::info(&state),
        "missing_index": crate::search::missing_count(&state),
    }))
}

/// The index rows whose files are not there.
pub async fn index_missing(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    let entries = crate::search::missing_index(&state)?;
    Ok(Json(json!({
        "entries": entries,
        "count": entries.len(),
    })))
}

/// Forget the index rows whose files are not there.
///
/// The administrator saying "these are gone for good".
pub async fn index_missing_clear(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    let removed = crate::search::clear_missing_index(&state)?;
    crate::audit::record(
        &state,
        &user,
        "index.missing_cleared",
        "",
        &format!("清掉了 {removed} 条指向丢失文件的索引"),
    );
    Ok(Json(json!({"success": true, "removed": removed})))
}

// ---- files -----------------------------------------------------------

#[derive(Deserialize)]
pub struct BrowseQuery {
    pub path: Option<String>,
}

pub async fn fs_browse(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<BrowseQuery>,
) -> AppResult<Json<BrowseResult>> {
    // The listing comes back without the size of the directories in
    // it: finding those means walking the tree, and on a disk full of
    // archives that walk takes seconds.  The page asks for them
    // afterwards, in `/api/fs/dir_sizes`.
    //
    // The listing itself still touches the disk -- it reads the
    // directory and the metadata of every entry -- so it happens on a
    // blocking thread, where it does not hold up the other requests.
    let requested = q.path.clone();
    let state = state.clone();
    let user = user.clone();
    let result = tokio::task::spawn_blocking(move || {
        crate::files::browse(&state, &user, requested.as_deref())
    })
    .await
    .map_err(|e| AppError::internal(format!("列目录时出了内部错误：{e}")))?;
    Ok(Json(result?))
}

/// The size of every directory in a listing.
///
/// The walk stops when the browser goes away: the request is dropped,
/// the guard below sets the flag, and the walk notices at its next
/// checkpoint.  Nobody is left waiting for a number that nobody
/// wants.
pub async fn fs_dir_sizes(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<BrowseQuery>,
) -> AppResult<Json<Vec<DirSize>>> {
    let target = resolve_under_root(
        &state.cfg.storage_root,
        q.path.as_deref().unwrap_or("/"),
    )?;
    check_access(&state, &user, &target, AccessMode::Read)?;
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let guard = crate::sizes::CancelOnDrop::new(&cancel);
    let state2 = state.clone();
    let sizes = tokio::task::spawn_blocking(move || {
        crate::sizes::listing_sizes(&state2, &target, cancel)
    })
    .await
    .map_err(|e| AppError::internal(format!("算目录大小时出了内部错误：{e}")))?;
    drop(guard);
    Ok(Json(
        sizes
            .into_iter()
            .map(|(path, size)| DirSize { path, size })
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct TreeQuery {
    pub path: Option<String>,
    pub depth: Option<usize>,
}

pub async fn fs_tree(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<TreeQuery>,
) -> AppResult<Json<TreeNode>> {
    Ok(Json(crate::files::tree(
        &state,
        &user,
        q.path.as_deref(),
        q.depth.unwrap_or(2).clamp(1, 8),
    )?))
}

#[derive(Deserialize)]
pub struct CreateFolderRequest {
    pub path: String,
    pub name: String,
}

pub async fn fs_create_folder(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<CreateFolderRequest>,
) -> AppResult<Json<FileOperation>> {
    Ok(Json(crate::files::create_folder(
        &state, &user, &req.path, &req.name,
    )?))
}

#[derive(Deserialize)]
pub struct MoveRequest {
    pub src: String,
    pub dest: String,
    #[serde(default)]
    pub overwrite: String,
}

pub async fn fs_move(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<MoveRequest>,
) -> AppResult<Json<FileOperation>> {
    Ok(Json(crate::files::move_path(
        &state,
        &user,
        &req.src,
        &req.dest,
        if req.overwrite.is_empty() {
            "never"
        } else {
            &req.overwrite
        },
    )?))
}

pub async fn fs_copy(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<MoveRequest>,
) -> AppResult<Json<FileOperation>> {
    Ok(Json(crate::files::copy_path(
        &state,
        &user,
        &req.src,
        &req.dest,
        if req.overwrite.is_empty() {
            "never"
        } else {
            &req.overwrite
        },
    )?))
}

#[derive(Deserialize)]
pub struct DeleteRequest {
    pub path: String,
    #[serde(default)]
    pub permanent: bool,
}

pub async fn fs_delete(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<DeleteRequest>,
) -> AppResult<Json<FileOperation>> {
    Ok(Json(crate::files::delete_path(
        &state,
        &user,
        &req.path,
        req.permanent,
    )?))
}

#[derive(Deserialize)]
pub struct BatchRequest {
    pub action: String,
    pub paths: Vec<String>,
    #[serde(default)]
    pub dest: String,
}

pub async fn fs_batch(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<BatchRequest>,
) -> AppResult<Json<Value>> {
    Ok(Json(crate::files::batch(
        &state,
        &user,
        &req.action,
        &req.paths,
        &req.dest,
    )?))
}

#[derive(Deserialize)]
pub struct PathQuery {
    pub path: String,
}

pub async fn fs_info(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<PathQuery>,
) -> AppResult<Json<FileNode>> {
    let target = resolve_under_root(&state.cfg.storage_root, &q.path)?;
    check_access(&state, &user, &target, AccessMode::Read)?;
    Ok(Json(crate::files::file_node(&state, &target)?))
}

/// What the service knows about a path.
///
/// The administrator asks this of a folder: will the index read it,
/// and who else can see it.  The keys and the accounts are only in
/// the answer for an administrator -- who holds a key is not
/// something an ordinary user gets to know.
pub async fn fs_inspect(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<PathQuery>,
) -> AppResult<Json<PathInspection>> {
    Ok(Json(crate::inspect::inspect_path(&state, &user, &q.path)?))
}

/// What the cold backup holds of this place in the netdisk.
///
/// The cold backup is a mirror on another disk, so the answer is a
/// comparison with the copy over there: is my stuff there, and is it
/// still the same?
pub async fn fs_backup_status(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<PathQuery>,
) -> AppResult<Json<BackupPathStatus>> {
    let target = crate::util::resolve_under_root(&state.cfg.storage_root, &q.path)?;
    check_access(&state, &user, &target, AccessMode::Read)?;
    let mut status = crate::backup::path_status(&state, &target)?;
    // Where the cold backup lives is the deployment's business: an
    // ordinary user is told whether their folder is safe, not where
    // the other disk is.
    if !user.is_admin_session() {
        status.backup_path.clear();
    }
    Ok(Json(status))
}

#[derive(Deserialize)]
pub struct ContentQuery {
    pub path: String,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "default_content_limit")]
    pub limit: usize,
}

fn default_content_limit() -> usize {
    50_000
}

pub async fn fs_content(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<ContentQuery>,
) -> AppResult<Json<Value>> {
    Ok(Json(crate::files::read_content(
        &state,
        &user,
        &q.path,
        q.offset,
        q.limit.clamp(1, 200_000),
    )?))
}

// ---- writing text ----------------------------------------------------

/// The file to change, and where in it.
#[derive(Deserialize)]
pub struct ContentWriteQuery {
    pub path: String,
    /// Where in the file to write, counted in characters.
    #[serde(default)]
    pub offset: usize,
    /// How many characters to replace.  Without it, the rest of the
    /// file is replaced.
    #[serde(default)]
    pub length: Option<usize>,
}

/// The text to write, and the version it was written against.
#[derive(Deserialize)]
pub struct ContentWriteBody {
    /// What to write.  An empty text is not the same as no text: an
    /// empty text takes something away.
    #[serde(default)]
    pub text: Option<String>,
    /// The hash of the file as it was when it was read.
    ///
    /// The same thing may be said in the `If-Match` header, and the
    /// header wins.
    #[serde(default)]
    pub if_match: Option<String>,
}

/// The condition on a write: the header first, then the body.
fn condition(headers: &HeaderMap, body: Option<&str>) -> Option<String> {
    headers
        .get(header::IF_MATCH)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.to_string())
        .or_else(|| body.map(|value| value.to_string()))
}

/// The text of a write, or a word about why there is none.
fn wanted_text(body: ContentWriteBody) -> AppResult<(String, Option<String>)> {
    let ContentWriteBody { text, if_match } = body;
    let text = text
        .ok_or_else(|| AppError::BadRequest("请求里没有 text：要说清楚写什么".into()))?;
    Ok((text, if_match))
}

/// Put a whole new text in the file.
pub async fn fs_content_write(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<ContentWriteQuery>,
    headers: HeaderMap,
    Json(body): Json<ContentWriteBody>,
) -> AppResult<Json<Value>> {
    let (text, if_match) = wanted_text(body)?;
    let if_match = condition(&headers, if_match.as_deref());
    Ok(Json(
        crate::content::write_whole(&state, &user, &q.path, text, if_match.as_deref()).await?,
    ))
}

/// Replace so many characters of the file with something else.
pub async fn fs_content_range(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<ContentWriteQuery>,
    headers: HeaderMap,
    Json(body): Json<ContentWriteBody>,
) -> AppResult<Json<Value>> {
    let (text, if_match) = wanted_text(body)?;
    let if_match = condition(&headers, if_match.as_deref());
    Ok(Json(
        crate::content::replace_range(
            &state,
            &user,
            &q.path,
            q.offset,
            q.length,
            text,
            if_match.as_deref(),
        )
        .await?,
    ))
}

/// Put text at the end of the file.
pub async fn fs_content_append(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<PathQuery>,
    headers: HeaderMap,
    Json(body): Json<ContentWriteBody>,
) -> AppResult<Json<Value>> {
    let (text, if_match) = wanted_text(body)?;
    let if_match = condition(&headers, if_match.as_deref());
    Ok(Json(
        crate::content::append(&state, &user, &q.path, text, if_match.as_deref()).await?,
    ))
}

/// Which piece of a file, and which file.
#[derive(Deserialize)]
pub struct UnitQuery {
    pub path: String,
    /// Which piece of the file.  The list from `GET /api/fs/units`
    /// says which numbers there are.
    #[serde(default)]
    pub id: Option<usize>,
}

/// The piece a request is about.
fn wanted_unit(query: &UnitQuery) -> AppResult<usize> {
    query.id.ok_or_else(|| {
        AppError::BadRequest("没有说要第几块：先看看 /api/fs/units 的清单".into())
    })
}

/// The pieces a file is made of.
pub async fn fs_units(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<PathQuery>,
) -> AppResult<Json<Value>> {
    Ok(Json(crate::units::list(&state, &user, &q.path)?))
}

/// One piece of a file.
pub async fn fs_unit(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<UnitQuery>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let id = wanted_unit(&q)?;
    let if_match = condition(&headers, None);
    Ok(Json(crate::units::read(
        &state,
        &user,
        &q.path,
        id,
        if_match.as_deref(),
    )?))
}

/// Replace the text under a piece.
pub async fn fs_unit_write(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<UnitQuery>,
    headers: HeaderMap,
    Json(body): Json<ContentWriteBody>,
) -> AppResult<Json<Value>> {
    let id = wanted_unit(&q)?;
    let (text, if_match) = wanted_text(body)?;
    let if_match = condition(&headers, if_match.as_deref());
    Ok(Json(
        crate::units::replace(&state, &user, &q.path, id, text, if_match.as_deref()).await?,
    ))
}

/// Put text at the end of the text under a piece.
pub async fn fs_unit_append(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<UnitQuery>,
    headers: HeaderMap,
    Json(body): Json<ContentWriteBody>,
) -> AppResult<Json<Value>> {
    let id = wanted_unit(&q)?;
    let (text, if_match) = wanted_text(body)?;
    let if_match = condition(&headers, if_match.as_deref());
    Ok(Json(
        crate::units::append(&state, &user, &q.path, id, text, if_match.as_deref()).await?,
    ))
}

pub async fn fs_preview(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<PathQuery>,
) -> AppResult<Json<Value>> {
    Ok(Json(crate::files::preview(&state, &user, &q.path)?))
}

pub async fn fs_download(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<PathQuery>,
    headers: HeaderMap,
) -> AppResult<Response> {
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    crate::files::download_response(&state, &user, &q.path, range).await
}

/// The file, with the header that says "show it" instead of "save it".
///
/// A PDF put in an iframe is saved to disk rather than shown when the
/// server says "attachment", and the page comes up blank.  This is the
/// same file with the same permission -- only the header differs.
pub async fn fs_inline(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<PathQuery>,
    headers: HeaderMap,
) -> AppResult<Response> {
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    crate::files::inline_response(&state, &user, &q.path, range).await
}

pub async fn fs_download_zip(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<PathQuery>,
) -> AppResult<Response> {
    crate::files::download_zip_response(&state, &user, &q.path).await
}

#[derive(Deserialize)]
pub struct StreamTokenRequest {
    pub path: String,
    #[serde(default = "default_ttl")]
    pub ttl: i64,
    #[serde(default)]
    pub archive: bool,
    /// The URL is for showing the file, not for saving it.
    ///
    /// A PDF in an iframe is saved to disk when the server says
    /// "attachment", and the page comes up blank.  This is the
    /// difference between a preview that works and one that does not.
    #[serde(default)]
    pub inline: bool,
}

fn default_ttl() -> i64 {
    600
}

pub async fn fs_stream_token(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<StreamTokenRequest>,
) -> AppResult<Json<Value>> {
    let target = resolve_under_root(&state.cfg.storage_root, &req.path)?;
    check_access(&state, &user, &target, AccessMode::Read)?;
    if !target.exists() {
        return Err(AppError::NotFound("找不到这个文件".into()));
    }
    if req.archive && !target.is_dir() {
        return Err(AppError::BadRequest("不是一个目录".into()));
    }
    if !req.archive && !target.is_file() {
        return Err(AppError::NotFound("找不到这个文件".into()));
    }
    // The URL is good for one file for a while.  A long one matters
    // for listening: an audiobook track runs longer than an hour, and
    // seeking in it asks for the file again -- with an address that
    // had run out, the seek would fail in the middle of a sentence.
    let ttl = req.ttl.clamp(60, 4 * 3600);
    let (token, expires_at) = state
        .auth
        .issue_stream_token(&target.to_string_lossy(), ttl);
    let endpoint = if req.archive {
        "download-zip"
    } else if req.inline {
        "inline"
    } else {
        "download"
    };
    let encoded =
        percent_encoding::utf8_percent_encode(&req.path, percent_encoding::NON_ALPHANUMERIC);
    Ok(Json(json!({
        "token": token,
        "expires_at": expires_at,
        "url": format!("/api/fs/{endpoint}?path={encoded}&st={token}"),
    })))
}

#[derive(Deserialize)]
pub struct UploadQuery {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub overwrite: String,
}

pub async fn fs_upload(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<UploadQuery>,
    mut multipart: Multipart,
) -> AppResult<Response> {
    let target_dir = resolve_under_root(&state.cfg.storage_root, &q.path)?;
    check_access(&state, &user, &target_dir, AccessMode::Write)?;
    if !target_dir.is_dir() {
        return Err(AppError::BadRequest("目标不是一个目录".into()));
    }
    let overwrite = if q.overwrite.is_empty() {
        "never"
    } else {
        &q.overwrite
    };
    // An overwrite mode nobody recognises is a mistake in the request, and
    // it is caught before anything is written. Left to the file-by-file
    // path it was only noticed when the target happened to exist, and
    // then it surfaced as a server error rather than as the mistake it is.
    if !matches!(overwrite, "never" | "rename" | "replace") {
        return Err(AppError::BadRequest(format!(
            "不认识的覆盖方式：{overwrite}"
        )));
    }
    let mut uploaded = Vec::new();
    // Fields that carried no filename at all are plain form values, not
    // files. They are listed in the reply so that a client which sent
    // three files and got none back can see what happened to them.
    let mut skipped: Vec<String> = Vec::new();
    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("读取上传内容失败：{e}")))?
    {
        // The raw header is read rather than the parser's idea of the
        // filename: the parser does not know the RFC 5987 form, and a
        // file sent that way used to disappear without a word. The
        // header is read as bytes because a name that is not ASCII
        // arrives as bytes, and a browser sends it that way.
        let filename = match field.headers().get(header::CONTENT_DISPOSITION) {
            Some(value) => match multipart_filename(value.as_bytes()) {
                Ok(Some(name)) => Some(name),
                Ok(None) => None,
                Err(e) => return Err(AppError::BadRequest(format!("文件名不合法：{e}"))),
            },
            None => field.file_name().map(|s| s.to_string()),
        };
        let Some(filename) = filename else {
            skipped.push(field.name().unwrap_or("").to_string());
            continue;
        };
        let Some(name) = safe_filename(&filename) else {
            return Err(AppError::BadRequest("文件名不合法".into()));
        };
        let mut dest = target_dir.join(&name);
        if dest.exists() && dest.is_dir() {
            return Err(AppError::Conflict(format!(
                "{name} 是一个文件夹，不能用文件替换"
            )));
        }
        if dest.exists() {
            match overwrite {
                "never" => {
                    let st = dest.metadata()?;
                    return Ok((
                        StatusCode::CONFLICT,
                        Json(json!({
                            "detail": {
                                "message": format!("{name} 已经存在"),
                                "name": name,
                                "size": st.len(),
                                "modified": st.modified().ok().map(format_human).unwrap_or_default(),
                            }
                        })),
                    )
                        .into_response());
                }
                "rename" => dest = free_name(&target_dir, &name),
                "replace" => {
                    crate::versions::snapshot(&state, &dest, "被上传的新文件覆盖")?;
                }
                other => {
                    return Err(AppError::BadRequest(format!(
                        "不认识的覆盖方式：{other}"
                    )));
                }
            }
        }
        let tmp = temp_name_for(&dest);
        let mut file = tokio::fs::File::create(&tmp).await?;
        while let Some(chunk) = field
            .chunk()
            .await
            .map_err(|e| AppError::BadRequest(format!("读取上传内容失败：{e}")))?
        {
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        drop(file);
        move_into_place(&tmp, &dest, overwrite == "replace").map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            AppError::internal(e)
        })?;
        let size = dest.metadata().map(|m| m.len()).unwrap_or(0);
        crate::upload_log::record(&state, Some(&user), &dest, size);
        uploaded.push(name);
    }
    state.invalidate_size(&target_dir);
    let mut response = json!({
        "success": true,
        "uploaded": uploaded,
        "count": uploaded.len(),
    });
    if !skipped.is_empty() {
        response["skipped"] = json!(skipped);
    }
    Ok(Json(response).into_response())
}

#[derive(Deserialize)]
pub struct UploadInitQuery {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub total_chunks: u32,
    #[serde(default)]
    pub rel_dir: String,
    #[serde(default)]
    pub fingerprint: String,
}

pub async fn fs_upload_init(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<UploadInitQuery>,
) -> AppResult<Json<Value>> {
    // The chunks are written into the storage root before they are
    // put in place, so an upload into an unplugged disk would leave
    // pieces of it on the system disk.
    crate::storage::ensure_writable(&state)?;
    let target_dir = resolve_under_root(&state.cfg.storage_root, &q.path)?;
    check_access(&state, &user, &target_dir, AccessMode::Write)?;
    if !target_dir.is_dir() {
        return Err(AppError::BadRequest("目标不是一个目录".into()));
    }
    let Some(name) = safe_filename(&q.name) else {
        return Err(AppError::BadRequest("文件名不合法".into()));
    };
    if q.total_chunks == 0 || q.total_chunks > 1_000_000 {
        return Err(AppError::BadRequest("分片数量不合法".into()));
    }
    let sub = crate::files::safe_subdir(&target_dir, &q.rel_dir)?;
    check_access(&state, &user, &sub.join(&name), AccessMode::Write)?;
    crate::storage::ensure_no_case_conflict(&state, &sub, &name)?;
    let manager = UploadManager::new(&state);
    let owner = user.username.clone();
    let result = manager.init(
        &target_dir,
        &name,
        q.size,
        q.total_chunks,
        &q.rel_dir,
        &owner,
        q.fingerprint.trim(),
    )?;
    Ok(Json(result))
}

#[derive(Deserialize)]
pub struct UploadChunkQuery {
    pub upload_id: String,
    #[serde(default)]
    pub index: u32,
}

pub async fn fs_upload_chunk(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<UploadChunkQuery>,
    body: Bytes,
) -> AppResult<Json<Value>> {
    let manager = UploadManager::new(&state);
    let target = manager.target_path(&state, &q.upload_id)?;
    check_access(&state, &user, &target, AccessMode::Write)?;
    Ok(Json(manager.write_chunk(&q.upload_id, q.index, &body)?))
}

pub async fn fs_upload_status(
    State(state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
    Query(q): Query<UploadIdQuery>,
) -> AppResult<Json<Value>> {
    Ok(Json(UploadManager::new(&state).status(&q.upload_id)?))
}

#[derive(Deserialize)]
pub struct UploadIdQuery {
    pub upload_id: String,
}

#[derive(Deserialize)]
pub struct UploadCompleteQuery {
    pub upload_id: String,
    #[serde(default)]
    pub overwrite: String,
}

pub async fn fs_upload_complete(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<UploadCompleteQuery>,
) -> AppResult<Json<Value>> {
    let manager = UploadManager::new(&state);
    let target = manager.target_path(&state, &q.upload_id)?;
    check_access(&state, &user, &target, AccessMode::Write)?;
    let overwrite = if q.overwrite.is_empty() {
        "never"
    } else {
        &q.overwrite
    };
    Ok(Json(manager.complete(&state, &q.upload_id, overwrite)?))
}

pub async fn fs_upload_abandon(
    State(state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
    Query(q): Query<UploadIdQuery>,
) -> AppResult<Json<Value>> {
    Ok(Json(UploadManager::new(&state).abandon(&q.upload_id)?))
}

// ---- thumbnails ------------------------------------------------------

#[derive(Deserialize)]
pub struct ThumbnailQuery {
    pub path: String,
    #[serde(default = "default_thumb_size")]
    pub size: u32,
    #[serde(default)]
    pub tt: String,
}

fn default_thumb_size() -> u32 {
    256
}

pub async fn thumbnails(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ThumbnailQuery>,
    headers: HeaderMap,
) -> AppResult<Response> {
    let target = resolve_under_root(&state.cfg.storage_root, &q.path)?;
    let user = if !q.tt.is_empty()
        && state
            .auth
            .verify_directory_token(&target.to_string_lossy(), &q.tt)
    {
        AuthUser::anonymous_admin()
    } else {
        let token = bearer(&headers).ok_or_else(|| AppError::Unauthorized("没有登录".into()))?;
        state
            .auth
            .authenticate_token(&token)?
            .ok_or_else(|| AppError::Unauthorized("没有登录".into()))?
    };
    let bytes = crate::files::thumbnail(&state, &user, &q.path, q.size).await?;
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        bytes,
    )
        .into_response())
}

pub async fn fs_thumbnail(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<ThumbnailQuery>,
) -> AppResult<Response> {
    let bytes = crate::files::thumbnail(&state, &user, &q.path, q.size).await?;
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        bytes,
    )
        .into_response())
}

// ---- trash -----------------------------------------------------------

pub async fn fs_trash(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> Json<TrashListing> {
    let retention = state.retention_days();
    Json(crate::trash::listing(&state, &user, retention))
}

// The bin records who deleted what. A person may restore or shred
// their own deletions; the trash module refuses anybody else's entry.
// Emptying the bin reaches into everybody's deletions at once, so that
// one -- and the retention sweep -- stay with the administrator.
pub async fn fs_trash_restore(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(entry_id): axum::extract::Path<String>,
) -> AppResult<Json<Value>> {
    let result = crate::trash::restore(&state, &user, &entry_id)?;
    crate::audit::record(&state, &user, "file.restored", &entry_id, "从回收站取回");
    Ok(Json(result))
}

pub async fn fs_trash_purge(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(entry_id): axum::extract::Path<String>,
) -> AppResult<Json<Value>> {
    let result = crate::trash::purge(&state, &user, &entry_id)?;
    crate::audit::record(&state, &user, "file.purged", &entry_id, "彻底销毁");
    Ok(Json(result))
}

pub async fn fs_trash_empty(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    crate::audit::record(&state, &user, "trash.emptied", "", "清空了回收站");
    Ok(Json(crate::trash::empty(&state)?))
}

pub async fn fs_trash_purge_expired(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    let removed = crate::trash::purge_expired(&state, state.retention_days())?;
    crate::audit::record(
        &state,
        &user,
        "trash.purged_expired",
        "",
        &format!("清掉 {} 项过期的东西", removed.len()),
    );
    Ok(Json(json!({"removed": removed.len(), "entries": removed})))
}

pub async fn fs_trash_log(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    Ok(Json(
        json!({"entries": crate::trash::log(&state, &user)?}),
    ))
}

// ---- versions --------------------------------------------------------

pub async fn fs_versions(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<PathQuery>,
) -> AppResult<Json<Value>> {
    let target = resolve_under_root(&state.cfg.storage_root, &q.path)?;
    check_access(&state, &user, &target, AccessMode::Read)?;
    Ok(Json(json!({
        "path": crate::util::virtual_path(&state.cfg.storage_root, &target),
        "versions": crate::versions::list(&state, &target)?,
    })))
}

#[derive(Deserialize)]
pub struct VersionRestoreQuery {
    pub path: Option<String>,
}

pub async fn fs_version_restore(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(id): axum::extract::Path<i64>,
    Query(q): Query<VersionRestoreQuery>,
) -> AppResult<Json<Value>> {
    let target = match q.path.as_deref() {
        Some(path) if !path.is_empty() => {
            let target = resolve_under_root(&state.cfg.storage_root, path)?;
            check_access(&state, &user, &target, AccessMode::Write)?;
            Some(target)
        }
        _ => None,
    };
    if target.is_none() {
        if let Some((path, _, _)) = crate::versions::get(&state, id)? {
            let target = resolve_under_root(&state.cfg.storage_root, &path)?;
            check_access(&state, &user, &target, AccessMode::Write)?;
        }
    }
    Ok(Json(crate::versions::restore(
        &state,
        id,
        target.as_deref(),
    )?))
}

pub async fn fs_version_delete(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> AppResult<Json<Value>> {
    if let Some((path, _, _)) = crate::versions::get(&state, id)? {
        let target = resolve_under_root(&state.cfg.storage_root, &path)?;
        // Removing a version destroys a saved copy of the file; a
        // read-only token must not be able to do that.
        check_access(&state, &user, &target, AccessMode::Write)?;
    }
    if !crate::versions::delete(&state, id)? {
        return Err(AppError::NotFound("找不到这个版本".into()));
    }
    Ok(Json(json!({"success": true})))
}

// ---- favorites -------------------------------------------------------

pub async fn favorites_list(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    Ok(Json(crate::favorites::list(&state, &user)?))
}

#[derive(Deserialize)]
pub struct FavoriteRequest {
    pub path: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub is_dir: bool,
}

pub async fn favorites_add(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<FavoriteRequest>,
) -> AppResult<Json<Value>> {
    Ok(Json(crate::favorites::add(
        &state, &user, &req.path, &req.name, req.is_dir,
    )?))
}

#[derive(Deserialize)]
pub struct FavoriteQuery {
    pub path: String,
}

pub async fn favorites_remove(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<FavoriteQuery>,
) -> AppResult<Json<Value>> {
    if !crate::favorites::remove(&state, &user, &q.path)? {
        return Err(AppError::NotFound("没有收藏这个文件".into()));
    }
    Ok(Json(json!({"success": true})))
}

pub async fn favorites_check(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<FavoriteQuery>,
) -> AppResult<Json<Value>> {
    Ok(Json(json!({
        "favorite": crate::favorites::check(&state, &user, &q.path)?,
    })))
}

// ---- users -----------------------------------------------------------

pub async fn users_me(Extension(user): Extension<AuthUser>) -> Json<CurrentUserResponse> {
    Json(CurrentUserResponse {
        username: user.username.clone(),
        role: user.role.clone(),
        is_admin: user.is_admin_session(),
        authenticated: !user.id.is_empty(),
    })
}

pub async fn users_list(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    let users = state.auth.list_users()?;
    let mut accounts = Vec::new();
    for account in users {
        let restrictions = state.auth.restrictions_for(&account.id)?;
        accounts.push(json!({
            "id": account.id,
            "username": account.username,
            "role": account.role,
            "disabled": account.disabled,
            "created_at": account.created_at,
            "restrictions": restrictions.into_iter().map(|(path, restriction)| {
                json!({"path": path, "restriction": restriction})
            }).collect::<Vec<_>>(),
        }));
    }
    Ok(Json(json!({"users": accounts, "count": accounts.len()})))
}

#[derive(Deserialize)]
pub struct CreateUserRequest {
    pub username: String,
    pub password: String,
    #[serde(default = "default_role")]
    pub role: String,
}

fn default_role() -> String {
    "user".into()
}

pub async fn users_create(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<CreateUserRequest>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    let created = state
        .auth
        .create_user(&req.username, &req.password, &req.role)?;
    crate::audit::record(
        &state,
        &user,
        "user.created",
        &created.username,
        &format!("角色：{}", created.role),
    );
    Ok(Json(json!({
        "id": created.id,
        "username": created.username,
        "role": created.role,
        "disabled": created.disabled,
        "created_at": created.created_at,
        "grants": [],
    })))
}

#[derive(Deserialize)]
pub struct SetPasswordRequest {
    pub password: String,
}

pub async fn users_set_password(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(user_id): axum::extract::Path<String>,
    Json(req): Json<SetPasswordRequest>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    if !state.auth.admin_set_password(&user_id, &req.password)? {
        return Err(AppError::NotFound("用户不存在".into()));
    }
    crate::audit::record(&state, &user, "user.password_changed", &user_id, "");
    Ok(Json(json!({"success": true})))
}

#[derive(Deserialize)]
pub struct SetDisabledRequest {
    pub disabled: bool,
}

pub async fn users_set_disabled(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(user_id): axum::extract::Path<String>,
    Json(req): Json<SetDisabledRequest>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    if !state.auth.set_disabled(&user_id, req.disabled)? {
        return Err(AppError::NotFound("用户不存在".into()));
    }
    crate::audit::record(
        &state,
        &user,
        if req.disabled { "user.disabled" } else { "user.enabled" },
        &user_id,
        "",
    );
    Ok(Json(json!({"success": true})))
}

pub async fn users_delete(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(user_id): axum::extract::Path<String>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    if !state.auth.delete_user(&user_id)? {
        return Err(AppError::NotFound("用户不存在".into()));
    }
    crate::audit::record(&state, &user, "user.deleted", &user_id, "");
    Ok(Json(json!({"success": true})))
}

#[derive(Deserialize)]
pub struct RestrictionRequest {
    #[serde(default)]
    pub path: String,
    pub user_id: String,
    #[serde(default = "default_restriction")]
    pub restriction: String,
}

fn default_restriction() -> String {
    "none".into()
}

pub async fn users_restrict(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<RestrictionRequest>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    if state.auth.get_user(&req.user_id)?.is_none() {
        return Err(AppError::NotFound("用户不存在".into()));
    }
    state
        .auth
        .restrict(&req.path, &req.user_id, &req.restriction)?;
    Ok(Json(json!({
        "path": req.path.trim().trim_matches('/'),
        "user_id": req.user_id,
        "restriction": req.restriction,
    })))
}

#[derive(Deserialize)]
pub struct LiftRestrictionQuery {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub user_id: String,
}

pub async fn users_lift_restriction(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<LiftRestrictionQuery>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    if !state.auth.lift(&q.path, &q.user_id)? {
        return Err(AppError::NotFound("没有这条限制".into()));
    }
    Ok(Json(json!({"success": true})))
}

// ---- shares ----------------------------------------------------------

pub async fn shares_list(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    let shares = crate::shares::list(&state)?;
    Ok(Json(json!({"shares": shares, "count": shares.len()})))
}

#[derive(Deserialize)]
pub struct CreateShareRequest {
    pub path: String,
    #[serde(default)]
    pub expiry_days: i64,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub max_downloads: i64,
}

pub async fn shares_create(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<CreateShareRequest>,
) -> AppResult<Json<Share>> {
    ensure_admin(&user)?;
    let target = resolve_under_root(&state.cfg.storage_root, &req.path)?;
    if !target.exists() {
        return Err(AppError::NotFound("找不到这个文件".into()));
    }
    check_access(&state, &user, &target, AccessMode::Read)?;
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
    let size = if target.is_file() {
        target.metadata().map(|m| m.len() as i64).unwrap_or(0)
    } else {
        0
    };
    let share = crate::shares::create(
        &state,
        &crate::util::file_key(&state.cfg.storage_root, &target),
        target.is_dir(),
        size,
        &name,
        req.expiry_days,
        &req.password,
        req.max_downloads,
    )?;
    Ok(Json(share))
}

pub async fn shares_revoke(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    if !crate::shares::revoke(&state, &id)? {
        return Err(AppError::NotFound("找不到这个分享".into()));
    }
    Ok(Json(json!({"success": true})))
}

#[derive(Deserialize)]
pub struct ShareExpiryRequest {
    pub expiry_days: i64,
}

pub async fn shares_set_expiry(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(req): Json<ShareExpiryRequest>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    if !crate::shares::set_expiry(&state, &id, req.expiry_days)? {
        return Err(AppError::NotFound("找不到这个分享".into()));
    }
    Ok(Json(json!({"success": true})))
}

#[derive(Deserialize)]
pub struct PurgeSharesRequest {
    #[serde(default)]
    pub ids: Option<Vec<String>>,
}

pub async fn shares_purge(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<PurgeSharesRequest>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    let removed = crate::shares::purge(&state, req.ids)?;
    Ok(Json(json!({"removed": removed})))
}

// ---- public share ----------------------------------------------------

fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        let part = part.trim();
        if let Some(value) = part.strip_prefix(&format!("{name}=")) {
            return Some(value.to_string());
        }
    }
    None
}

fn share_unlocked(
    state: &AppState,
    share: &crate::shares::ShareRecord,
    headers: &HeaderMap,
) -> bool {
    if !share.has_password() {
        return true;
    }
    cookie_value(headers, "sfm_share")
        .map(|cookie| state.auth.verify_share_cookie(&share.id, &cookie))
        .unwrap_or(false)
}

fn resolve_share(state: &AppState, id: &str) -> AppResult<(crate::shares::ShareRecord, PathBuf)> {
    let share =
        crate::shares::get(state, id)?.ok_or_else(|| AppError::NotFound("链接不存在".into()))?;
    if share.revoked {
        return Err(AppError::NotFound("这个链接已被停止".into()));
    }
    if share.expired() {
        return Err(AppError::NotFound("这个链接已经过期".into()));
    }
    if share.used_up() {
        return Err(AppError::NotFound("这个链接的下载次数已用完".into()));
    }
    // The share holds the key, not the host path: a link that outlives
    // the machine it was made on is the whole point of a share.
    let target = crate::util::key_to_path(&state.cfg.storage_root, &share.path);
    if !target.exists() {
        return Err(AppError::NotFound("文件已被删除".into()));
    }
    Ok((share, target))
}

pub async fn share_info(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<String>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let (share, _) = resolve_share(&state, &id)?;
    let locked = !share_unlocked(&state, &share, &headers);
    let has_password = share.has_password();
    Ok(Json(json!({
        "name": share.name,
        "is_dir": share.is_dir,
        "size": share.size,
        "has_password": has_password,
        "expires_at": share.expires_at,
        "downloads": share.downloads,
        "max_downloads": share.max_downloads,
        "locked": locked,
    })))
}

#[derive(Deserialize)]
pub struct UnlockRequest {
    #[serde(default)]
    pub password: String,
}

pub async fn share_unlock(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(req): Json<UnlockRequest>,
) -> AppResult<Response> {
    let (share, _) = resolve_share(&state, &id)?;
    if !share.has_password() {
        return Ok(Json(json!({"ok": true})).into_response());
    }
    let hash = crate::shares::get_password_hash(&state, &id)?
        .ok_or_else(|| AppError::internal("分享信息不完整"))?;
    if !crate::shares::check_password(&req.password, &hash) {
        return Err(AppError::Unauthorized("密码不正确".into()));
    }
    let (cookie, _) = state.auth.issue_share_cookie(&id, 3600);
    let mut response = Json(json!({"ok": true})).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&format!(
            "sfm_share={cookie}; Max-Age=3600; HttpOnly; SameSite=Lax; Path=/"
        ))
        .unwrap(),
    );
    Ok(response)
}

fn inside_share(root: &Path, relative: &str) -> AppResult<PathBuf> {
    let mut out = root.to_path_buf();
    for part in relative.trim().trim_matches('/').split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err(AppError::BadRequest("无效的路径".into()));
        }
        out.push(part);
    }
    let resolved = out.canonicalize().unwrap_or(out);
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    if !resolved.starts_with(&root) {
        return Err(AppError::BadRequest("无效的路径".into()));
    }
    Ok(resolved)
}

#[derive(Deserialize)]
pub struct ShareListQuery {
    #[serde(default)]
    pub path: String,
}

pub async fn share_list(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Query(q): Query<ShareListQuery>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let (share, target) = resolve_share(&state, &id)?;
    if !share.is_dir {
        return Err(AppError::BadRequest("这不是一个文件夹".into()));
    }
    if !share_unlocked(&state, &share, &headers) {
        return Err(AppError::Unauthorized("需要密码".into()));
    }
    let here = inside_share(&target, &q.path)?;
    if !here.is_dir() {
        return Err(AppError::NotFound("文件不存在".into()));
    }
    let mut items = Vec::new();
    for entry in std::fs::read_dir(&here)?.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        items.push(json!({
            "name": name,
            "is_dir": meta.is_dir(),
            "size": if meta.is_file() { meta.len() } else { 0 },
            "modified": meta.modified().ok().map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default(),
        }));
    }
    items.sort_by(|a, b| {
        let ad = a.get("is_dir").and_then(|v| v.as_bool()).unwrap_or(false);
        let bd = b.get("is_dir").and_then(|v| v.as_bool()).unwrap_or(false);
        bd.cmp(&ad).then_with(|| {
            a.get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase()
                .cmp(
                    &b.get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_lowercase(),
                )
        })
    });
    crate::shares::note_visit(&state, &id);
    Ok(Json(json!({
        "name": share.name,
        "path": q.path,
        "items": items,
        "count": items.len(),
    })))
}

#[derive(Deserialize)]
pub struct ShareDownloadQuery {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub name: Option<String>,
}

pub async fn share_download(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Query(q): Query<ShareDownloadQuery>,
    headers: HeaderMap,
) -> AppResult<Response> {
    let (share, target) = resolve_share(&state, &id)?;
    if !share_unlocked(&state, &share, &headers) {
        return Err(AppError::Unauthorized("需要密码".into()));
    }
    let relative = if !q.path.is_empty() {
        q.path.clone()
    } else {
        q.name.clone().unwrap_or_default()
    };
    let target = if relative.is_empty() {
        target
    } else {
        inside_share(&target, &relative)?
    };
    if target.is_dir() {
        return Err(AppError::BadRequest("请指定要下载的文件".into()));
    }
    // Taking the count is what decides whether this download may go
    // ahead: a share whose last download was claimed a moment ago is
    // spent, even if the lookup above still showed one remaining.
    if !crate::shares::note_download(&state, &id) {
        // "Not found" rather than "gone": to a visitor without an
        // account, a spent share and a share that never existed are
        // the same thing, and the answer should not tell them which.
        return Err(AppError::NotFound("这个分享已失效".into()));
    }
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    crate::files::public_file_response(&target, range).await
}

// ---- settings --------------------------------------------------------

/// The settings, as far as the caller has a use for them.
///
/// The two paths are where the files live on the machine.  A person
/// administering the netdisk wants to know; a key does not, and telling
/// one where the files sit on the host tells it things about the host
/// that have nothing to do with the files it was lent.
pub async fn settings_get(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> Json<Settings> {
    let mut settings = state.settings.get();
    // A key carries the role of the account it was issued from, so the
    // role alone does not make the reader an administrator here: a key
    // is a delegation and never gets the whole picture.
    if !user.is_admin_session() {
        settings.storage_path.clear();
        settings.data_path.clear();
    }
    Json(settings)
}

pub async fn settings_update(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(updates): Json<Value>,
) -> AppResult<Json<Settings>> {
    ensure_admin(&user)?;
    let changed: Vec<String> = updates
        .as_object()
        .map(|map| map.keys().cloned().collect())
        .unwrap_or_default();
    let settings = state.settings.update(updates)?;
    crate::audit::record(
        &state,
        &user,
        "settings.updated",
        "",
        &format!("改了：{}", changed.join("、")),
    );
    Ok(Json(settings))
}

/// The OCR and image-embedding addresses as the page stored them, plus
/// what the environment supplies for any that were left empty.
pub async fn settings_services(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    let stored = state.service_endpoints();
    Ok(Json(json!({
        "ocr_base_url": stored.ocr_base_url,
        "ocr_api_key": stored.ocr_api_key,
        "image_embedding_base_url": stored.image_embedding_base_url,
        "ocr_env_url": state.cfg.ocr_base_url.trim(),
        "image_embedding_env_url": state.cfg.image_embedding_base_url.trim(),
    })))
}

#[derive(Deserialize)]
pub struct ServicesUpdate {
    pub ocr_base_url: Option<String>,
    pub ocr_api_key: Option<String>,
    pub image_embedding_base_url: Option<String>,
}

/// An address has to look like one. It is the administrator typing it,
/// and this is where a missing `http://` gets caught rather than at
/// index time.
fn service_address(incoming: Option<String>, current: String) -> AppResult<String> {
    let value = incoming.map_or(current, |v| v.trim().to_string());
    let looks_like_an_address =
        value.is_empty() || value.starts_with("http://") || value.starts_with("https://");
    if !looks_like_an_address {
        return Err(AppError::BadRequest(
            "服务地址要以 http:// 或 https:// 开头".into(),
        ));
    }
    Ok(value)
}

pub async fn settings_services_update(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(patch): Json<ServicesUpdate>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    let current = state.service_endpoints();
    // A field the request leaves out stays as it is; an empty one clears.
    let next = ServiceEndpoints {
        ocr_base_url: service_address(patch.ocr_base_url, current.ocr_base_url)?,
        ocr_api_key: patch
            .ocr_api_key
            .map_or(current.ocr_api_key, |k| k.trim().to_string()),
        image_embedding_base_url: service_address(
            patch.image_embedding_base_url,
            current.image_embedding_base_url,
        )?,
    };
    let row = next.clone();
    state.db.call_sync(move |conn| {
        conn.execute(
            "UPDATE service_endpoints
             SET ocr_base_url = ?1, ocr_api_key = ?2, image_embedding_base_url = ?3
             WHERE id = 1",
            [
                row.ocr_base_url.as_str(),
                row.ocr_api_key.as_str(),
                row.image_embedding_base_url.as_str(),
            ],
        )?;
        Ok(())
    })?;
    Ok(Json(json!({
        "ocr_base_url": next.ocr_base_url,
        "ocr_api_key": next.ocr_api_key,
        "image_embedding_base_url": next.image_embedding_base_url,
    })))
}

pub async fn settings_index_stats(
    State(state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
) -> Json<IndexStats> {
    Json(crate::search::stats(&state).await)
}

/// The files the indexer passed over, and why.
///
/// This is a diagnostic for the administrator: it says where the files
/// are on the machine, not where they are in the netdisk.  A key is
/// never shown it.
pub async fn settings_index_skipped(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    let skipped: Vec<Value> = state
        .scan
        .skipped
        .lock()
        .iter()
        .map(|(path, reason)| json!({"path": path, "reason": reason}))
        .collect();
    Ok(Json(json!({"skipped": skipped, "count": skipped.len()})))
}

pub async fn settings_auto_index_status(
    State(state): State<Arc<AppState>>,
    Extension(_user): Extension<AuthUser>,
) -> Json<AutoIndexStatus> {
    Json(crate::search::auto_index_status(&state))
}

/// The state of the cold backup.
///
/// It is the administrator's business: the cold backup says where the
/// netdisk is copied to, and that is not something a key gets to see.
pub async fn cold_backup_status(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<ColdBackupStatus>> {
    ensure_admin(&user)?;
    Ok(Json(state.backup.describe(&state)))
}

/// Start a cold backup.
///
/// It runs in the background: a hundred gigabytes on a slow disk takes
/// hours, and the page has to stay usable while it does.  The body is
/// optional: `{"paths": ["/健康档案", "/合同"]}` copies only those
/// folders this time; left out, the whole netdisk is mirrored.
pub async fn cold_backup_run(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    body: Bytes,
) -> AppResult<Json<ColdBackupStatus>> {
    ensure_admin(&user)?;
    #[derive(Deserialize, Default)]
    struct RunRequest {
        #[serde(default)]
        paths: Option<Vec<String>>,
    }
    let selection = if body.is_empty() {
        None
    } else {
        let req: RunRequest = serde_json::from_slice(&body)
            .map_err(|_| AppError::BadRequest("请求体不是 JSON".into()))?;
        req.paths
    };
    crate::backup::start(state.clone(), selection).map_err(AppError::BadRequest)?;
    Ok(Json(state.backup.describe(&state)))
}

/// How each directory of the cold backup's scope is doing.
///
/// The list is the scope, so this is the page that answers "is what I
/// put on the list really being backed up, and is the copy the same
/// as what I have?".
pub async fn cold_backup_coverage(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<BackupCoverage>> {
    ensure_admin(&user)?;
    Ok(Json(crate::backup::coverage(&state)?))
}

/// Stop the cold backup that is running.
pub async fn cold_backup_stop(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<ColdBackupStatus>> {
    ensure_admin(&user)?;
    crate::backup::stop(&state);
    Ok(Json(state.backup.describe(&state)))
}

#[derive(Deserialize)]
pub struct PauseRequest {
    #[serde(default)]
    pub seconds: u64,
}

pub async fn settings_auto_index_pause(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<PauseRequest>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    let seconds = state.scan.pause(req.seconds);
    Ok(Json(
        json!({"paused": true, "seconds": seconds, "indefinite": seconds < 0}),
    ))
}

pub async fn settings_auto_index_resume(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    state.scan.resume();
    Ok(Json(
        json!({"paused": false, "seconds": 0, "indefinite": false}),
    ))
}

pub async fn settings_auto_index_run(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    if state.scan.running.load(std::sync::atomic::Ordering::SeqCst) {
        return Ok(Json(
            json!({"started": false, "reason": "already scanning"}),
        ));
    }
    let state_clone = state.clone();
    tokio::spawn(async move {
        let _ = crate::search::scan_once(&state_clone).await;
    });
    Ok(Json(json!({"started": true})))
}

pub async fn settings_service_health(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> Json<Value> {
    let mut health = crate::ai::service_health(&state);
    // Where the services live is the administrator's business. Everybody
    // else gets the plain yes-and-no the status lights are drawn from.
    if !user.is_admin_session() {
        for name in ["llm", "embedding", "ocr", "image_embedding"] {
            if let Some(entry) = health.get_mut(name) {
                entry["detail"] = if entry["ok"] == json!(true) {
                    json!("已配置")
                } else {
                    json!("未配置")
                };
            }
        }
    }
    Json(health)
}

pub async fn settings_test_connection(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    // A probe sends a real request to each service, and the addresses
    // and keys involved are the administrator's.
    ensure_admin(&user)?;
    Ok(Json(crate::ai::probe_services(&state).await))
}

// ---- search ----------------------------------------------------------

#[derive(Deserialize)]
pub struct SearchQuery {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub path: String,
    #[serde(default = "default_search_limit")]
    pub limit: usize,
}

fn default_search_limit() -> usize {
    50
}

pub async fn search_query(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<SearchQuery>,
) -> AppResult<Json<SearchResult>> {
    let query = if q.query.trim().is_empty() {
        &q.q
    } else {
        &q.query
    };
    Ok(Json(crate::search::search_filenames(
        &state,
        &user,
        query,
        &q.path,
        q.limit.clamp(1, 200),
    )?))
}

#[derive(Deserialize)]
pub struct HybridQuery {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub query: String,
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default)]
    pub path: String,
    #[serde(default = "default_top_k")]
    pub top_k: usize,
}

fn default_mode() -> String {
    "hybrid".into()
}

fn default_top_k() -> usize {
    12
}

pub async fn search_hybrid(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<HybridQuery>,
) -> AppResult<Json<Value>> {
    let query = if q.query.trim().is_empty() {
        &q.q
    } else {
        &q.query
    };
    Ok(Json(
        crate::search::hybrid_search(&state, &user, query, &q.mode, &q.path, q.top_k).await?,
    ))
}

// ---- uploads log -----------------------------------------------------

#[derive(Deserialize)]
pub struct UploadLogQuery {
    #[serde(default = "default_upload_limit")]
    pub limit: i64,
}

fn default_upload_limit() -> i64 {
    200
}

pub async fn uploads_list(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<UploadLogQuery>,
) -> AppResult<Json<Value>> {
    Ok(Json(
        json!({"entries": crate::upload_log::list(&state, &user, q.limit.clamp(1, 1000))?}),
    ))
}

pub async fn uploads_clear(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    ensure_admin(&user)?;
    Ok(Json(json!({"removed": crate::upload_log::clear(&state)?})))
}

// ---- health ----------------------------------------------------------

/// Whether the caller may see the full report.
///
/// A token is the proof.  A service with no password at all has no
/// secrets to keep from anybody, so there the answer is yes.
fn may_see_details(state: &Arc<AppState>, headers: &HeaderMap) -> bool {
    if !state.auth.auth_required() {
        return true;
    }
    let token = bearer(headers).or_else(|| {
        headers
            .get("x-api-key")
            .and_then(|v| v.to_str().ok())
            .map(|v| v.trim().to_string())
    });
    match token {
        Some(token) => state
            .auth
            .authenticate_token(&token)
            .ok()
            .flatten()
            .is_some(),
        None => false,
    }
}

/// The service's own report.
///
/// The status code and the word beside it say whether the service is
/// up, and that is all a health check needs.  The details -- how much
/// room is left on the disk, whether the databases answer, whether a
/// model service is configured -- are the administrator's business, so
/// a caller without a token gets the short version.
pub async fn health(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    let db_ok = state
        .db
        .call_sync(|conn| conn.query_row("SELECT 1", [], |row| row.get::<_, i64>(0)))
        .is_ok();
    let search_ok = state
        .search_db
        .call_sync(|conn| {
            conn.query_row("SELECT COUNT(*) FROM fts_files", [], |row| {
                row.get::<_, i64>(0)
            })
        })
        .is_ok();
    let disk = disk_info(&state.cfg.storage_root);
    let llm = state.main_llm_provider().ok().flatten().is_some();
    let status = if db_ok && search_ok && disk.ok {
        "ok"
    } else {
        "degraded"
    };
    let code = if status == "ok" {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    if !may_see_details(&state, &headers) {
        return (
            code,
            Json(json!({
                "status": status,
                "app": "SimpleFileManager-rs",
                "version": env!("CARGO_PKG_VERSION"),
            })),
        )
            .into_response();
    }
    (
        code,
        Json(json!({
            "status": status,
            "checks": {
                "database": {"ok": db_ok},
                "search": {"ok": search_ok},
                "disk": disk,
                "llm": {"ok": llm, "detail": if llm { "已配置" } else { "未配置" }},
            },
            "app": "SimpleFileManager-rs",
            "version": env!("CARGO_PKG_VERSION"),
        })),
    )
        .into_response()
}

pub async fn health_live() -> Json<Value> {
    Json(json!({
        "status": "alive",
        "app": "SimpleFileManager-rs",
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

// ---- duplicates (basic) ---------------------------------------------

pub async fn fs_duplicates(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    let groups = crate::duplicates::find(&state, &user, 200)?;
    let count = groups.len();
    let wasted: u64 = groups.iter().map(|g| g.wasted).sum();
    Ok(Json(json!({
        "groups": groups,
        "count": count,
        "wasted": wasted,
    })))
}

pub async fn fs_duplicates_scan(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<Value>> {
    let hashed = crate::duplicates::scan(&state, &user)?;
    Ok(Json(json!({"hashed": hashed, "remaining": 0})))
}

pub async fn fs_duplicates_clean(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<AuthUser>,
    axum::extract::Path(hash): axum::extract::Path<String>,
    Query(q): Query<DuplicateCleanQuery>,
) -> AppResult<Json<Value>> {
    Ok(Json(crate::duplicates::clean(
        &state, &user, &hash, &q.keep,
    )?))
}

#[derive(Deserialize)]
pub struct DuplicateCleanQuery {
    #[serde(default)]
    pub keep: String,
}
