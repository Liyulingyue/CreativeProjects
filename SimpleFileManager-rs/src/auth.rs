use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::models::{ApiTokenInfo, AuthUser, UserInfo};
use crate::util::{now_secs, random_hex, sha256_hex};
use axum::extract::{Request, State};
use axum::http::header::AUTHORIZATION;
use axum::middleware::Next;
use axum::response::Response;
use hmac::{Hmac, Mac};
use pbkdf2::pbkdf2_hmac;
use rusqlite::OptionalExtension;
use sha2::Sha256;
use std::sync::Arc;

type HmacSha256 = Hmac<Sha256>;

pub const ADMIN_USERNAME: &str = "admin";
const TOKEN_TTL_SECS: i64 = 2 * 24 * 3600;
const PBKDF2_ROUNDS: u32 = 100_000;

/// How many wrong passwords in a row lock a name out.
const LOGIN_MAX_FAILURES: i64 = 5;
/// How long the lockout lasts.
const LOGIN_LOCK_SECS: i64 = 5 * 60;

#[derive(Clone)]
pub struct AuthService {
    db: Db,
    init_password: String,
    allow_insecure: bool,
    secret: [u8; 32],
    /// The rules of the keys, by subject.
    ///
    /// Every access check asks for the rules of the key that is asking,
    /// and a directory of a thousand files is a thousand checks.  So
    /// they are kept for a moment rather than read from the database
    /// every time.  A rule that changes throws the whole cache away at
    /// once, so the only thing that can be stale is a change made by
    /// another process, and there is only one.
    rules_cache: std::sync::Arc<
        parking_lot::Mutex<
            std::collections::HashMap<String, (Vec<crate::models::TokenRule>, std::time::Instant)>,
        >,
    >,
}

/// How long a set of rules is kept before it is read again.
const RULES_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(2);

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
            rules_cache: std::sync::Arc::new(parking_lot::Mutex::new(
                std::collections::HashMap::new(),
            )),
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

    /// How many seconds the name is still locked out for.  Zero means it
    /// may try again.
    fn login_lock_remaining(&self, username: &str) -> AppResult<i64> {
        let now = now_secs() as f64;
        let username = username.to_string();
        let remaining = self.db.call_sync(move |conn| {
            let row = conn
                .query_row(
                    "SELECT locked_until FROM login_attempts WHERE username = ?1",
                    [&username],
                    |row| row.get::<_, f64>(0),
                )
                .ok();
            Ok(row.map(|until| until - now).unwrap_or(0.0))
        })?;
        Ok(remaining.max(0.0).ceil() as i64)
    }

    /// One more wrong password.  Once there have been enough of them in a
    /// row, the name is locked out for a while.
    fn record_login_failure(&self, username: &str) -> AppResult<()> {
        let now = now_secs() as f64;
        let username = username.to_string();
        self.db.call_sync(move |conn| {
            let failures: i64 = conn
                .query_row(
                    "SELECT failures FROM login_attempts WHERE username = ?1",
                    [&username],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            let failures = failures + 1;
            if failures >= LOGIN_MAX_FAILURES {
                // Start the lockout, and start counting again afterwards.
                conn.execute(
                    "INSERT INTO login_attempts (username, failures, locked_until, updated_at)
                     VALUES (?1, 0, ?2, ?3)
                     ON CONFLICT(username) DO UPDATE SET
                       failures = 0, locked_until = ?2, updated_at = ?3",
                    rusqlite::params![username, now + LOGIN_LOCK_SECS as f64, now],
                )?;
            } else {
                conn.execute(
                    "INSERT INTO login_attempts (username, failures, locked_until, updated_at)
                     VALUES (?1, ?2, 0, ?3)
                     ON CONFLICT(username) DO UPDATE SET
                       failures = ?2, updated_at = ?3",
                    rusqlite::params![username, failures, now],
                )?;
            }
            Ok(())
        })?;
        Ok(())
    }

    fn clear_login_failures(&self, username: &str) -> AppResult<()> {
        let username = username.to_string();
        self.db.call_sync(move |conn| {
            conn.execute("DELETE FROM login_attempts WHERE username = ?1", [&username])?;
            Ok(())
        })?;
        Ok(())
    }

    pub fn verify_login(&self, username: &str, password: &str) -> AppResult<Option<UserInfo>> {
        let username = if username.trim().is_empty() {
            ADMIN_USERNAME
        } else {
            username.trim()
        };

        // A name that failed too often is not even worth hashing against.
        let locked = self.login_lock_remaining(username)?;
        if locked > 0 {
            return Err(AppError::TooManyRequests(format!(
                "密码错误次数过多，请 {locked} 秒后再试"
            )));
        }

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
                self.clear_login_failures(&username)?;
                return Ok(Some(UserInfo {
                    id,
                    username,
                    role,
                    disabled: false,
                    created_at,
                }));
            }
            self.record_login_failure(&username)?;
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

        // A name that does not exist still counts towards the lockout, so
        // that guessing usernames gets no advantage.
        self.record_login_failure(username)?;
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
                    Some(AuthUser {
                        id,
                        username,
                        role,
                        scopes: None,
                        // A session is the account at a keyboard, not a
                        // delegation of it.
                        token_id: None,
                        default_mode: None,
            max_mode: None,
                        sandbox: None,
                    })
                }
            }))
        })
    }

    fn normalize_scopes(&self, user: &AuthUser, requested: &[String]) -> AppResult<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        for scope in requested {
            let scope = scope.trim().to_ascii_lowercase();
            match scope.as_str() {
                "read" | "write" => {
                    if !out.contains(&scope) {
                        out.push(scope.clone());
                    }
                }
                "admin" => {
                    if !user.is_admin() {
                        return Err(AppError::Forbidden(
                            "只有管理员可以创建 admin scope 的 token".into(),
                        ));
                    }
                    if !out.contains(&scope) {
                        out.push(scope.clone());
                    }
                }
                other => {
                    return Err(AppError::BadRequest(format!(
                        "未知的 scope：{other}（可用 read / write / admin）"
                    )));
                }
            }
            if user.scopes.is_some()
                && !user.has_scope(&scope) {
                    return Err(AppError::Forbidden(
                        "当前 token 不能创建权限更高的 token".into(),
                    ));
                }
        }
        if out.is_empty() {
            out.push("read".into());
        }
        Ok(out)
    }

    /// Create a long-lived API token.
    ///
    /// The SHA-256 hash is what every request is checked against.  The
    /// plaintext is handed back to the caller once either way; whether
    /// it is *kept* is the caller's choice:
    ///
    /// - `revealable = false`: nothing but the hash is stored.  This is
    ///   the safer default -- a copy of the database does not leak the
    ///   keys.
    /// - `revealable = true`: the plaintext is stored too, so the key
    ///   can be looked at again later from the list.  The hash is still
    ///   what verification uses.
    pub fn create_api_token(
        &self,
        user: &AuthUser,
        name: &str,
        scopes: &[String],
        expires_days: i64,
        default_mode: &str,
        max_mode: &str,
        sandbox: bool,
        revealable: bool,
    ) -> AppResult<(ApiTokenInfo, String)> {
        let scopes = self.normalize_scopes(user, scopes)?;
        // What the key sees where no rule says otherwise: "all" or
        // "none".  A key that sees nothing by default is a key whose
        // owner meant to hand out a narrow view.
        let default_mode = match crate::permissions::Mode::parse(default_mode) {
            Some(crate::permissions::Mode::None) => "none".to_string(),
            _ => "all".to_string(),
        };
        // The ceiling of the key: how much it may ever do.  A key that
        // is born read-only stays read-only, whatever the rules below
        // it say.
        let max_mode = match max_mode.trim().to_ascii_lowercase().as_str() {
            "read" | "ro" | "只读" => "read".to_string(),
            _ => "write".to_string(),
        };
        let name = normalize_token_name(name);
        let token = format!("sfm_{}", random_hex(32));
        let token_hash = sha256_hex(token.as_bytes());
        let prefix: String = token.chars().take(12).collect();
        let id = random_hex(16);
        let created_at = now_secs();
        let expires_at = if expires_days <= 0 {
            0
        } else {
            created_at + expires_days.clamp(1, 3650) * 86400
        };
        let scopes_json = serde_json::to_string(&scopes).map_err(AppError::internal)?;
        let plain = if revealable { Some(token.clone()) } else { None };
        let info = ApiTokenInfo {
            id: id.clone(),
            name: name.clone(),
            prefix: prefix.clone(),
            scopes: scopes.clone(),
            default_mode: default_mode.clone(),
            max_mode: max_mode.clone(),
            rule_count: 0,
            sandbox,
            allow_permanent_delete: false,
            revealable,
            created_at,
            expires_at,
            last_used_at: None,
        };
        let user_id = user.id.clone();
        let username = user.username.clone();
        self.db.call_sync(move |conn| {
            conn.execute(
                "INSERT INTO api_tokens
                 (id, user_id, username, name, prefix, token_hash, scopes, created_at, expires_at,
                  default_mode, sandbox, max_mode, token_plain)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                rusqlite::params![
                    id,
                    user_id,
                    username,
                    name,
                    prefix,
                    token_hash,
                    scopes_json,
                    created_at,
                    expires_at,
                    default_mode,
                    sandbox,
                    max_mode,
                    plain
                ],
            )?;
            Ok(())
        })?;
        Ok((info, token))
    }

    /// Give a key a new secret, keeping everything else about it.
    ///
    /// This is the way out of "the copy of the token is gone": the
    /// key stays the same key -- same name, same scopes, same visible
    /// directories, same expiry -- and only the secret changes.  The
    /// old secret stops working at once, which is the point: a secret
    /// that may have leaked can be killed without losing the setup.
    ///
    /// Re-creating a key instead would mean re-doing the name and
    /// the whole set of directory rules, and the rules are the part
    /// nobody wants to redo.
    ///
    /// The plaintext is returned once: whether it is also *kept* is
    /// the key's visibility setting, and it travels with the rotation
    /// (or is set by `revealable`).  The rule is the one that holds
    /// for revoking as well -- the key belongs to the account that
    /// issued it, and to nobody else.
    pub fn rotate_api_token(
        &self,
        user_id: &str,
        id: &str,
        revealable: Option<bool>,
    ) -> AppResult<Option<String>> {
        let user_id = user_id.to_string();
        let id = id.to_string();
        let token = format!("sfm_{}", random_hex(32));
        let token_hash = sha256_hex(token.as_bytes());
        let prefix: String = token.chars().take(12).collect();
        self.db.call_sync(move |conn| {
            let was_revealable: Option<bool> = conn
                .query_row(
                    "SELECT token_plain IS NOT NULL FROM api_tokens WHERE id = ?1 AND user_id = ?2",
                    rusqlite::params![id, user_id],
                    |row| row.get::<_, i64>(0).map(|v| v != 0),
                )
                .optional()?;
            let Some(was_revealable) = was_revealable else {
                return Ok(None);
            };
            let revealable = revealable.unwrap_or(was_revealable);
            let plain: Option<&str> = if revealable { Some(token.as_str()) } else { None };
            conn.execute(
                "UPDATE api_tokens SET token_hash = ?1, prefix = ?2, token_plain = ?3
                 WHERE id = ?4 AND user_id = ?5",
                rusqlite::params![token_hash, prefix, plain, id, user_id],
            )?;
            Ok(Some(token))
        })
    }

    /// What the list can show of a key: the plaintext when it was kept.
    pub fn reveal_api_token(&self, user_id: &str, id: &str) -> AppResult<TokenSecret> {
        let user_id = user_id.to_string();
        let id = id.to_string();
        self.db.call_sync(move |conn| {
            let plain: Option<Option<String>> = conn
                .query_row(
                    "SELECT token_plain FROM api_tokens WHERE id = ?1 AND user_id = ?2",
                    rusqlite::params![id, user_id],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()?;
            Ok(match plain {
                None => TokenSecret::NotFound,
                Some(None) => TokenSecret::ShowOnce,
                Some(Some(value)) => TokenSecret::Stored(value),
            })
        })
    }

    /// Stop keeping the plaintext.  The secret itself is not touched:
    /// a key that already works keeps working, it just can no longer
    /// be looked at from the list.
    pub fn hide_api_token(&self, user_id: &str, id: &str) -> AppResult<bool> {
        let user_id = user_id.to_string();
        let id = id.to_string();
        self.db.call_sync(move |conn| {
            let changed = conn.execute(
                "UPDATE api_tokens SET token_plain = NULL WHERE id = ?1 AND user_id = ?2",
                rusqlite::params![id, user_id],
            )?;
            Ok(changed > 0)
        })
    }

    /// Every key of the netdisk, with the account it was handed out
    /// by.
    ///
    /// The administrator asks: "may any key read this folder?"  That
    /// is a question about all of them, not about the ones of one
    /// account.
    pub fn list_all_api_tokens(&self) -> AppResult<Vec<(ApiTokenInfo, String, String)>> {
        self.db.call_sync(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, name, prefix, scopes, created_at, expires_at, last_used_at,
                        default_mode,
                        (SELECT COUNT(*) FROM token_acl WHERE subject = api_tokens.id),
                        sandbox, max_mode,
                        user_id, username,
                        token_plain IS NOT NULL, allow_permanent_delete
                 FROM api_tokens ORDER BY created_at DESC",
            )?;
            let rows = stmt
                .query_map([], |row| -> rusqlite::Result<_> {
                    let scopes_text: String = row.get(3)?;
                    Ok((
                        ApiTokenInfo {
                            id: row.get(0)?,
                            name: row.get(1)?,
                            prefix: row.get(2)?,
                            scopes: serde_json::from_str(&scopes_text).unwrap_or_default(),
                            default_mode: row.get(7)?,
                            rule_count: row.get(8)?,
                            sandbox: row.get::<_, i64>(9)? != 0,
                            max_mode: row.get(10)?,
                            allow_permanent_delete: row.get::<_, i64>(14)? != 0,
                            revealable: row.get::<_, i64>(13)? != 0,
                            created_at: row.get(4)?,
                            expires_at: row.get(5)?,
                            last_used_at: row.get(6)?,
                        },
                        row.get::<_, String>(11)?,
                        row.get::<_, String>(12)?,
                    ))
                })?
                .filter_map(Result::ok)
                .collect();
            Ok(rows)
        })
    }

    pub fn list_api_tokens(&self, user_id: &str) -> AppResult<Vec<ApiTokenInfo>> {
        let user_id = user_id.to_string();
        self.db.call_sync(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT id, name, prefix, scopes, created_at, expires_at, last_used_at,
                        default_mode,
                        (SELECT COUNT(*) FROM token_acl WHERE subject = api_tokens.id),
                        sandbox, max_mode,
                        token_plain IS NOT NULL, allow_permanent_delete
                 FROM api_tokens WHERE user_id = ?1 ORDER BY created_at DESC",
            )?;
            let rows = stmt
                .query_map([user_id], |row| {
                    let scopes_text: String = row.get(3)?;
                    Ok(ApiTokenInfo {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        prefix: row.get(2)?,
                        scopes: serde_json::from_str(&scopes_text).unwrap_or_default(),
                        default_mode: row.get(7)?,
                        rule_count: row.get(8)?,
                        sandbox: row.get::<_, i64>(9)? != 0,
                        max_mode: row.get(10)?,
                        allow_permanent_delete: row.get::<_, i64>(12)? != 0,
                        revealable: row.get::<_, i64>(11)? != 0,
                        created_at: row.get(4)?,
                        expires_at: row.get(5)?,
                        last_used_at: row.get(6)?,
                    })
                })?
                .filter_map(Result::ok)
                .collect();
            Ok(rows)
        })
    }

    /// Whether this key may run commands in the sandbox.
    pub fn set_token_sandbox(&self, id: &str, enabled: bool) -> AppResult<bool> {
        let id = id.to_string();
        self.db.call_sync(move |conn| {
            let changed = conn.execute(
                "UPDATE api_tokens SET sandbox = ?1 WHERE id = ?2",
                rusqlite::params![if enabled { 1 } else { 0 }, id],
            )?;
            Ok(changed > 0)
        })
    }

    /// Whether this key may delete for good instead of moving things
    /// to the trash.
    pub fn set_token_permanent_delete(
        &self,
        user_id: &str,
        id: &str,
        allowed: bool,
    ) -> AppResult<bool> {
        let user_id = user_id.to_string();
        let id = id.to_string();
        self.db.call_sync(move |conn| {
            let changed = conn.execute(
                "UPDATE api_tokens SET allow_permanent_delete = ?1
                 WHERE id = ?2 AND user_id = ?3",
                rusqlite::params![if allowed { 1 } else { 0 }, id, user_id],
            )?;
            Ok(changed > 0)
        })
    }

    /// Whether the caller may delete for good.
    ///
    /// A session is the account itself at a keyboard and keeps the
    /// power it always had.  A key may only when it was signed that
    /// way; a key id that is no longer there is not allowed.
    pub fn may_delete_permanently(&self, user: &AuthUser) -> bool {
        let Some(token_id) = user.token_id.as_deref() else {
            return true;
        };
        let id = token_id.to_string();
        self.db
            .call_sync(move |conn| {
                let flag: Option<i64> = conn
                    .query_row(
                        "SELECT allow_permanent_delete FROM api_tokens WHERE id = ?1",
                        rusqlite::params![id],
                        |row| row.get(0),
                    )
                    .optional()?;
                Ok(flag.unwrap_or(0) != 0)
            })
            .unwrap_or(false)
    }

    /// Give a key a different name.
    ///
    /// The name is the only label a key has.  It says nothing about
    /// what the key can do, which is exactly why it is worth changing:
    /// it is what tells two keys apart when somebody is about to
    /// revoke one.
    ///
    /// The rule is the one that holds for revoking as well: the key
    /// belongs to the account that issued it, and to nobody else.
    ///
    /// Returns the name it had and the name it has now, so that the
    /// caller can write down both.  `None` means there is no such key
    /// on this account.
    pub fn rename_api_token(
        &self,
        user_id: &str,
        id: &str,
        name: &str,
    ) -> AppResult<Option<(String, String)>> {
        let user_id = user_id.to_string();
        let id = id.to_string();
        let name = normalize_token_name(name);
        self.db.call_sync(move |conn| {
            let old: Option<String> = conn
                .query_row(
                    "SELECT name FROM api_tokens WHERE id = ?1 AND user_id = ?2",
                    rusqlite::params![id, user_id],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(old) = old else {
                return Ok(None);
            };
            conn.execute(
                "UPDATE api_tokens SET name = ?1 WHERE id = ?2 AND user_id = ?3",
                rusqlite::params![name, id, user_id],
            )?;
            Ok(Some((old, name)))
        })
    }

    pub fn revoke_api_token(&self, user_id: &str, id: &str) -> AppResult<bool> {
        let user_id = user_id.to_string();
        let id = id.to_string();
        self.db.call_sync(move |conn| {
            let changed = conn.execute(
                "DELETE FROM api_tokens WHERE id = ?1 AND user_id = ?2",
                rusqlite::params![id, user_id],
            )?;
            Ok(changed > 0)
        })
    }

    pub fn user_for_api_token(&self, token: &str) -> AppResult<Option<AuthUser>> {
        let token_hash = sha256_hex(token.as_bytes());
        let now = now_secs();
        self.db.call_sync(move |conn| {
            let row = conn
                .query_row(
                    "SELECT t.id, u.id, u.username, u.role, u.disabled, t.scopes, t.expires_at,
                            t.default_mode, t.sandbox, t.max_mode
                     FROM api_tokens t JOIN users u ON u.id = t.user_id
                     WHERE t.token_hash = ?1",
                    [token_hash],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, i64>(4)?,
                            row.get::<_, String>(5)?,
                            row.get::<_, i64>(6)?,
                            row.get::<_, String>(7)?,
                            row.get::<_, i64>(8)?,
                            row.get::<_, String>(9)?,
                        ))
                    },
                )
                .ok();
            Ok(row.and_then(
                |(
                    token_id,
                    user_id,
                    username,
                    role,
                    disabled,
                    scopes_text,
                    expires_at,
                    default_mode,
                    sandbox,
                    max_mode,
                )| {
                    if disabled != 0 || (expires_at != 0 && expires_at < now) {
                        return None;
                    }
                    let scopes: Vec<String> =
                        serde_json::from_str(&scopes_text).unwrap_or_default();
                    let _ = conn.execute(
                        "UPDATE api_tokens SET last_used_at = ?1
                         WHERE id = ?2 AND (last_used_at IS NULL OR last_used_at < ?3)",
                        rusqlite::params![now, token_id, now - 60],
                    );
                    Some(AuthUser {
                        id: user_id,
                        username,
                        role,
                        scopes: Some(scopes),
                        // The key is a delegation of the account, and
                        // it has a view of its own.
                        token_id: Some(token_id),
                        default_mode: Some(default_mode),
                        max_mode: Some(max_mode),
                        sandbox: Some(sandbox != 0),
                    })
                },
            ))
        })
    }

    /// Session tokens and API tokens are both accepted. API tokens carry
    /// their own scopes; session tokens fall back to the account role.
    pub fn authenticate_token(&self, token: &str) -> AppResult<Option<AuthUser>> {
        let token = token.trim();
        if token.is_empty() {
            return Ok(None);
        }
        if token.starts_with("sfm_") {
            self.user_for_api_token(token)
        } else {
            self.user_for_token(token)
        }
    }

    pub fn set_password(&self, user_id: &str, password: &str) -> AppResult<bool> {
        if password.chars().count() < 4 {
            return Err(AppError::BadRequest("密码至少 4 个字符".into()));
        }
        let salt = random_hex(16);
        let digest = hash_password(password, &salt);
        let user_id = user_id.to_string();
        self.db.call_sync(move |conn| {
            let changed = conn.execute(
                "UPDATE users SET password_hash = ?1, salt = ?2 WHERE id = ?3",
                rusqlite::params![digest, salt, user_id],
            )?;
            Ok(changed > 0)
        })
    }

    /// Drop every session token of a name.
    ///
    /// A password that has been changed should not leave the old sessions
    /// alive: whoever holds an old token would keep it for the rest of its
    /// lifetime.
    fn revoke_all_tokens(&self, username: &str) -> AppResult<usize> {
        let username = username.to_string();
        let removed = self.db.call_sync(move |conn| {
            let removed = conn.execute("DELETE FROM tokens WHERE username = ?1", [&username])?;
            Ok(removed)
        })?;
        Ok(removed)
    }

    /// Remove the session tokens that have run out.
    ///
    /// The table only ever grows otherwise: every login adds a row and
    /// nothing takes them away.
    pub fn purge_expired_tokens(&self) -> AppResult<usize> {
        let now = now_secs() as f64;
        let removed = self.db.call_sync(move |conn| {
            let removed = conn.execute("DELETE FROM tokens WHERE expires < ?1", [now])?;
            Ok(removed)
        })?;
        Ok(removed)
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
        // The old sessions go with the old password.
        self.revoke_all_tokens(&username)?;
        self.clear_login_failures(&username)?;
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

    /// An administrator resetting somebody's password ends that person's
    /// sessions as well.
    pub fn admin_set_password(&self, user_id: &str, password: &str) -> AppResult<bool> {
        let changed = self.set_password(user_id, password)?;
        if changed {
            if let Some(user) = self.get_user(user_id)? {
                self.revoke_all_tokens(&user.username)?;
                self.clear_login_failures(&user.username)?;
            }
        }
        Ok(changed)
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


    // ---- the view of a key -------------------------------------------

    /// The rules of one key.
    pub fn token_rules(&self, token_id: &str) -> AppResult<Vec<crate::models::TokenRule>> {
        self.rules_of(token_id)
    }

    /// The rules that hold for every key.
    ///
    /// A folder that no key may see is written down once here, instead
    /// of once per key.
    pub fn global_token_rules(&self) -> AppResult<Vec<crate::models::TokenRule>> {
        self.rules_of(crate::auth::ALL_KEYS)
    }

    /// The rules of a subject, from the cache when they are there.
    fn rules_of(&self, subject: &str) -> AppResult<Vec<crate::models::TokenRule>> {
        {
            let cache = self.rules_cache.lock();
            if let Some((rules, at)) = cache.get(subject) {
                if at.elapsed() < RULES_CACHE_TTL {
                    return Ok(rules.clone());
                }
            }
        }
        let rules = self.read_rules(subject)?;
        self.rules_cache
            .lock()
            .insert(subject.to_string(), (rules.clone(), std::time::Instant::now()));
        Ok(rules)
    }

    /// Forget every set of rules that is known.
    fn forget_rules(&self) {
        self.rules_cache.lock().clear();
    }

    fn read_rules(&self, subject: &str) -> AppResult<Vec<crate::models::TokenRule>> {
        let subject = subject.to_string();
        self.db.call_sync(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT id, path, mode, created_at FROM token_acl
                 WHERE subject = ?1 ORDER BY path",
            )?;
            let rows = stmt
                .query_map([subject], |row| {
                    Ok(crate::models::TokenRule {
                        id: row.get(0)?,
                        path: row.get(1)?,
                        mode: row.get(2)?,
                        created_at: row.get(3)?,
                    })
                })?
                .filter_map(Result::ok)
                .collect();
            Ok(rows)
        })
    }

    /// Give a key a rule, or change the one it has.
    ///
    /// The subject says whose rule it is: the id of a key, or
    /// `ALL_KEYS` for every key.
    pub fn set_token_rule(
        &self,
        subject: &str,
        path: &str,
        mode: &str,
    ) -> AppResult<crate::models::TokenRule> {
        let path = path.trim().trim_matches('/').to_string();
        if path.is_empty() {
            return Err(AppError::BadRequest(
                "路径不能为空：规则说的是某个位置".into(),
            ));
        }
        if path.split('/').any(|part| part == ".." || part == ".") {
            return Err(AppError::BadRequest(format!(
                "路径写错了：{path}。写的是网盘里的位置，比如 /合同/2026"
            )));
        }
        let mode = match crate::permissions::Mode::parse(mode) {
            Some(m) => m.as_str().to_string(),
            None => {
                return Err(AppError::BadRequest(format!(
                    "不认识的权限：{mode}。可以是 none、read 或 write"
                )))
            }
        };
        let subject = subject.to_string();
        let id = random_hex(16);
        let created_at = now_secs();
        self.db.call_sync(move |conn| {
            conn.execute(
                "INSERT INTO token_acl (id, subject, path, mode, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(subject, path) DO UPDATE SET mode = excluded.mode",
                rusqlite::params![id, subject, path, mode, created_at],
            )?;
            let id: String = conn.query_row(
                "SELECT id FROM token_acl WHERE subject = ?1 AND path = ?2",
                rusqlite::params![subject, path],
                |row| row.get(0),
            )?;
            Ok(crate::models::TokenRule {
                id,
                path,
                mode,
                created_at,
            })
        })
        .map(|rule| {
            // A rule that changed is a rule that may be read from the
            // database again at once.
            self.forget_rules();
            rule
        })
    }

    /// Take a rule away.
    pub fn delete_token_rule(&self, rule_id: &str) -> AppResult<bool> {
        let rule_id = rule_id.to_string();
        let changed = self.db.call_sync(move |conn| {
            let changed = conn.execute(
                "DELETE FROM token_acl WHERE id = ?1",
                rusqlite::params![rule_id],
            )?;
            Ok(changed > 0)
        })?;
        if changed {
            self.forget_rules();
        }
        Ok(changed)
    }

    /// What a key sees where no rule says otherwise.
    pub fn set_token_default_mode(&self, token_id: &str, mode: &str) -> AppResult<String> {
        let mode = match crate::permissions::Mode::parse(mode) {
            Some(crate::permissions::Mode::None) => "none".to_string(),
            Some(_) => "all".to_string(),
            None => {
                return Err(AppError::BadRequest(format!(
                    "不认识的默认权限：{mode}。可以是 all 或 none"
                )))
            }
        };
        let token_id = token_id.to_string();
        let mode_for_db = mode.clone();
        self.db.call_sync(move |conn| {
            conn.execute(
                "UPDATE api_tokens SET default_mode = ?1 WHERE id = ?2",
                rusqlite::params![mode_for_db, token_id],
            )?;
            Ok(())
        })?;
        Ok(mode)
    }

    /// What a key sees where no rule says otherwise.
    pub fn token_default_mode(&self, token_id: &str) -> AppResult<String> {
        let token_id = token_id.to_string();
        self.db.call_sync(move |conn| {
            let mode: Option<String> = conn
                .query_row(
                    "SELECT default_mode FROM api_tokens WHERE id = ?1",
                    [token_id],
                    |row| row.get(0),
                )
                .ok();
            Ok(mode.unwrap_or_else(|| "all".to_string()))
        })
    }

    /// The ceiling of a key: the most it may ever do.
    ///
    /// "read" means the key may look at things but never change them,
    /// whatever the rules under it say.  "write" means the rules
    /// decide on their own.
    pub fn token_max_mode(&self, token_id: &str) -> AppResult<String> {
        let token_id = token_id.to_string();
        self.db.call_sync(move |conn| {
            let mode: Option<String> = conn
                .query_row(
                    "SELECT max_mode FROM api_tokens WHERE id = ?1",
                    [token_id],
                    |row| row.get(0),
                )
                .ok();
            Ok(match mode.as_deref() {
                Some("read") => "read".to_string(),
                _ => "write".to_string(),
            })
        })
    }

    /// Set the scopes of a key, after the fact.
    ///
    /// The scopes are what the key may do at all; the ceiling (密钥权限)
    /// is the most it may ever do.  Both are needed, and neither
    /// replaces the other: a key with the write scope but a read-only
    /// ceiling may not write, and a key with a write ceiling but no
    /// write scope may not either.
    ///
    /// Until now the scopes were fixed when the key was issued, so a
    /// key handed out read-only could never become read-write -- the
    /// only way was to issue a new one and change every place that
    /// used the old secret.  The scopes are read from the row on every
    /// request, so a change takes hold at once and the secret does not
    /// have to be issued again.
    pub fn set_token_scopes(
        &self,
        user: &AuthUser,
        token_id: &str,
        scopes: &[String],
    ) -> AppResult<Vec<String>> {
        // The same rules as when the key was issued: a caller may not
        // hand out more than it has itself.
        let scopes = self.normalize_scopes(user, scopes)?;
        let scopes_json = serde_json::to_string(&scopes).map_err(AppError::internal)?;
        let token_id = token_id.to_string();
        let changed = self.db.call_sync(move |conn| {
            conn.execute(
                "UPDATE api_tokens SET scopes = ?1 WHERE id = ?2",
                rusqlite::params![scopes_json, token_id],
            )
        })?;
        if changed == 0 {
            return Err(AppError::NotFound("没有这个密钥".into()));
        }
        Ok(scopes)
    }

    /// Set the ceiling of a key.
    pub fn set_token_max_mode(&self, token_id: &str, mode: &str) -> AppResult<String> {
        let mode = match mode.trim().to_ascii_lowercase().as_str() {
            "read" | "ro" | "只读" => "read".to_string(),
            "write" | "rw" | "all" => "write".to_string(),
            _ => {
                return Err(AppError::BadRequest(format!(
                    "不认识的密钥权限：{mode}。可以是 read（只读）或 write（可读写）"
                )))
            }
        };
        let token_id = token_id.to_string();
        let mode_for_db = mode.clone();
        self.db.call_sync(move |conn| {
            conn.execute(
                "UPDATE api_tokens SET max_mode = ?1 WHERE id = ?2",
                rusqlite::params![mode_for_db, token_id],
            )?;
            Ok(())
        })?;
        Ok(mode)
    }

    /// The key with that id, if it is one.
    pub fn token_exists(&self, token_id: &str) -> AppResult<bool> {
        let token_id = token_id.to_string();
        self.db.call_sync(move |conn| {
            let found: i64 = conn.query_row(
                "SELECT COUNT(*) FROM api_tokens WHERE id = ?1",
                [token_id],
                |row| row.get(0),
            )?;
            Ok(found > 0)
        })
    }

    // ---- short-lived tokens ------------------------------------------

    pub fn issue_stream_token(&self, path: &str, ttl: i64) -> (String, i64) {
        let expires = now_secs() + ttl.clamp(60, 24 * 3600);
        let sig = self.sign(&format!("{path}:{expires}"));
        (format!("{expires}.{sig}"), expires)
    }

    pub fn verify_stream_token(&self, path: &str, token: &str) -> bool {
        self.verify_signed(path, token, "")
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

/// What there is to show of a key's secret.
///
/// "shown once" is a choice made when the key was signed, not a
/// failure: the server only ever had the hash for those.
pub enum TokenSecret {
    /// No such key on this account.
    NotFound,
    /// Signed as "shown once"; only the hash was kept.
    ShowOnce,
    /// Signed as "can be viewed again"; this is the plaintext.
    Stored(String),
}

/// The name of a key, as it will be stored.
///
/// A name is a label for a person, not a rule for the machine, so
/// there is not much to check: it has to be something, and it has to
/// fit on a line.
///
/// A name that was not given falls back to the moment the key was
/// made.  Not a fixed word: two keys made without a name would then
/// carry the same label, and the label is the only thing that tells
/// them apart in the list where somebody goes to revoke one.
fn normalize_token_name(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        default_token_name()
    } else {
        trimmed.chars().take(100).collect()
    }
}

/// The name a key gets when nobody gave it one.
///
/// The prefix says what the thing is, not who it is for: a key handed
/// to a scheduled job is not an "agent" key, and calling it one puts
/// a wrong fact on the label.
fn default_token_name() -> String {
    chrono::Local::now().format("apikey-%Y%m%d-%H%M").to_string()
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

    let bearer = req
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|v| v.trim().to_string());
    let api_key = req
        .headers()
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim().to_string());
    if let Some(token) = bearer.or(api_key) {
        if let Some(user) = auth.authenticate_token(&token)? {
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
            "/api/fs/download"
                | "/api/fs/download-zip"
                | "/api/fs/inline"
                | "/api/thumbnails"
        ) {
            let query = req.uri().query().unwrap_or("");
            let params: std::collections::HashMap<String, String> =
                serde_urlencoded::from_str(query).unwrap_or_default();
            let target = params.get("path").cloned().unwrap_or_default();
            // Tokens are signed over the resolved host path; the URL
            // carries the virtual netdisk path (`/docs/a.pdf`).
            let resolved = crate::util::resolve_under_root(&state.cfg.storage_root, &target)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|_| target.clone());
            let token = params
                .get("st")
                .or_else(|| params.get("tt"))
                .cloned()
                .unwrap_or_default();
            let valid = if path == "/api/thumbnails" {
                auth.verify_directory_token(&resolved, &token)
            } else {
                auth.verify_stream_token(&resolved, &token)
            };
            if valid {
                req.extensions_mut().insert(AuthUser::anonymous_admin());
                return Ok(next.run(req).await);
            }
        }
    }

    Err(AppError::Unauthorized("没有登录".into()))
}

/// The subject of a rule that holds for every key.
pub const ALL_KEYS: &str = "*";

pub fn ensure_admin(user: &AuthUser) -> AppResult<()> {
    if user.is_admin_session() && user.has_scope("admin") {
        Ok(())
    } else {
        Err(AppError::Forbidden(
            "只有管理员（且 token 带 admin scope）可以执行这个操作".into(),
        ))
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    /// A throwaway service on a throwaway database.
    ///
    /// No initial password: the bootstrap would otherwise create the
    /// administrator before the test gets a chance to.
    fn test_service() -> (AuthService, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::Db::open(&dir.path().join("app.db")).unwrap();
        crate::db::init_schema(&db, &db, &db).unwrap();
        let auth = AuthService::new(db, String::new(), true).unwrap();
        (auth, dir)
    }

    fn auth_user(user: &UserInfo) -> AuthUser {
        AuthUser {
            id: user.id.clone(),
            username: user.username.clone(),
            role: user.role.clone(),
            scopes: None,
            token_id: None,
            default_mode: None,
            max_mode: None,
            sandbox: None,
        }
    }

    /// A key that was signed has to work again afterwards.
    ///
    /// The row is written with everything the key is: its scopes, what
    /// it may see by default, and whether it may run commands.  A
    /// column that is written but not read back is a key that is
    /// broken in a way nobody notices until an agent tries it.
    #[test]
    fn a_signed_key_can_be_used_again() {
        let (auth, _dir) = test_service();
        let created = auth.create_user("admin", "password123", "admin").unwrap();
        let user = auth_user(&created);
        let (info, token) = auth
            .create_api_token(&user, "agent", &["read".to_string()], 30, "none", "write", true, false)
            .unwrap();
        assert!(info.sandbox);

        let found = auth
            .user_for_api_token(&token)
            .unwrap()
            .expect("the key should be found");
        assert_eq!(found.token_id.as_deref(), Some(info.id.as_str()));
        assert_eq!(found.default_mode.as_deref(), Some("none"));
        assert_eq!(found.sandbox, Some(true));

        // And it shows up in the list, with what it is.
        let listed = auth.list_api_tokens(&user.id).unwrap();
        assert_eq!(listed.len(), 1);
        assert!(listed[0].sandbox);
        assert_eq!(listed[0].default_mode, "none");
    }

    #[test]
    fn a_key_can_be_given_another_name() {
        let (auth, _dir) = test_service();
        let created = auth.create_user("admin", "password123", "admin").unwrap();
        let user = auth_user(&created);
        let (info, _token) = auth
            .create_api_token(&user, "agent", &["read".to_string()], 30, "all", "write", false, false)
            .unwrap();

        let (old, new) = auth
            .rename_api_token(&user.id, &info.id, "备份任务")
            .unwrap()
            .expect("这把 key 是这个账号的");
        assert_eq!(old, "agent");
        assert_eq!(new, "备份任务");
        let listed = auth.list_api_tokens(&user.id).unwrap();
        assert_eq!(listed[0].name, "备份任务");
        // The name is a label, not a rule: nothing else about the key
        // moves when it changes.
        assert_eq!(listed[0].prefix, info.prefix);
        assert_eq!(listed[0].scopes, info.scopes);
        assert_eq!(listed[0].max_mode, info.max_mode);
    }

    #[test]
    fn a_key_of_another_account_cannot_be_renamed() {
        let (auth, _dir) = test_service();
        let first = auth.create_user("one", "password123", "admin").unwrap();
        let second = auth.create_user("two", "password123", "admin").unwrap();
        let owner = auth_user(&first);
        let stranger = auth_user(&second);
        let (info, _token) = auth
            .create_api_token(&owner, "agent", &["read".to_string()], 30, "all", "write", false, false)
            .unwrap();

        assert!(auth
            .rename_api_token(&stranger.id, &info.id, "偷来的")
            .unwrap()
            .is_none());
        let listed = auth.list_api_tokens(&owner.id).unwrap();
        assert_eq!(listed[0].name, "agent");
    }

    #[test]
    fn a_rotated_key_is_the_same_key_with_a_new_secret() {
        let (auth, _dir) = test_service();
        let created = auth.create_user("admin", "password123", "admin").unwrap();
        let user = auth_user(&created);
        let (info, old_token) = auth
            .create_api_token(&user, "饮食健康管理", &["read".to_string()], 30, "none", "write", false, false)
            .unwrap();

        let new_token = auth
            .rotate_api_token(&user.id, &info.id, None)
            .unwrap()
            .expect("这把 key 是这个账号的");
        assert_ne!(new_token, old_token);

        // The old secret is dead.
        assert!(auth.user_for_api_token(&old_token).unwrap().is_none());
        // The new one works, and it is the same key: same id, same
        // name, same scopes, same visible directories.
        let found = auth
            .user_for_api_token(&new_token)
            .unwrap()
            .expect("新密钥应该能用");
        assert_eq!(found.token_id.as_deref(), Some(info.id.as_str()));
        assert_eq!(found.default_mode.as_deref(), Some("none"));

        let listed = auth.list_api_tokens(&user.id).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, info.id);
        assert_eq!(listed[0].name, "饮食健康管理");
        assert_eq!(listed[0].scopes, info.scopes);
        assert_eq!(listed[0].default_mode, "none");
        // The prefix is how the key is recognised in the list, so it
        // has to follow the secret.
        assert_eq!(listed[0].prefix, new_token.chars().take(12).collect::<String>());
    }

    #[test]
    fn a_key_signed_to_be_viewed_again_can_be_looked_at_again() {
        let (auth, _dir) = test_service();
        let created = auth.create_user("admin", "password123", "admin").unwrap();
        let user = auth_user(&created);
        let (info, token) = auth
            .create_api_token(&user, "饮食健康管理", &["read".to_string()], 30, "all", "write", false, true)
            .unwrap();
        assert!(info.revealable);

        // The list says it can be viewed again...
        let listed = auth.list_api_tokens(&user.id).unwrap();
        assert!(listed[0].revealable);
        // ...and it gives back exactly the plaintext that was shown at
        // creation.
        match auth.reveal_api_token(&user.id, &info.id).unwrap() {
            TokenSecret::Stored(shown) => assert_eq!(shown, token),
            _ => panic!("应该能拿回明文"),
        }
        // The hash is still what the key is checked against, so the
        // stored copy does not change how a request is authenticated.
        assert!(auth.user_for_api_token(&token).unwrap().is_some());
    }

    #[test]
    fn a_shown_once_key_has_no_plaintext_to_show() {
        let (auth, _dir) = test_service();
        let created = auth.create_user("admin", "password123", "admin").unwrap();
        let user = auth_user(&created);
        let (info, _token) = auth
            .create_api_token(&user, "agent", &["read".to_string()], 30, "all", "write", false, false)
            .unwrap();
        assert!(!info.revealable);
        assert!(!auth.list_api_tokens(&user.id).unwrap()[0].revealable);
        assert!(matches!(
            auth.reveal_api_token(&user.id, &info.id).unwrap(),
            TokenSecret::ShowOnce
        ));
        // Somebody else's key is not even found.
        let other = auth.create_user("other", "password123", "admin").unwrap();
        let stranger = auth_user(&other);
        assert!(matches!(
            auth.reveal_api_token(&stranger.id, &info.id).unwrap(),
            TokenSecret::NotFound
        ));
    }

    #[test]
    fn hiding_the_plaintext_leaves_the_secret_working() {
        let (auth, _dir) = test_service();
        let created = auth.create_user("admin", "password123", "admin").unwrap();
        let user = auth_user(&created);
        let (info, token) = auth
            .create_api_token(&user, "agent", &["read".to_string()], 30, "all", "write", false, true)
            .unwrap();
        assert!(auth.hide_api_token(&user.id, &info.id).unwrap());
        assert!(matches!(
            auth.reveal_api_token(&user.id, &info.id).unwrap(),
            TokenSecret::ShowOnce
        ));
        // The key itself was not touched: same secret, still valid.
        assert!(auth.user_for_api_token(&token).unwrap().is_some());
    }

    #[test]
    fn rotating_can_change_whether_the_plaintext_is_kept() {
        let (auth, _dir) = test_service();
        let created = auth.create_user("admin", "password123", "admin").unwrap();
        let user = auth_user(&created);
        // Signed shown-once, then rotated into viewable.
        let (info, _token) = auth
            .create_api_token(&user, "agent", &["read".to_string()], 30, "all", "write", false, false)
            .unwrap();
        let new_token = auth
            .rotate_api_token(&user.id, &info.id, Some(true))
            .unwrap()
            .expect("这把 key 是这个账号的");
        match auth.reveal_api_token(&user.id, &info.id).unwrap() {
            TokenSecret::Stored(shown) => assert_eq!(shown, new_token),
            _ => panic!("旋转后应该能查看"),
        }
        // A rotation that does not mention the choice keeps it.
        let again = auth
            .rotate_api_token(&user.id, &info.id, None)
            .unwrap()
            .unwrap();
        match auth.reveal_api_token(&user.id, &info.id).unwrap() {
            TokenSecret::Stored(shown) => assert_eq!(shown, again),
            _ => panic!("旋转应该保留「多次可见」"),
        }
        // And it can go back to shown-once.
        auth.rotate_api_token(&user.id, &info.id, Some(false)).unwrap();
        assert!(matches!(
            auth.reveal_api_token(&user.id, &info.id).unwrap(),
            TokenSecret::ShowOnce
        ));
    }

    #[test]
    fn a_key_of_another_account_cannot_be_rotated() {
        let (auth, _dir) = test_service();
        let first = auth.create_user("one", "password123", "admin").unwrap();
        let second = auth.create_user("two", "password123", "admin").unwrap();
        let owner = auth_user(&first);
        let stranger = auth_user(&second);
        let (info, _token) = auth
            .create_api_token(&owner, "agent", &["read".to_string()], 30, "all", "write", false, false)
            .unwrap();

        assert!(auth
            .rotate_api_token(&stranger.id, &info.id, None)
            .unwrap()
            .is_none());
    }

    #[test]
    fn a_name_that_is_nothing_falls_back_to_the_moment_it_was_made() {
        let (auth, _dir) = test_service();
        let created = auth.create_user("admin", "password123", "admin").unwrap();
        let user = auth_user(&created);
        let (info, _token) = auth
            .create_api_token(&user, "", &["read".to_string()], 30, "all", "write", false, false)
            .unwrap();
        // Not a fixed word: two keys made without a name have to be
        // told apart in the list.
        assert!(
            info.name.starts_with("apikey-"),
            "没有名字的 key 该按时刻命名：{}",
            info.name
        );

        let (_, new) = auth
            .rename_api_token(&user.id, &info.id, "   ")
            .unwrap()
            .expect("这把 key 是这个账号的");
        assert!(new.starts_with("apikey-"), "留空改名也该按时刻命名：{new}");
    }

    #[test]
    fn a_session_token_lasts_two_days() {
        let (auth, _dir) = test_service();
        auth.create_user("admin", "password123", "admin").unwrap();
        let token = auth.issue_token("admin").unwrap();
        let (expires, created): (f64, f64) = auth
            .db
            .call_sync(|conn| {
                Ok(conn.query_row(
                    "SELECT expires, created_at FROM tokens WHERE token = ?1",
                    [&token],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?)
            })
            .unwrap();
        assert_eq!((expires - created) as i64, 2 * 24 * 3600);
    }

    #[test]
    fn changing_the_password_ends_the_old_sessions() {
        let (auth, _dir) = test_service();
        auth.create_user("admin", "password123", "admin").unwrap();
        let old = auth.issue_token("admin").unwrap();
        assert!(auth.user_for_token(&old).unwrap().is_some());

        let user = auth.verify_login("admin", "password123").unwrap().unwrap();
        let user = auth_user(&user);
        auth.change_password(&user, "password123", "newpassword")
            .unwrap();

        assert!(
            auth.user_for_token(&old).unwrap().is_none(),
            "the old session is still alive after a password change"
        );
        // The new session works.
        let new = auth.issue_token("admin").unwrap();
        assert!(auth.user_for_token(&new).unwrap().is_some());
    }

    #[test]
    fn too_many_wrong_passwords_lock_the_name_out() {
        let (auth, _dir) = test_service();
        auth.create_user("admin", "password123", "admin").unwrap();

        for _ in 0..LOGIN_MAX_FAILURES {
            assert!(auth.verify_login("admin", "wrong").unwrap().is_none());
        }
        // Now it is locked, even with the right password.
        let locked = auth.verify_login("admin", "password123");
        assert!(
            matches!(locked, Err(AppError::TooManyRequests(_))),
            "expected a lockout, got {locked:?}"
        );
    }

    #[test]
    fn a_successful_login_clears_the_failure_count() {
        let (auth, _dir) = test_service();
        auth.create_user("admin", "password123", "admin").unwrap();
        for _ in 0..(LOGIN_MAX_FAILURES - 1) {
            assert!(auth.verify_login("admin", "wrong").unwrap().is_none());
        }
        assert!(auth.verify_login("admin", "password123").unwrap().is_some());
        // The count is back to zero, so the next wrong one does not lock.
        assert!(auth.verify_login("admin", "wrong").unwrap().is_none());
        assert!(auth.verify_login("admin", "password123").unwrap().is_some());
    }

    #[test]
    fn expired_tokens_are_purged() {
        let (auth, _dir) = test_service();
        auth.create_user("admin", "password123", "admin").unwrap();
        let token = auth.issue_token("admin").unwrap();
        // Make it look expired.
        auth.db
            .call_sync(|conn| {
                conn.execute(
                    "UPDATE tokens SET expires = 1 WHERE token = ?1",
                    [&token],
                )?;
                Ok(())
            })
            .unwrap();
        assert_eq!(auth.purge_expired_tokens().unwrap(), 1);
        assert!(auth.user_for_token(&token).unwrap().is_none());
    }

    #[test]
    fn password_hash_is_deterministic_and_salted() {
        let a = hash_password("correct horse", "salt-a");
        let b = hash_password("correct horse", "salt-a");
        let c = hash_password("correct horse", "salt-b");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.len(), 64);
    }

    fn api_user(scopes: Vec<&str>) -> AuthUser {
        AuthUser {
            id: "u1".into(),
            username: "admin".into(),
            role: "admin".into(),
            scopes: Some(scopes.into_iter().map(|s| s.to_string()).collect()),
            token_id: None,
            default_mode: None,
            max_mode: None,
            sandbox: None,
        }
    }

    #[test]
    fn scopes_are_hierarchical() {
        let read = api_user(vec!["read"]);
        assert!(read.has_scope("read"));
        assert!(!read.has_scope("write"));
        assert!(!read.has_scope("admin"));

        let write = api_user(vec!["write"]);
        assert!(write.has_scope("read"));
        assert!(write.has_scope("write"));
        assert!(!write.has_scope("admin"));

        let admin = api_user(vec!["admin"]);
        assert!(admin.has_scope("read"));
        assert!(admin.has_scope("write"));
        assert!(admin.has_scope("admin"));
    }

    #[test]
    fn admin_routes_need_admin_scope_for_api_tokens() {
        assert!(ensure_admin(&api_user(vec!["read"])).is_err());
        assert!(ensure_admin(&api_user(vec!["write"])).is_err());
        assert!(ensure_admin(&api_user(vec!["admin"])).is_ok());
        // A normal session token has no scope list and keeps the old
        // role-based behaviour.
        let session = AuthUser {
            id: "u1".into(),
            username: "admin".into(),
            role: "admin".into(),
            scopes: None,
            token_id: None,
            default_mode: None,
            max_mode: None,
            sandbox: None,
        };
        assert!(ensure_admin(&session).is_ok());
    }

    /// The scopes of a key can be widened and narrowed after the fact.
    ///
    /// They used to be fixed when the key was issued, so a key handed
    /// out read-only could never become read-write -- the only way was
    /// a new key and a new secret everywhere.
    #[test]
    fn the_scopes_of_a_key_can_be_changed_after_it_is_issued() {
        let (auth, _dir) = test_service();
        let created = auth.create_user("admin", "password123", "admin").unwrap();
        let admin = auth_user(&created);
        let (info, token) = auth
            .create_api_token(
                &admin,
                "agent",
                &["read".to_string()],
                0,
                "none",
                "write",
                false,
                false,
            )
            .unwrap();
        let key = auth.user_for_api_token(&token).unwrap().unwrap();
        // A read-only key cannot write anything.
        assert!(key.has_scope("read"));
        assert!(!key.has_scope("write"));

        // Widening it takes hold at once, and the secret is the same
        // one: the secret is not what carries the scopes.
        let scopes = auth
            .set_token_scopes(&admin, &info.id, &["read".to_string(), "write".to_string()])
            .unwrap();
        assert_eq!(scopes.len(), 2);
        let widened = auth.user_for_api_token(&token).unwrap().unwrap();
        assert!(widened.has_scope("write"));
        assert_eq!(widened.token_id, key.token_id);

        // And it can be narrowed again.
        auth.set_token_scopes(&admin, &info.id, &["read".to_string()])
            .unwrap();
        let narrowed = auth.user_for_api_token(&token).unwrap().unwrap();
        assert!(!narrowed.has_scope("write"));

        // A key that is not there cannot be changed.
        let err = auth
            .set_token_scopes(&admin, "no-such-token", &["read".to_string()])
            .unwrap_err();
        assert!(err.to_string().contains("没有这个密钥"));
    }

    /// The scopes a caller hands out may not be wider than its own.
    #[test]
    fn a_key_cannot_be_widened_beyond_what_the_caller_has() {
        let (auth, _dir) = test_service();
        let created = auth.create_user("admin", "password123", "admin").unwrap();
        let admin = auth_user(&created);
        let (info, token) = auth
            .create_api_token(
                &admin,
                "agent",
                &["read".to_string()],
                0,
                "none",
                "write",
                false,
                false,
            )
            .unwrap();
        // The key itself is read-only, so it cannot hand out write.
        let key = auth.user_for_api_token(&token).unwrap().unwrap();
        let err = auth
            .set_token_scopes(&key, &info.id, &["read".to_string(), "write".to_string()])
            .unwrap_err();
        assert!(err.to_string().contains("不能创建权限更高"), "{err}");
    }

    #[test]
    fn a_key_may_not_delete_for_good_until_it_is_signed_that_way() {
        let (auth, _dir) = test_service();
        let created = auth.create_user("admin", "password123", "admin").unwrap();
        let user = auth_user(&created);
        let (info, token) = auth
            .create_api_token(
                &user,
                "agent",
                &["write".to_string()],
                30,
                "all",
                "write",
                false,
                false,
            )
            .unwrap();
        // Off unless asked for.
        assert!(!info.allow_permanent_delete);
        assert!(!auth.list_api_tokens(&user.id).unwrap()[0].allow_permanent_delete);
        let key = auth.user_for_api_token(&token).unwrap().unwrap();
        assert!(!auth.may_delete_permanently(&key));
        // A person at the keyboard keeps the power they always had.
        assert!(auth.may_delete_permanently(&user));
        // An id that is not a key at all is not allowed either.
        let mut stray = user.clone();
        stray.token_id = Some("no-such-token".into());
        assert!(!auth.may_delete_permanently(&stray));

        // Turning it on is a setting on the key, not a new secret.
        assert!(auth
            .set_token_permanent_delete(&user.id, &info.id, true)
            .unwrap());
        assert!(auth.list_api_tokens(&user.id).unwrap()[0].allow_permanent_delete);
        assert!(auth.may_delete_permanently(&key));
        assert!(auth.user_for_api_token(&token).unwrap().is_some());

        // Another account cannot flip it.
        let other = auth.create_user("other", "password123", "admin").unwrap();
        let stranger = auth_user(&other);
        assert!(!auth
            .set_token_permanent_delete(&stranger.id, &info.id, false)
            .unwrap());
        assert!(auth.may_delete_permanently(&key));
    }

    #[test]
    fn constant_time_compare_works() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }
}
