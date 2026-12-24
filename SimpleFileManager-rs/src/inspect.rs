//! What the service knows about one path.
//!
//! Somebody looking at a folder in the netdisk often wants to know two
//! things about it: will the index read it, and who else can see it.
//!
//! - **Will the index read it?**  A directory can be kept out of the
//!   index by name (the "不索引的目录" setting), and a file can be a
//!   kind the indexer does not read -- a picture, an archive.  Both
//!   look the same from the outside: the file is there, and searching
//!   for it finds nothing.
//!
//! - **Who else can see it?**  A key is a delegation of an account,
//!   and it may see less than the account, more, or something else
//!   entirely.  The rules that decide it live in three places -- the
//!   rules of the key, the rules that hold for every key, and the
//!   restrictions of the account -- and the strictest of them wins.
//!   Which one won is worth saying out loud: "nobody can see it" and
//!   "nobody can see it because of the rule you wrote last Tuesday"
//!   are different answers, and only one of them tells you where to
//!   look.

use crate::error::AppResult;
use crate::models::{
    IndexInspection, KeyAccess, PathAccess, PathInspection, UserAccess,
};
use crate::permissions::{self, DecisionSource};
use crate::state::AppState;
use std::path::Path;

/// The name of a decision, as the page shows it.
fn source_name(source: &DecisionSource) -> &'static str {
    match source {
        DecisionSource::OwnRule(_) => "own_rule",
        DecisionSource::GlobalRule(_) => "global_rule",
        DecisionSource::AccountRule(_) => "account_rule",
        DecisionSource::Default => "default",
        DecisionSource::Ceiling => "ceiling",
    }
}

/// Everything the service knows about a path.
///
/// The keys and the accounts are the administrator's business: who
/// holds a key is not something an ordinary user gets to know.  So
/// they are only filled in for an administrator at a keyboard.
pub fn inspect(
    state: &AppState,
    user: &crate::models::AuthUser,
    target: &Path,
) -> AppResult<PathInspection> {
    let node = crate::files::file_node_with(state, target, false)?;
    let relative = permissions::relative_path(state, target)?;

    let index = crate::search::index_state(state, target);

    let decision = permissions::decide_mode(state, user, target)?;
    let mut access = PathAccess {
        your_mode: decision.mode.as_str().to_string(),
        your_source: source_name(&decision.source).to_string(),
        your_rule: decision.rule_path().map(|p| p.to_string()),
        keys: Vec::new(),
        users: Vec::new(),
    };

    if user.is_admin_session() {
        access.keys = keys_at(state, &relative)?;
        access.users = users_at(state, &relative)?;
    }

    Ok(PathInspection {
        path: node.path.clone(),
        name: node.name,
        is_dir: node.is_dir,
        size: node.size,
        modified: node.modified,
        created: node.created,
        extension: node.extension,
        mime_type: node.mime_type,
        index: IndexInspection {
            will_index: index.will_index,
            excluded_by: index.excluded_by,
            supported_type: index.supported_type,
            indexed: index.indexed,
            indexed_files: index.indexed_files,
        },
        access,
    })
}

/// What each key may do at this path.
///
/// A key is looked at the way a request with it would be: its own
/// rules, the rules that hold for every key, and the restrictions of
/// the account it was handed out by -- the strictest of them wins.
fn keys_at(state: &AppState, relative: &str) -> AppResult<Vec<KeyAccess>> {
    let mut out = Vec::new();
    for (token, owner_id, owner_name) in state.auth.list_all_api_tokens()? {
        let decision = key_decision(state, &token.id, &owner_id, &relative)?;
        out.push(KeyAccess {
            id: token.id,
            name: token.name,
            prefix: token.prefix,
            owner: owner_name,
            mode: decision.mode.as_str().to_string(),
            source: source_name(&decision.source).to_string(),
            rule: decision.rule_path().map(|p| p.to_string()),
        });
    }
    Ok(out)
}

/// What each account may do at this path.
///
/// An account with no restriction may do everything; one with a
/// restriction may do what the restriction says.
fn users_at(state: &AppState, relative: &str) -> AppResult<Vec<UserAccess>> {
    let mut out = Vec::new();
    for account in state.auth.list_users()? {
        let restrictions = state.auth.restrictions_for(&account.id)?;
        let mut mode = crate::permissions::Mode::Write;
        let mut rule: Option<String> = None;
        for (path, restriction) in restrictions {
            let trimmed = path.trim().trim_matches('/');
            let matches = trimmed.is_empty()
                || relative.trim_matches('/') == trimmed
                || relative
                    .trim_matches('/')
                    .starts_with(&format!("{trimmed}/"));
            if !matches {
                continue;
            }
            let Some(parsed) = crate::permissions::Mode::parse(&restriction) else {
                continue;
            };
            // The deepest rule wins, as everywhere else.
            if rule
                .as_ref()
                .map(|r| trimmed.len() >= r.trim_matches('/').len())
                .unwrap_or(true)
            {
                mode = parsed;
                rule = Some(trimmed.to_string());
            }
        }
        out.push(UserAccess {
            id: account.id,
            username: account.username,
            role: account.role,
            mode: mode.as_str().to_string(),
            source: if rule.is_some() {
                "account_rule"
            } else {
                "default"
            }
            .to_string(),
            rule,
        });
    }
    Ok(out)
}

/// What one key may do at a path, and which rule decided it.
///
/// The three things are combined the way a request with that key would
/// combine them: the rules of the key, the rules that hold for every
/// key, and the restrictions of the account it was handed out by.
fn key_decision(
    state: &AppState,
    token_id: &str,
    owner_id: &str,
    relative: &str,
) -> AppResult<crate::permissions::Decision> {
    let mut decision = crate::permissions::Decision {
        mode: crate::permissions::Mode::Write,
        source: DecisionSource::Default,
    };

    // The account the key belongs to.
    let restrictions = state.auth.restrictions_for(owner_id)?;
    let account_rules: Vec<(String, crate::permissions::Mode)> = restrictions
        .into_iter()
        .filter_map(|(path, restriction)| {
            crate::permissions::Mode::parse(&restriction).map(|mode| (path, mode))
        })
        .collect();
    if !account_rules.is_empty() {
        let view = crate::permissions::View {
            default_mode: crate::permissions::Mode::Write,
            rules: account_rules,
            global: Vec::new(),
            ceiling: None,
        };
        let account = view.decide_at(relative);
        if account.mode < decision.mode {
            decision = crate::permissions::Decision {
                mode: account.mode,
                source: DecisionSource::AccountRule(
                    account.rule_path().unwrap_or_default().to_string(),
                ),
            };
        }
    }

    // The key's own rules, and the rules that hold for every key.
    let own = state.auth.token_rules(token_id)?;
    let global = state.auth.global_token_rules()?;
    // The default of a key is "all" or "none", and "all" is the
    // write mode: a key that is not told otherwise sees everything.
    let default_mode = match state.auth.token_default_mode(token_id)?.as_str() {
        "none" => crate::permissions::Mode::None,
        _ => crate::permissions::Mode::Write,
    };
    let view = crate::permissions::View {
        default_mode,
        rules: own
            .into_iter()
            .filter_map(|rule| {
                crate::permissions::Mode::parse(&rule.mode).map(|mode| (rule.path, mode))
            })
            .collect(),
        global: global
            .into_iter()
            .filter_map(|rule| {
                crate::permissions::Mode::parse(&rule.mode).map(|mode| (rule.path, mode))
            })
            .collect(),
        ceiling: match state.auth.token_max_mode(token_id)?.as_str() {
            "read" => Some(crate::permissions::Mode::Read),
            _ => None,
        },
    };
    let key = view.decide_capped_at(relative);
    if key.mode < decision.mode {
        decision = key;
    }
    Ok(decision)
}

/// Look at a path on behalf of somebody.
pub fn inspect_path(
    state: &AppState,
    user: &crate::models::AuthUser,
    path: &str,
) -> AppResult<PathInspection> {
    let target = crate::util::resolve_under_root(&state.cfg.storage_root, path)?;
    crate::permissions::check_access(state, user, &target, crate::permissions::AccessMode::Read)?;
    inspect(state, user, &target)
}
