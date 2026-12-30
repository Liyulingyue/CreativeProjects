//! The record of what was done, and by whom.
//!
//! The audit log answers a question the other logs cannot: not "what
//! is there" but "what happened".  It is written for the person who
//! has to answer for the netdisk -- who deleted this file, who handed
//! out that key, who changed that rule.
//!
//! Writing to it never fails the thing being written about.  A log
//! that could break the service would be a log nobody could trust.

use crate::error::AppResult;
use crate::models::AuthUser;
use crate::state::AppState;

/// One thing that happened.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AuditEntry {
    pub id: i64,
    /// When it happened, in seconds since the epoch.
    pub at: i64,
    /// Who did it.
    pub actor: String,
    /// What kind of caller it was: a person at a keyboard, or a key.
    pub actor_kind: String,
    /// What was done, in words: "file.deleted".
    pub action: String,
    /// What it was done to: a path, a key id, a setting.
    pub target: String,
    /// Anything else worth remembering about it.
    pub detail: String,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The kind of caller, as it is written down.
pub fn kind_of(user: &AuthUser) -> &'static str {
    if user.is_key() {
        "key"
    } else {
        "session"
    }
}

/// Write one entry down.
///
/// Best effort: if the log cannot be written, the operation that
/// caused it still stands.  A missing entry is bad; a broken service
/// is worse.
///
/// TODO(未决)：key 写下的记录要不要带上那把 key 的名字。
///
/// 这里记的是**账号**（`actor`）和「这是不是一把 key」（`actor_kind`），
/// 但**不是哪一把**。几把 key 都属于同一个账号的时候，它们在记录里
/// 长得一模一样——一把 agent 干错了事，翻记录看不出是哪一把。
///
/// 记的是快照（名字 + 前缀），不是 id 去查表：key 会被改名、会被吊销，
/// 三个月后翻这条记录还得读得懂。
///
/// 2026-12-30 记下时决定「先不做」。要改的话：加一列 `actor_key`，
/// 在这里是 key 时查一次名字和前缀，审计页面上显示出来。
/// 细节见 `docs/todo.md`。
pub fn record(
    state: &AppState,
    user: &AuthUser,
    action: &str,
    target: &str,
    detail: &str,
) {
    write(
        state,
        &user.username,
        kind_of(user),
        action,
        target,
        detail,
    );
}

/// Write one entry down on behalf of somebody whose identity is
/// known but who is not signed in -- a name that was tried at the door.
pub fn record_as(
    state: &AppState,
    actor: &str,
    actor_kind: &str,
    action: &str,
    target: &str,
    detail: &str,
) {
    write(state, actor, actor_kind, action, target, detail);
}

fn write(
    state: &AppState,
    actor: &str,
    actor_kind: &str,
    action: &str,
    target: &str,
    detail: &str,
) {
    let actor = actor.to_string();
    let actor_kind = actor_kind.to_string();
    let action = action.to_string();
    let target = target.to_string();
    let detail = detail.to_string();
    let result = state.db.call_sync(move |conn| {
        conn.execute(
            "INSERT INTO audit_log (at, actor, actor_kind, action, target, detail)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![now(), actor, actor_kind, action, target, detail],
        )?;
        Ok(())
    });
    if let Err(e) = result {
        // Nothing to do but say so on the console: the operation that
        // was being written about has already happened.
        eprintln!("[audit] 写不进去：{e}");
    }
}

/// The entries, newest first.
///
/// Only an administrator asks for this; the caller checks that.
pub fn list(
    state: &AppState,
    limit: i64,
    actor: Option<&str>,
    action: Option<&str>,
) -> AppResult<Vec<AuditEntry>> {
    let limit = limit.clamp(1, 1000);
    let actor = actor.map(|a| a.trim().to_string());
    let action = action.map(|a| a.trim().to_string());
    state.db.call_sync(move |conn| {
        let mut stmt = conn.prepare(
            "SELECT id, at, actor, actor_kind, action, target, detail
             FROM audit_log
             WHERE (?1 IS NULL OR actor LIKE ?1)
               AND (?2 IS NULL OR action LIKE ?2)
             ORDER BY id DESC LIMIT ?3",
        )?;
        let rows = stmt
            .query_map(
                rusqlite::params![
                    actor.as_deref(),
                    action.as_deref(),
                    limit
                ],
                |row| {
                    Ok(AuditEntry {
                        id: row.get(0)?,
                        at: row.get(1)?,
                        actor: row.get(2)?,
                        actor_kind: row.get(3)?,
                        action: row.get(4)?,
                        target: row.get(5)?,
                        detail: row.get(6)?,
                    })
                },
            )?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    })
}

/// Forget the entries that are older than the given moment.
///
/// The log is a record, and a record that cannot be thrown away is a
/// record that grows forever.  The administrator decides when enough
/// is enough: everything before a day is dropped, and the dropping is
/// itself written down.
pub fn delete_before(state: &AppState, before: i64) -> AppResult<i64> {
    state.db.call_sync(move |conn| {
        let gone = conn.execute("DELETE FROM audit_log WHERE at < ?1", [before])?;
        Ok(gone as i64)
    })
}

/// How many entries there are, for the ones that were dropped.
pub fn count(state: &AppState) -> i64 {
    state
        .db
        .call_sync(|conn| {
            let total: i64 = conn.query_row("SELECT COUNT(*) FROM audit_log", [], |row| row.get(0))?;
            Ok(total)
        })
        .unwrap_or(0)
}
