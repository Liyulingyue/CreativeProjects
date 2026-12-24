use crate::error::{AppError, AppResult};
use crate::models::AuthUser;
use crate::state::AppState;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum AccessMode {
    Read,
    Write,
}

/// What a path may be used for.
///
/// The order of the variants is the order of strictness: `None` is
/// stricter than `Read`, and `Read` is stricter than `Write`.  That is
/// what lets two rules be combined by taking the smaller one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Mode {
    /// Not even visible.
    None = 0,
    /// Visible, not writable.
    Read = 1,
    /// Visible and writable.
    Write = 2,
}

impl Mode {
    pub fn parse(value: &str) -> Option<Mode> {
        match value.trim().to_ascii_lowercase().as_str() {
            "none" | "deny" | "hidden" | "no" => Some(Mode::None),
            "read" | "ro" => Some(Mode::Read),
            "write" | "rw" | "all" | "yes" => Some(Mode::Write),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::None => "none",
            Mode::Read => "read",
            Mode::Write => "write",
        }
    }

    /// The stricter of two.
    pub fn strictest(self, other: Mode) -> Mode {
        if other < self {
            other
        } else {
            self
        }
    }
}

/// What one principal may do, and where.
///
/// A principal is either a person at a keyboard (a session) or a key.
/// Both have rules; they differ in where the rules come from and in
/// what the default is.
#[derive(Clone, Debug, Default)]
pub struct View {
    /// The mode where no rule says otherwise.
    pub default_mode: Mode,
    /// The rules of this key, as (path, mode).
    pub rules: Vec<(String, Mode)>,
    /// The rules of every key, as (path, mode).
    ///
    /// A rule of every key is how a folder that no key may see is
    /// written down once instead of once per key.  A key may still
    /// override it by having a rule of its own at the same path.
    pub global: Vec<(String, Mode)>,
    /// The most this key may ever do.
    ///
    /// A key whose ceiling is `Read` may never change anything, no
    /// matter what the rules say.  This is the "密钥权限" of the key:
    /// the permission it has everywhere, and the one that decides
    /// whether a rule may hand out more than that.
    pub ceiling: Option<Mode>,
}

impl Default for Mode {
    fn default() -> Self {
        Mode::Write
    }
}

/// The deepest rule that reaches a path.
///
/// The path of the rule comes along, because the person who asks
/// where a permission comes from wants to be told which rule it was:
/// a rule at `/资料` says something different from the default, and
/// only one of them can be changed by hand.
fn deepest(rules: &[(String, Mode)], relative: &str) -> Option<(usize, Mode, String)> {
    let rel = relative.trim().trim_matches('/');
    let mut best: Option<(usize, Mode, String)> = None;
    for (path, mode) in rules {
        let g = path.trim().trim_matches('/');
        let matches = g.is_empty() || rel == g || rel.starts_with(&format!("{g}/"));
        if !matches {
            continue;
        }
        let depth = g.len();
        if best.as_ref().map(|(d, _, _)| depth >= *d).unwrap_or(true) {
            best = Some((depth, *mode, path.trim().trim_matches('/').to_string()));
        }
    }
    best
}

/// Where a permission comes from.
#[derive(Debug, Clone)]
pub struct Decision {
    /// The permission itself.
    pub mode: Mode,
    /// Which rule decided it.
    pub source: DecisionSource,
}

/// The rule behind a permission.
#[derive(Debug, Clone)]
pub enum DecisionSource {
    /// A rule of this key, at this path.
    OwnRule(String),
    /// The rule that holds for every key, at this path.
    GlobalRule(String),
    /// Where no rule spoke, this key's default applies.
    Default,
    /// A restriction of the account the key was handed out by.
    AccountRule(String),
    /// The ceiling of the key, which said no where a rule said yes.
    Ceiling,
}

impl Decision {
    /// The path of the rule that decided it, if a rule decided it.
    pub fn rule_path(&self) -> Option<&str> {
        match &self.source {
            DecisionSource::OwnRule(path)
            | DecisionSource::GlobalRule(path)
            | DecisionSource::AccountRule(path) => Some(path),
            DecisionSource::Default | DecisionSource::Ceiling => None,
        }
    }
}

impl View {
    /// The mode at a path.
    ///
    /// The deepest path that reaches it wins.  Where a rule of this key
    /// and a rule of every key reach the same depth, the rule of this
    /// key wins: it is the more specific one.
    pub fn mode_at(&self, relative: &str) -> Mode {
        self.decide_at(relative).mode
    }

    /// The mode at a path, and the rule behind it.
    pub fn decide_at(&self, relative: &str) -> Decision {
        let own = deepest(&self.rules, relative);
        let global = deepest(&self.global, relative);
        match (own, global) {
            (Some((own_depth, own_mode, own_path)), Some((global_depth, global_mode, global_path))) => {
                if global_depth > own_depth {
                    Decision {
                        mode: global_mode,
                        source: DecisionSource::GlobalRule(global_path),
                    }
                } else {
                    Decision {
                        mode: own_mode,
                        source: DecisionSource::OwnRule(own_path),
                    }
                }
            }
            (Some((_, mode, path)), None) => Decision {
                mode,
                source: DecisionSource::OwnRule(path),
            },
            (None, Some((_, mode, path))) => Decision {
                mode,
                source: DecisionSource::GlobalRule(path),
            },
            (None, None) => Decision {
                mode: self.default_mode,
                source: DecisionSource::Default,
            },
        }
    }

    /// The default mode, under the ceiling of this key.
    pub fn default_at(&self) -> Mode {
        match self.ceiling {
            Some(ceiling) if ceiling < self.default_mode => ceiling,
            _ => self.default_mode,
        }
    }

    /// The mode at a path, under the ceiling of this key.
    ///
    /// The ceiling is the last word.  A key whose 密钥权限 is "可读"
    /// may not change anything, whatever the rules below it say -- so
    /// the ceiling is applied after the rules have spoken, not
    /// before.
    pub fn decide_capped_at(&self, relative: &str) -> Decision {
        let decision = self.decide_at(relative);
        match self.ceiling {
            Some(ceiling) if ceiling < decision.mode => Decision {
                mode: ceiling,
                source: DecisionSource::Ceiling,
            },
            _ => decision,
        }
    }
}

/// Whether a path is the storage root itself.
pub fn is_the_root(state: &AppState, target: &Path) -> bool {
    let root = state
        .cfg
        .storage_root
        .canonicalize()
        .unwrap_or_else(|_| state.cfg.storage_root.clone());
    let target = target
        .canonicalize()
        .unwrap_or_else(|_| target.to_path_buf());
    root == target
}

/// The path of a target relative to the storage root.
fn relative_to_root(state: &AppState, target: &Path) -> AppResult<String> {
    let root = state
        .cfg
        .storage_root
        .canonicalize()
        .unwrap_or_else(|_| state.cfg.storage_root.clone());
    let canonical = target
        .canonicalize()
        .unwrap_or_else(|_| target.to_path_buf());
    canonical
        .strip_prefix(&root)
        .map(|p| {
            p.components()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .collect::<Vec<_>>()
                .join("/")
        })
        .map_err(|_| AppError::Forbidden("没有访问这个位置的权限".into()))
}

/// What a principal may do, gathered as a list of paths.
///
/// The sandbox is built from this.  A command that runs inside the
/// sandbox sees the machine; this is what says which part of the
/// netdisk it is allowed to see.  Without it the sandbox mounts the
/// whole storage root, and a key that may see one folder would be able
/// to read all of them.
///
/// The list holds the paths the rules speak of, not every path of the
/// netdisk: what no rule mentions is the root's own mode.
#[derive(Debug, Clone, Default)]
pub struct Grants {
    /// The mode of the root itself.
    pub root_mode: Mode,
    /// The paths a rule speaks of, with the mode each one ends in.
    pub paths: Vec<(String, Mode)>,
}

impl Grants {
    /// How deep a path sits in the netdisk.
    pub fn depth(path: &str) -> usize {
        path.trim_matches('/').matches('/').count()
    }

    /// Take a path away, whatever the rules say.
    pub fn hide(&mut self, path: &str) {
        let path = path.trim_matches('/').to_string();
        if path.is_empty() {
            return;
        }
        match self.paths.iter_mut().find(|(p, _)| p == &path) {
            Some(entry) => entry.1 = Mode::None,
            None => self.paths.push((path, Mode::None)),
        }
    }
}

/// The service's own directories inside the storage root.
///
/// They are hidden from every listing of the netdisk -- a name that
/// begins with a dot is not shown -- and the bin in particular holds
/// what other people deleted: a file in there is a file its owner may
/// not be able to read any more.  A command in the sandbox reads the
/// filesystem directly, so these have to be taken away by hand.
pub fn internal_paths(state: &AppState) -> Vec<String> {
    let mut out: Vec<String> = vec![".trash".into(), ".uploads".into(), ".versions".into()];
    if let Ok(entries) = std::fs::read_dir(&state.cfg.storage_root) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') && !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// The paths this principal may do things with.
///
/// The three things are combined the same way they are everywhere
/// else: the strictest wins.
pub fn grants(state: &AppState, user: &AuthUser) -> AppResult<Grants> {
    let account = account_view(state, user)?;
    let key = key_view(state, user)?;

    let mut root_mode = Mode::Write;
    let mut candidates: Vec<String> = Vec::new();
    for view in [account.as_ref(), key.as_ref()].into_iter().flatten() {
        root_mode = root_mode.strictest(view.default_at());
        for (path, _) in view.rules.iter().chain(view.global.iter()) {
            let path = path.trim().trim_matches('/').to_string();
            if !candidates.contains(&path) {
                candidates.push(path);
            }
        }
    }

    let paths = candidates
        .into_iter()
        .map(|path| {
            let mut mode = Mode::Write;
            if let Some(view) = &account {
                mode = mode.strictest(view.mode_at(&path));
            }
            if let Some(view) = &key {
                mode = mode.strictest(view.decide_capped_at(&path).mode);
            }
            (path, mode)
        })
        .collect();

    Ok(Grants { root_mode, paths })
}

/// The restrictions of the account itself.
///
/// They are the floor: whatever a key is given, it cannot be given
/// more than the account it was handed out by.
pub fn account_view(state: &AppState, user: &AuthUser) -> AppResult<Option<View>> {
    let restrictions = state.auth.restrictions_for(&user.id)?;
    if restrictions.is_empty() {
        return Ok(None);
    }
    let rules = restrictions
        .into_iter()
        .filter_map(|(path, restriction)| match restriction.trim() {
            "none" => Some((path, Mode::None)),
            "read" => Some((path, Mode::Read)),
            _ => None,
        })
        .collect::<Vec<_>>();
    if rules.is_empty() {
        return Ok(None);
    }
    Ok(Some(View {
        default_mode: Mode::Write,
        rules,
        global: Vec::new(),
        ceiling: None,
    }))
}

/// The view of the key, if this identity is a key.
pub fn key_view(state: &AppState, user: &AuthUser) -> AppResult<Option<View>> {
    let Some(token_id) = user.token_id.as_deref() else {
        return Ok(None);
    };
    let rules = rules_of(state.auth.token_rules(token_id)?);
    let global = rules_of(state.auth.global_token_rules()?);
    let default_mode = user
        .default_mode
        .as_deref()
        .and_then(Mode::parse)
        .unwrap_or(Mode::Write);
    // The ceiling of the key: what it may do at its best.  It is kept
    // apart from the rules so that a rule cannot hand out more than
    // the key was given.
    let ceiling = match user.max_mode.as_deref() {
        Some("read") => Some(Mode::Read),
        _ => None,
    };
    Ok(Some(View {
        default_mode,
        rules,
        global,
        ceiling,
    }))
}

/// The rules of a set of rows, in the shape the view wants them.
fn rules_of(rows: Vec<crate::models::TokenRule>) -> Vec<(String, Mode)> {
    rows.into_iter()
        .filter_map(|rule| Mode::parse(&rule.mode).map(|mode| (rule.path, mode)))
        .collect()
}

/// What this principal may do at this path.
///
/// Three things are combined, and the strictest wins: the scope of
/// the key, the restrictions of the account, and the rules of the key.
pub fn allowed_mode(state: &AppState, user: &AuthUser, target: &Path) -> AppResult<Mode> {
    let relative = relative_to_root(state, target)?;
    let mut allowed = Mode::Write;
    if let Some(view) = account_view(state, user)? {
        allowed = allowed.strictest(view.mode_at(&relative));
    }
    if let Some(view) = key_view(state, user)? {
        allowed = allowed.strictest(view.decide_capped_at(&relative).mode);
    }
    Ok(allowed)
}

/// What this principal may do at this path, and which rule decided it.
///
/// The account's restrictions and the key's rules are combined the
/// same way as everywhere else -- the strictest wins -- but the
/// decision says which one it was, so that a person looking at a
/// folder can be told where its permission comes from.
pub fn decide_mode(state: &AppState, user: &AuthUser, target: &Path) -> AppResult<Decision> {
    let relative = relative_to_root(state, target)?;
    let mut decision = Decision {
        mode: Mode::Write,
        source: DecisionSource::Default,
    };
    if let Some(view) = account_view(state, user)? {
        let account = view.decide_at(&relative);
        if account.mode < decision.mode {
            decision = Decision {
                mode: account.mode,
                source: DecisionSource::AccountRule(
                    account.rule_path().unwrap_or_default().to_string(),
                ),
            };
        }
    }
    if let Some(view) = key_view(state, user)? {
        let key = view.decide_capped_at(&relative);
        if key.mode < decision.mode {
            decision = key;
        }
    }
    Ok(decision)
}

/// The path of a target relative to the storage root, as the rules
/// write it.
pub fn relative_path(state: &AppState, target: &Path) -> AppResult<String> {
    relative_to_root(state, target)
}

pub fn check_access(
    state: &AppState,
    user: &AuthUser,
    target: &Path,
    mode: AccessMode,
) -> AppResult<()> {
    if !user.has_scope("read") {
        return Err(AppError::Forbidden("这个 token 没有读权限".into()));
    }
    if mode == AccessMode::Write && !user.has_scope("write") {
        return Err(AppError::Forbidden("这个 token 没有写权限".into()));
    }

    // A person at a keyboard who is an administrator sees everything.
    // A key never gets that: a key is a delegation, and a delegation
    // can be narrower than the account it was handed out by.  The
    // administrator who hands out the key still sees everything; that
    // is the point of delegating.
    if user.is_admin_session() {
        return Ok(());
    }

    // The root is the container, and a container is always listable:
    // what a key may see of it is decided by its children.  A key
    // whose default is "nothing" still has to be able to ask what is
    // there -- the answer is the folders it was let in.
    if mode == AccessMode::Read && is_the_root(state, target) {
        return Ok(());
    }

    match allowed_mode(state, user, target)? {
        Mode::None => Err(AppError::Forbidden("没有访问这个位置的权限".into())),
        Mode::Read => {
            if mode == AccessMode::Write {
                Err(AppError::Forbidden("这个位置是只读的".into()))
            } else {
                Ok(())
            }
        }
        Mode::Write => Ok(()),
    }
}

pub fn can_access(state: &AppState, user: &AuthUser, target: &Path, mode: AccessMode) -> bool {
    check_access(state, user, target, mode).is_ok()
}

pub fn visible_children<'a>(
    state: &AppState,
    user: &AuthUser,
    entries: &'a [std::path::PathBuf],
) -> Vec<&'a std::path::PathBuf> {
    if user.is_admin_session() {
        return entries.iter().collect();
    }
    entries
        .iter()
        .filter(|entry| can_access(state, user, entry, AccessMode::Read))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(default_mode: Mode, rules: &[(&str, Mode)]) -> View {
        View {
            default_mode,
            rules: rules
                .iter()
                .map(|(path, mode)| (path.to_string(), *mode))
                .collect(),
            global: Vec::new(),
            ceiling: None,
        }
    }

    fn view_with_global(
        default_mode: Mode,
        rules: &[(&str, Mode)],
        global: &[(&str, Mode)],
    ) -> View {
        View {
            default_mode,
            rules: rules
                .iter()
                .map(|(path, mode)| (path.to_string(), *mode))
                .collect(),
            global: global
                .iter()
                .map(|(path, mode)| (path.to_string(), *mode))
                .collect(),
            ceiling: None,
        }
    }

    #[test]
    fn the_default_is_used_where_no_rule_reaches() {
        let v = view(Mode::Write, &[("a", Mode::None)]);
        assert_eq!(v.mode_at("b/c"), Mode::Write);
        assert_eq!(v.mode_at("a"), Mode::None);
        assert_eq!(v.mode_at("a/b"), Mode::None);
    }

    #[test]
    fn the_deepest_rule_wins() {
        let v = view(Mode::Write, &[("a", Mode::None), ("a/b", Mode::Read)]);
        assert_eq!(v.mode_at("a"), Mode::None);
        assert_eq!(v.mode_at("a/b"), Mode::Read);
        assert_eq!(v.mode_at("a/b/c"), Mode::Read);
    }

    #[test]
    fn a_folder_does_not_match_a_folder_with_the_same_start() {
        let v = view(Mode::Write, &[("doc", Mode::None)]);
        assert_eq!(v.mode_at("doc/a"), Mode::None);
        assert_eq!(v.mode_at("doc-old/a"), Mode::Write);
    }

    #[test]
    fn the_decision_says_which_rule_decided() {
        let v = view(Mode::Write, &[("a", Mode::None)]);
        let decision = v.decide_at("a/b");
        assert_eq!(decision.mode, Mode::None);
        assert_eq!(decision.rule_path(), Some("a"));
        assert!(matches!(decision.source, DecisionSource::OwnRule(_)));

        let v = view_with_global(Mode::Write, &[], &[("g", Mode::Read)]);
        let decision = v.decide_at("g/h");
        assert_eq!(decision.mode, Mode::Read);
        assert!(matches!(decision.source, DecisionSource::GlobalRule(_)));

        let v = view(Mode::None, &[]);
        let decision = v.decide_at("anything");
        assert_eq!(decision.mode, Mode::None);
        assert!(matches!(decision.source, DecisionSource::Default));
        assert_eq!(decision.rule_path(), None);
    }

    #[test]
    fn a_rule_of_the_key_beats_a_rule_of_every_key_at_the_same_depth() {
        let v = view_with_global(Mode::Write, &[("a", Mode::Read)], &[("a", Mode::None)]);
        assert_eq!(v.mode_at("a/b"), Mode::Read);
        let decision = v.decide_at("a/b");
        assert!(matches!(decision.source, DecisionSource::OwnRule(_)));
    }

    #[test]
    fn a_deeper_rule_of_every_key_beats_a_shallower_one_of_the_key() {
        let v = view_with_global(Mode::Write, &[("a", Mode::Read)], &[("a/b", Mode::None)]);
        assert_eq!(v.mode_at("a/b/c"), Mode::None);
        let decision = v.decide_at("a/b/c");
        assert!(matches!(decision.source, DecisionSource::GlobalRule(_)));
    }

    #[test]
    fn a_key_that_sees_nothing_by_default_sees_nothing() {
        let v = view(Mode::None, &[]);
        assert_eq!(v.mode_at("a"), Mode::None);
        assert_eq!(v.mode_at(""), Mode::None);
    }

    #[test]
    fn a_whitelist_key_sees_only_what_it_was_given() {
        let v = view(Mode::None, &[("public", Mode::Read)]);
        assert_eq!(v.mode_at("public/a"), Mode::Read);
        assert_eq!(v.mode_at("private/a"), Mode::None);
    }

    #[test]
    fn the_stricter_of_two_wins() {
        assert_eq!(Mode::None.strictest(Mode::Write), Mode::None);
        assert_eq!(Mode::Read.strictest(Mode::Write), Mode::Read);
        assert_eq!(Mode::Write.strictest(Mode::Read), Mode::Read);
    }

    /// A key whose 密钥权限 is 可读 may never change anything.
    #[test]
    fn a_read_only_key_cannot_write_even_where_a_rule_says_it_may() {
        let v = View {
            ceiling: Some(Mode::Read),
            ..view(Mode::Write, &[("work", Mode::Write)])
        };
        assert_eq!(v.decide_capped_at("work").mode, Mode::Read);
        assert_eq!(v.decide_capped_at("work/a").mode, Mode::Read);
        // The rule still says write; the ceiling is what holds it back.
        assert_eq!(v.decide_at("work").mode, Mode::Write);
    }

    #[test]
    fn a_read_only_key_still_sees_what_it_may_see() {
        let v = View {
            ceiling: Some(Mode::Read),
            ..view(Mode::Write, &[("work", Mode::Write), ("secret", Mode::None)])
        };
        assert_eq!(v.decide_capped_at("work").mode, Mode::Read);
        assert_eq!(v.decide_capped_at("secret").mode, Mode::None);
    }

    #[test]
    fn the_ceiling_holds_the_default_down_too() {
        let v = View {
            ceiling: Some(Mode::Read),
            ..view(Mode::Write, &[])
        };
        assert_eq!(v.default_at(), Mode::Read);
    }

    #[test]
    fn a_key_without_a_ceiling_is_untouched_by_it() {
        let v = view(Mode::Write, &[("work", Mode::Write)]);
        assert_eq!(v.decide_capped_at("work").mode, Mode::Write);
        assert_eq!(v.default_at(), Mode::Write);
    }

    #[test]
    fn a_rule_of_every_key_applies_to_a_key_without_one_of_its_own() {
        let v = view_with_global(Mode::Write, &[], &[("private", Mode::None)]);
        assert_eq!(v.mode_at("private/a"), Mode::None);
        assert_eq!(v.mode_at("other/a"), Mode::Write);
    }

    #[test]
    fn a_key_may_override_a_rule_of_every_key_at_the_same_path() {
        let v = view_with_global(
            Mode::Write,
            &[("private", Mode::Read)],
            &[("private", Mode::None)],
        );
        assert_eq!(v.mode_at("private/a"), Mode::Read);
    }

    #[test]
    fn a_deeper_rule_of_every_key_wins_over_a_shallower_one_of_the_key() {
        let v = view_with_global(
            Mode::Write,
            &[("work", Mode::Read)],
            &[("work/private", Mode::None)],
        );
        assert_eq!(v.mode_at("work/private/a"), Mode::None);
        assert_eq!(v.mode_at("work/other"), Mode::Read);
    }

    /// The grants are what the sandbox is built from: the paths a
    /// rule speaks of, and what each one ends up being.
    #[test]
    fn the_grants_are_the_paths_the_rules_speak_of() {
        let g = Grants {
            root_mode: Mode::Write,
            paths: vec![
                ("private".into(), Mode::None),
                ("work".into(), Mode::Read),
                ("work/open".into(), Mode::Write),
            ],
        };
        assert_eq!(g.paths.len(), 3);
        assert_eq!(
            g.paths
                .iter()
                .find(|(p, _)| p == "private")
                .map(|(_, m)| *m),
            Some(Mode::None)
        );
        assert_eq!(Grants::depth("work/open"), 1);
        assert_eq!(Grants::depth("work"), 0);
    }

    #[test]
    fn a_mode_is_read_from_its_name() {
        assert_eq!(Mode::parse("none"), Some(Mode::None));
        assert_eq!(Mode::parse("read"), Some(Mode::Read));
        assert_eq!(Mode::parse("write"), Some(Mode::Write));
        assert_eq!(Mode::parse("all"), Some(Mode::Write));
        assert_eq!(Mode::parse("nonsense"), None);
    }
}
