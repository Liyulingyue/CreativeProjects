use crate::error::{AppError, AppResult};
use crate::models::Share;
use crate::state::AppState;
use crate::util::{now_secs, random_hex};
use base64::Engine;
use rusqlite::Row;

const MAX_EXPIRY_DAYS: i64 = 3650;

#[derive(Clone, Debug)]
pub struct ShareRecord {
    pub id: String,
    pub path: String,
    pub is_dir: bool,
    pub size: i64,
    pub name: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub password_hash: Option<String>,
    pub max_downloads: i64,
    pub downloads: i64,
    pub last_access: i64,
    pub revoked: bool,
}

impl ShareRecord {
    pub fn expired(&self) -> bool {
        self.expires_at > 0 && self.expires_at < now_secs()
    }

    pub fn used_up(&self) -> bool {
        self.max_downloads > 0 && self.downloads >= self.max_downloads
    }

    pub fn active(&self) -> bool {
        !self.revoked && !self.expired() && !self.used_up()
    }

    pub fn has_password(&self) -> bool {
        self.password_hash.is_some()
    }

    pub fn to_public(&self) -> Share {
        Share {
            id: self.id.clone(),
            path: crate::util::virtual_from_key(&self.path),
            is_dir: self.is_dir,
            size: self.size,
            name: self.name.clone(),
            created_at: self.created_at,
            expires_at: self.expires_at,
            has_password: self.has_password(),
            max_downloads: self.max_downloads,
            downloads: self.downloads,
            last_access: self.last_access,
            revoked: self.revoked,
            expired: self.expired(),
            used_up: self.used_up(),
            active: self.active(),
        }
    }
}

fn row_to_record(row: &Row<'_>) -> rusqlite::Result<ShareRecord> {
    Ok(ShareRecord {
        id: row.get(0)?,
        path: row.get(1)?,
        is_dir: row.get::<_, i64>(2)? != 0,
        size: row.get(3)?,
        name: row.get(4)?,
        created_at: row.get(5)?,
        expires_at: row.get(6)?,
        password_hash: row.get(7)?,
        max_downloads: row.get(8)?,
        downloads: row.get(9)?,
        last_access: row.get(10)?,
        revoked: row.get::<_, i64>(11)? != 0,
    })
}

const SELECT: &str = "SELECT id, path, is_dir, size, name, created_at, expires_at, password_hash, max_downloads, downloads, last_access, revoked FROM shares";

#[allow(clippy::too_many_arguments)]
pub fn create(
    state: &AppState,
    path: &str,
    is_dir: bool,
    size: i64,
    name: &str,
    expiry_days: i64,
    password: &str,
    max_downloads: i64,
) -> AppResult<Share> {
    let mut bytes = [0u8; 24];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut bytes);
    let id = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    let now = now_secs();
    let days = expiry_days.clamp(0, MAX_EXPIRY_DAYS);
    let expires_at = if days > 0 { now + days * 86400 } else { 0 };
    let password_hash = if password.trim().is_empty() {
        None
    } else {
        Some(hash_password(password))
    };
    let id_for_db = id.clone();
    // The share stores the key, not the host path: a link that outlives
    // the machine it was made on is the whole point of a share.
    let path = path.to_string();
    let name = name.to_string();
    let hash_for_db = password_hash.clone();
    state.db.call_sync(move |conn| {
        conn.execute(
            "INSERT INTO shares (id, path, is_dir, size, name, created_at, expires_at,
                                 password_hash, max_downloads, downloads, last_access, revoked)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, 0, 0)",
            rusqlite::params![
                id_for_db,
                path,
                if is_dir { 1 } else { 0 },
                size,
                name,
                now,
                expires_at,
                hash_for_db,
                max_downloads.max(0),
            ],
        )?;
        Ok(())
    })?;
    get(state, &id)?
        .map(|r| r.to_public())
        .ok_or_else(|| AppError::internal("分享创建后读不到"))
}

pub fn get(state: &AppState, id: &str) -> AppResult<Option<ShareRecord>> {
    state.db.call_sync(|conn| {
        let row = conn
            .query_row(&format!("{SELECT} WHERE id = ?1"), [id], row_to_record)
            .ok();
        Ok(row)
    })
}

pub fn get_password_hash(state: &AppState, id: &str) -> AppResult<Option<String>> {
    state.db.call_sync(|conn| {
        let hash = conn
            .query_row(
                "SELECT password_hash FROM shares WHERE id = ?1",
                [id],
                |row| row.get::<_, Option<String>>(0),
            )
            .ok()
            .flatten();
        Ok(hash)
    })
}

pub fn list(state: &AppState) -> AppResult<Vec<Share>> {
    state.db.call_sync(|conn| {
        let mut stmt = conn.prepare(&format!("{SELECT} ORDER BY created_at DESC"))?;
        let rows = stmt
            .query_map([], row_to_record)?
            .filter_map(Result::ok)
            .map(|r| r.to_public())
            .collect();
        Ok(rows)
    })
}

pub fn revoke(state: &AppState, id: &str) -> AppResult<bool> {
    state.db.call_sync(|conn| {
        let changed = conn.execute("UPDATE shares SET revoked = 1 WHERE id = ?1", [id])?;
        Ok(changed > 0)
    })
}

pub fn set_expiry(state: &AppState, id: &str, expiry_days: i64) -> AppResult<bool> {
    let now = now_secs();
    let days = expiry_days.clamp(0, MAX_EXPIRY_DAYS);
    let expires_at = if days > 0 { now + days * 86400 } else { 0 };
    state.db.call_sync(move |conn| {
        let changed = conn.execute(
            "UPDATE shares SET expires_at = ?1 WHERE id = ?2",
            rusqlite::params![expires_at, id],
        )?;
        Ok(changed > 0)
    })
}

pub fn purge(state: &AppState, ids: Option<Vec<String>>) -> AppResult<usize> {
    state.db.call_sync(move |conn| {
        let changed = match ids {
            Some(ids) if !ids.is_empty() => {
                let mut total = 0;
                for id in ids {
                    total += conn.execute("DELETE FROM shares WHERE id = ?1", [id])?;
                }
                total
            }
            _ => conn.execute(
                "DELETE FROM shares WHERE revoked = 1 OR (expires_at > 0 AND expires_at < ?1)
                 OR (max_downloads > 0 AND downloads >= max_downloads)",
                [now_secs()],
            )?,
        };
        Ok(changed)
    })
}

pub fn note_visit(state: &AppState, id: &str) {
    let now = now_secs();
    let _ = state.db.call_sync(move |conn| {
        conn.execute(
            "UPDATE shares SET last_access = ?1 WHERE id = ?2",
            rusqlite::params![now, id],
        )?;
        Ok(())
    });
}

/// Count one download against the share's limit, and say whether it
/// was allowed.
///
/// The check and the count are the same statement on purpose. Reading
/// the counter in one request and adding to it in the next lets two
/// downloads started together both pass a limit of one.
pub fn note_download(state: &AppState, id: &str) -> bool {
    let now = now_secs();
    state
        .db
        .call_sync(move |conn| {
            let changed = conn.execute(
                "UPDATE shares
                 SET downloads = downloads + 1, last_access = ?1
                 WHERE id = ?2 AND revoked = 0
                   AND (expires_at = 0 OR expires_at >= ?1)
                   AND (max_downloads = 0 OR downloads < max_downloads)",
                rusqlite::params![now, id],
            )?;
            Ok(changed > 0)
        })
        .unwrap_or(false)
}

pub fn hash_password(password: &str) -> String {
    let salt = random_hex(16);
    let digest = crate::auth::hash_password(password, &salt);
    format!("{salt}${digest}")
}

pub fn check_password(password: &str, stored: &str) -> bool {
    let Some((salt, expected)) = stored.split_once('$') else {
        return false;
    };
    crate::auth::constant_time_eq(
        crate::auth::hash_password(password, salt).as_bytes(),
        expected.as_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_password_round_trip() {
        let stored = hash_password("let me in");
        assert!(check_password("let me in", &stored));
        assert!(!check_password("wrong", &stored));
    }

    #[test]
    fn malformed_hash_is_rejected() {
        assert!(!check_password("x", "not-a-hash"));
    }
}
