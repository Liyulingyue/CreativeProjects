use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::models::{AuthUser, UserInfo};
use crate::util::{now_secs, random_hex};
use axum::extract::{Request, State};
use axum::http::header::AUTHORIZATION;
use axum::middleware::Next;
use axum::response::Response;
use hmac::{Hmac, Mac};
use pbkdf2::pbkdf2_hmac;
use sha2::Sha256;
use std::sync::Arc;

type HmacSha256 = Hmac<Sha256>;

pub const ADMIN_USERNAME: &str = "admin";
const TOKEN_TTL_SECS: i64 = 7 * 24 * 3600;
const PBKDF2_ROUNDS: u32 = 100_000;

#[derive(Clone)]
pub struct AuthService {
    db: Db,
    init_password: String,
    allow_insecure: bool,
    secret: [u8; 32],
}

impl AuthService {
    pub fn new(db: Db, init_password: String, allow_insecure: bool) -> AppResult<Self> {
        let secret_hex: String = db.call_sync(|conn| {
            conn.query_row(
                "SELECT value FROM meta WHERE key = 'stream_secret'",
                [],
                |row| row.get(0),
            )
            .or_else(|_| {
                let secret = random_hex(32);
                conn.execute(
                    "INSERT OR REPLACE INTO meta (key, value) VALUES ('stream_secret', ?1)",
                    [&secret],
                )?;
                Ok(secret)
            })
        })?;
        let mut secret = [0u8; 32];
        let raw = hex::decode(&secret_hex).unwrap_or_default();
        let n = raw.len().min(32);
        secret[..n].copy_from_slice(&raw[..n]);

        let service = Self {
            db,
            init_password,
            allow_insecure,
            secret,
        };
        service.bootstrap()?;
        Ok(service)
    }

    fn bootstrap(&self) -> AppResult<()> {
        let count = self.user_count()?;
        if count == 0 {
            if !self.init_password.is_empty() {
                self.create_user(ADMIN_USERNAME, &self.init_password, "admin")?;
                tracing::info!("created the initial administrator from INIT_PASSWORD");
            } else if !self.allow_insecure {
                return Err(AppError::Internal(
                    "还没有设置初始密码：请先设置 INIT_PASSWORD（隔离的本地开发可设 ALLOW_INSECURE_NO_AUTH=true）"
                        .into(),
                ));
            }
        }
        Ok(())
    }

    pub fn auth_required(&self) -> bool {
        if self.allow_insecure && self.user_count().unwrap_or(0) == 0 {
            return false;
        }
        true
    }

    pub fn user_count(&self) -> AppResult<i64> {
        self.db
            .call_sync(|conn| conn.query_row("SELECT COUNT(*) FROM users", [], |row| row.get(0)))
    }

    pub fn create_user(&self, username: &str, password: &str, role: &str) -> AppResult<UserInfo> {
        let username = username.trim();
        if username.is_empty() {
            return Err(AppError::BadRequest("用户名不能为空".into()));
        }
        if username.chars().count() > 64 {
            return Err(AppError::BadRequest("用户名过长".into()));
        }
        if password.chars().count() < 4 {
            return Err(AppError::BadRequest("密码至少 4 个字符".into()));
        }
        if role != "admin" && role != "user" {
            return Err(AppError::BadRequest("未知角色".into()));
        }
        let username_owned = username.to_string();
        let exists: Option<String> = self.db.call_sync(move |conn| {
            let row = conn
                .query_row(
                    "SELECT id FROM users WHERE username = ?1",
                    [username_owned],
                    |row| row.get::<_, String>(0),
                )
                .ok();
            Ok(row)
        })?;
        if exists.is_some() {
            return Err(AppError::BadRequest("用户名已存在".into()));
        }
        let salt = random_hex(16);
        let digest = hash_password(password, &salt);
        let id = random_hex(16);
        let created_at = now_secs();
        self.db.call_sync(|conn| {
            let exists: Option<String> = conn
                .query_row(
                    "SELECT id FROM users WHERE username = ?1",
                    [username],
                    |row| row.get(0),
                )
                .ok();
            if exists.is_some() {
                return Err(rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CONSTRAINT),
                    Some("用户名已存在".into()),
                ));
            }
            conn.execute(
                "INSERT INTO users (id, username, password_hash, salt, role, disabled, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6)",
                rusqlite::params![id, username, digest, salt, role, created_at],
            )?;
            Ok(UserInfo {
                id,
                username: username.to_string(),
                role: role.to_string(),
                disabled: false,
                created_at,
            })
        })
    }

    pub fn verify_login(&self, username: &str, password: &str) -> AppResult<Option<UserInfo>> {
        let username = if username.trim().is_empty() {
            ADMIN_USERNAME
        } else {
            username.trim()
        };
        let found = self.db.call_sync(|conn| {
            let row = conn
                .query_row(
                    "SELECT id, username, password_hash, salt, role, disabled, created_at
                     FROM users WHERE username = ?1",
                    [username],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, String>(4)?,
                            row.get::<_, i64>(5)?,
                            row.get::<_, i64>(6)?,
                        ))
                    },
                )
                .ok();
            Ok(row)
        })?;

        if let Some((id, username, hash, salt, role, disabled, created_at)) = found {
            if disabled != 0 {
                return Err(AppError::Forbidden("这个账号已经停用".into()));
            }
            if constant_time_eq(hash.as_bytes(), hash_password(password, &salt).as_bytes()) {
                return Ok(Some(UserInfo {
                    id,
                    username,
                    role,
                    disabled: false,
                    created_at,
                }));
            }
            return Ok(None);
        }

        // An installation that has only ever had one password: the first
        // login with INIT_PASSWORD creates the administrator.
        if self.user_count()? == 0
            && !self.init_password.is_empty()
            && constant_time_eq(password.as_bytes(), self.init_password.as_bytes())
        {
            let user = self.create_user(ADMIN_USERNAME, password, "admin")?;
            return Ok(Some(user));
        }
        Ok(None)
    }

    pub fn issue_token(&self, username: &str) -> AppResult<String> {
        let token = random_hex(32);
        let now = now_secs() as f64;
        let expires = now + TOKEN_TTL_SECS as f64;
        self.db.call_sync(|conn| {
            conn.execute(
                "INSERT INTO tokens (token, username, expires, created_at) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![token, username, expires, now],
            )?;
            Ok(())
        })?;
        Ok(token)
    }

    pub fn revoke_token(&self, token: &str) -> AppResult<()> {
        self.db.call_sync(|conn| {
            conn.execute("DELETE FROM tokens WHERE token = ?1", [token])?;
            Ok(())
        })
    }

    pub fn user_for_token(&self, token: &str) -> AppResult<Option<AuthUser>> {
        let now = now_secs() as f64;
        self.db.call_sync(|conn| {
            let row = conn
                .query_row(
                    "SELECT u.id, u.username, u.role, u.disabled
                     FROM tokens t JOIN users u ON u.username = t.username
                     WHERE t.token = ?1 AND t.expires > ?2",
                    rusqlite::params![token, now],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, i64>(3)?,
                        ))
                    },
                )
                .ok();
            Ok(row.and_then(|(id, username, role, disabled)| {
                if disabled != 0 {
                    None
                } else {
                    Some(AuthUser { id, username, role })
                }
            }))
        })
    }

    pub fn set_password(&self, user_id: &str, password: &str) -> AppResult<bool> {
        if password.chars().count() < 4 {
            return Err(AppError::BadRequest("密码至少 4 个字符".into()));
        }
        let salt = random_hex(16);
        let digest = hash_password(password, &salt);
        self.db.call_sync(|conn| {
            let changed = conn.execute(
                "UPDATE users SET password_hash = ?1, salt = ?2 WHERE id = ?3",
                rusqlite::params![digest, salt, user_id],
            )?;
            Ok(changed > 0)
        })
    }

    pub fn change_password(&self, user: &AuthUser, old: &str, new: &str) -> AppResult<String> {
        let username = user.username.clone();
        let stored = self.db.call_sync(|conn| {
            let row = conn
                .query_row(
                    "SELECT password_hash, salt FROM users WHERE username = ?1",
                    [&username],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )
                .ok();
            Ok(row)
        })?;
        let Some((hash, salt)) = stored else {
            return Err(AppError::Unauthorized("没有登录".into()));
        };
        if !constant_time_eq(hash.as_bytes(), hash_password(old, &salt).as_bytes()) {
            return Err(AppError::Unauthorized("旧密码错误".into()));
        }
        self.set_password(&user.id, new)?;
        self.issue_token(&username)
    }

    pub fn list_users(&self) -> AppResult<Vec<UserInfo>> {
        self.db.call_sync(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, username, role, disabled, created_at FROM users ORDER BY created_at ASC",
            )?;
            let rows = stmt
                .query_map([], |row| {
                    Ok(UserInfo {
                        id: row.get(0)?,
                        username: row.get(1)?,
                        role: row.get(2)?,
                        disabled: row.get::<_, i64>(3)? != 0,
                        created_at: row.get(4)?,
                    })
                })?
                .filter_map(Result::ok)
                .collect();
            Ok(rows)
        })
    }

    pub fn get_user(&self, user_id: &str) -> AppResult<Option<UserInfo>> {
        self.db.call_sync(|conn| {
            let row = conn
                .query_row(
                    "SELECT id, username, role, disabled, created_at FROM users WHERE id = ?1",
                    [user_id],
                    |row| {
                        Ok(UserInfo {
                            id: row.get(0)?,
                            username: row.get(1)?,
                            role: row.get(2)?,
                            disabled: row.get::<_, i64>(3)? != 0,
                            created_at: row.get(4)?,
                        })
                    },
                )
                .ok();
            Ok(row)
        })
    }

    pub fn set_disabled(&self, user_id: &str, disabled: bool) -> AppResult<bool> {
        self.db.call_sync(|conn| {
            let changed = conn.execute(
                "UPDATE users SET disabled = ?1 WHERE id = ?2",
                rusqlite::params![if disabled { 1 } else { 0 }, user_id],
            )?;
            Ok(changed > 0)
        })
    }

    pub fn delete_user(&self, user_id: &str) -> AppResult<bool> {
        self.db.call_sync(|conn| {
            let admins: i64 = conn.query_row(
                "SELECT COUNT(*) FROM users WHERE role = 'admin' AND id != ?1",
                [user_id],
                |row| row.get(0),
            )?;
            let role: Option<String> = conn
                .query_row("SELECT role FROM users WHERE id = ?1", [user_id], |row| {
                    row.get(0)
                })
                .ok();
            if role.as_deref() == Some("admin") && admins == 0 {
                return Err(rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CONSTRAINT),
                    Some("不能删除最后一个管理员".into()),
                ));
            }
            conn.execute("DELETE FROM restrictions WHERE user_id = ?1", [user_id])?;
            conn.execute("DELETE FROM favorites WHERE user_id = ?1", [user_id])?;
            let changed = conn.execute("DELETE FROM users WHERE id = ?1", [user_id])?;
            Ok(changed > 0)
        })
    }

    // ---- restrictions -------------------------------------------------

    pub fn restrict(&self, path: &str, user_id: &str, restriction: &str) -> AppResult<()> {
        if restriction != "none" && restriction != "read" {
            return Err(AppError::BadRequest("未知的限制类型".into()));
        }
        let path = path.trim().trim_matches('/').to_string();
        let created_at = now_secs();
        self.db.call_sync(|conn| {
            conn.execute(
                "INSERT INTO restrictions (path, user_id, restriction, created_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(path, user_id) DO UPDATE SET restriction = excluded.restriction",
                rusqlite::params![path, user_id, restriction, created_at],
            )?;
            Ok(())
        })
    }

    pub fn lift(&self, path: &str, user_id: &str) -> AppResult<bool> {
        let path = path.trim().trim_matches('/').to_string();
        self.db.call_sync(|conn| {
            let changed = conn.execute(
                "DELETE FROM restrictions WHERE path = ?1 AND user_id = ?2",
                rusqlite::params![path, user_id],
            )?;
            Ok(changed > 0)
        })
    }

    pub fn restrictions_for(&self, user_id: &str) -> AppResult<Vec<(String, String)>> {
        self.db.call_sync(|conn| {
            let mut stmt = conn.prepare(
                "SELECT path, restriction FROM restrictions WHERE user_id = ?1 ORDER BY path",
            )?;
            let rows = stmt
                .query_map([user_id], |row| Ok((row.get(0)?, row.get(1)?)))?
                .filter_map(Result::ok)
                .collect();
            Ok(rows)
        })
    }

    pub fn all_restrictions(&self) -> AppResult<Vec<crate::models::Restriction>> {
        self.db.call_sync(|conn| {
            let mut stmt = conn.prepare(
                "SELECT path, user_id, restriction, created_at FROM restrictions ORDER BY path",
            )?;
            let rows = stmt
                .query_map([], |row| {
                    Ok(crate::models::Restriction {
                        path: row.get(0)?,
                        user_id: row.get(1)?,
                        restriction: row.get(2)?,
                        created_at: row.get(3)?,
                    })
                })?
                .filter_map(Result::ok)
                .collect();
            Ok(rows)
        })
    }

    // ---- short-lived tokens ------------------------------------------

    pub fn issue_stream_token(&self, path: &str, ttl: i64) -> (String, i64) {
        let expires = now_secs() + ttl.clamp(60, 24 * 3600);
        let sig = self.sign(&format!("{path}:{expires}"));
        (format!("{expires}.{sig}"), expires)
    }

    pub fn verify_stream_token(&self, path: &str, token: &str) -> bool {
        self.verify_signed(&format!("{path}"), token, "")
    }

    pub fn issue_directory_token(&self, directory: &str, ttl: i64) -> (String, i64) {
        let expires = now_secs() + ttl;
        let sig = self.sign(&format!("thumbs:{directory}:{expires}"));
        (format!("{expires}.{sig}"), expires)
    }

    pub fn verify_directory_token(&self, file_path: &str, token: &str) -> bool {
        let directory = std::path::Path::new(file_path)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        self.verify_signed(&format!("thumbs:{directory}"), token, "")
    }

    pub fn issue_share_cookie(&self, share_id: &str, ttl: i64) -> (String, i64) {
        let expires = now_secs() + ttl;
        let sig = self.sign(&format!("share:{share_id}:{expires}"));
        (format!("{share_id}.{expires}.{sig}"), expires)
    }

    pub fn verify_share_cookie(&self, share_id: &str, cookie: &str) -> bool {
        let mut parts = cookie.split('.');
        let (Some(id), Some(expires), Some(sig)) = (parts.next(), parts.next(), parts.next())
        else {
            return false;
        };
        if id != share_id {
            return false;
        }
        let Ok(expires) = expires.parse::<i64>() else {
            return false;
        };
        if expires < now_secs() {
            return false;
        }
        let expected = self.sign(&format!("share:{share_id}:{expires}"));
        constant_time_eq(sig.as_bytes(), expected.as_bytes())
    }

    fn sign(&self, message: &str) -> String {
        let mut mac = HmacSha256::new_from_slice(&self.secret).expect("hmac key");
        mac.update(message.as_bytes());
        hex::encode(mac.finalize().into_bytes())
    }

    fn verify_signed(&self, message: &str, token: &str, _unused: &str) -> bool {
        let Some((expires_s, signature)) = token.split_once('.') else {
            return false;
        };
        let Ok(expires) = expires_s.parse::<i64>() else {
            return false;
        };
        if expires < now_secs() {
            return false;
        }
        let expected = self.sign(&format!("{message}:{expires}"));
        constant_time_eq(signature.as_bytes(), expected.as_bytes())
    }
}

pub fn hash_password(password: &str, salt: &str) -> String {
    let mut out = [0u8; 32];
    pbkdf2_hmac::<Sha256>(
        password.as_bytes(),
        salt.as_bytes(),
        PBKDF2_ROUNDS,
        &mut out,
    );
    hex::encode(out)
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

// ---- middleware ------------------------------------------------------

pub async fn require_auth(
    State(state): State<Arc<crate::state::AppState>>,
    mut req: Request,
    next: Next,
) -> Result<Response, AppError> {
    let auth = &state.auth;

    if !auth.auth_required() {
        req.extensions_mut().insert(AuthUser::anonymous_admin());
        return Ok(next.run(req).await);
    }

    let header = req
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if let Some(token) = header.strip_prefix("Bearer ") {
        if let Some(user) = auth.user_for_token(token.trim())? {
            req.extensions_mut().insert(user);
            return Ok(next.run(req).await);
        }
    }

    // A media element cannot send a header. A short-lived token in the
    // URL is accepted for the download routes only.
    if req.method() == axum::http::Method::GET {
        let path = req.uri().path();
        if matches!(
            path,
            "/api/fs/download" | "/api/fs/download-zip" | "/api/thumbnails"
        ) {
            let query = req.uri().query().unwrap_or("");
            let params: std::collections::HashMap<String, String> =
                serde_urlencoded::from_str(query).unwrap_or_default();
            let target = params.get("path").cloned().unwrap_or_default();
            let token = params
                .get("st")
                .or_else(|| params.get("tt"))
                .cloned()
                .unwrap_or_default();
            let valid = if path == "/api/thumbnails" {
                auth.verify_directory_token(&target, &token)
            } else {
                auth.verify_stream_token(&target, &token)
            };
            if valid {
                req.extensions_mut().insert(AuthUser::anonymous_admin());
                return Ok(next.run(req).await);
            }
        }
    }

    Err(AppError::Unauthorized("没有登录".into()))
}

pub fn ensure_admin(user: &AuthUser) -> AppResult<()> {
    if user.is_admin() {
        Ok(())
    } else {
        Err(AppError::Forbidden("只有管理员可以执行这个操作".into()))
    }
}

pub fn current_user(ext: &axum::extract::Extension<AuthUser>) -> AuthUser {
    ext.0.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_hash_is_deterministic_and_salted() {
        let a = hash_password("correct horse", "salt-a");
        let b = hash_password("correct horse", "salt-a");
        let c = hash_password("correct horse", "salt-b");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.len(), 64);
    }

    #[test]
    fn constant_time_compare_works() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }
}
