use crate::util::DiskInfo;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
pub struct FileNode {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: String,
    pub created: String,
    pub extension: String,
    pub mime_type: String,
}

/// The size of one directory in a listing.
///
/// The listing itself comes back without the sizes of the
/// directories -- finding them means walking the tree -- and the page
/// asks for them afterwards.
#[derive(Debug, Clone, Serialize)]
pub struct DirSize {
    pub path: String,
    pub size: u64,
}

/// What the index knows about one path.
#[derive(Debug, Clone, Serialize)]
pub struct IndexInspection {
    /// Whether the indexer will read this path at all.
    pub will_index: bool,
    /// The rule that keeps it out of the index, if one does.
    pub excluded_by: Option<String>,
    /// Whether the file's own type is one the indexer reads.
    pub supported_type: bool,
    /// Whether it is in the index right now.
    pub indexed: bool,
    /// How many files under it are in the index.
    pub indexed_files: u64,
}

/// What one key may do at a path.
#[derive(Debug, Clone, Serialize)]
pub struct KeyAccess {
    pub id: String,
    pub name: String,
    pub prefix: String,
    /// The account the key was handed out by.
    pub owner: String,
    /// none, read or write.
    pub mode: String,
    /// Which rule decided it: own_rule, global_rule, account_rule or
    /// default.
    pub source: String,
    /// The path of the rule, when a rule decided it.
    pub rule: Option<String>,
}

/// What one account may do at a path.
#[derive(Debug, Clone, Serialize)]
pub struct UserAccess {
    pub id: String,
    pub username: String,
    pub role: String,
    /// none, read or write.
    pub mode: String,
    /// Which rule decided it.
    pub source: String,
    /// The path of the rule, when a rule decided it.
    pub rule: Option<String>,
}

/// Who may do what at a path.
#[derive(Debug, Clone, Serialize)]
pub struct PathAccess {
    /// What the person asking may do here.
    pub your_mode: String,
    /// Which rule decided that.
    pub your_source: String,
    /// The path of the rule, when a rule decided it.
    pub your_rule: Option<String>,
    /// The keys, and what each of them would see here.
    ///
    /// Empty for anybody but the administrator: the keys of the
    /// netdisk are the administrator's business.
    pub keys: Vec<KeyAccess>,
    /// The accounts, and what each of them may do here.
    pub users: Vec<UserAccess>,
}

/// Everything the service knows about one path.
#[derive(Debug, Clone, Serialize)]
pub struct PathInspection {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: String,
    pub created: String,
    pub extension: String,
    pub mime_type: String,
    /// Whether the index will read it, and why not if it will not.
    pub index: IndexInspection,
    /// Who may see it.
    pub access: PathAccess,
}

/// What one cold backup did.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BackupReport {
    /// Files written to the target.
    pub copied: u64,
    /// How many bytes were written.
    pub copied_bytes: u64,
    /// Files that were already the same and were left alone.
    pub skipped: u64,
    /// Files and directories removed from the target.
    pub deleted: u64,
    /// What this run covered: "full", "listed" or "manual".
    #[serde(default)]
    pub scope: String,
    /// How many directories the scope names.
    #[serde(default)]
    pub scope_dirs: u64,
    /// How many things went wrong.
    pub errors: u64,
    /// What went wrong, in words.
    pub message: String,
    /// Whether this run only copied the directories somebody picked.
    ///
    /// A partial run does not cover the whole netdisk, so it must not
    /// reset the clock of the automatic backup.
    #[serde(default)]
    pub partial: bool,
}

/// What the cold backup holds of one place in the netdisk.
///
/// The cold backup is a mirror: the netdisk is copied to another disk
/// as it is, and what is not in the source any more is removed from
/// the target.  So the state of a folder in the backup is a question
/// of comparing it with its copy over there.
#[derive(Debug, Clone, Default, Serialize)]
pub struct BackupPathStatus {
    /// Whether a cold backup is set up at all.
    pub configured: bool,
    /// Where the copy of this place is.
    pub backup_path: String,
    /// Whether this place is inside what the cold backup copies.
    ///
    /// A folder that the administrator left out of the list is not
    /// missing from the backup -- it was never meant to be there.
    pub in_scope: bool,
    /// What the cold backup covers: "full" or "listed".
    pub scope_kind: String,
    /// The list entries that hold this place.
    pub covered_by: Vec<String>,
    /// The list entries that are inside this place.
    pub contains: Vec<String>,
    /// Whether the copy is there at all.
    pub backed_up: bool,
    /// Whether the copy is the same as what is here now.
    ///
    /// A file is the same when its size and its time match; a folder
    /// is the same when every file under it is.
    pub up_to_date: bool,
    /// Files here that the copy does not have.
    pub missing_in_backup: u64,
    /// Files here that the copy has, but with a different size or time.
    pub changed_since_backup: u64,
    /// Files the copy has that are not here any more.
    pub only_in_backup: u64,
    /// Files that are the same in both.
    pub same: u64,
    /// Whether the comparison was cut short because the folder holds
    /// more files than one answer is allowed to look at.
    pub truncated: bool,
    /// When the last cold backup ran.
    pub last_run_at: Option<String>,
    /// When the last cold backup that worked ran.
    pub last_success_at: Option<String>,
    /// Whether the last one worked.
    pub last_ok: Option<bool>,
    /// What the last one said.
    pub last_message: String,
}

/// How one directory of the cold backup's scope is doing.
#[derive(Debug, Clone, Default, Serialize)]
pub struct BackupDirStatus {
    /// The directory, in the netdisk's own form.
    pub path: String,
    /// Whether the directory is still there.
    pub exists: bool,
    /// Whether the backup has a copy of it.
    pub backed_up: bool,
    /// Whether the copy is the same as what is there now.
    pub up_to_date: bool,
    /// Files here that the copy does not have.
    pub missing_in_backup: u64,
    /// Files here that the copy has, but older.
    pub changed_since_backup: u64,
    /// Files the copy has that are not here any more.
    pub only_in_backup: u64,
    /// Files that are the same in both.
    pub same: u64,
    /// Whether the comparison was cut short.
    pub truncated: bool,
}

/// What the cold backup covers, and how each part of it is doing.
#[derive(Debug, Clone, Default, Serialize)]
pub struct BackupCoverage {
    /// "full" or "listed".
    pub scope_kind: String,
    /// One entry per directory of the scope.
    pub dirs: Vec<BackupDirStatus>,
}

/// The state of the cold backup.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ColdBackupStatus {
    /// Whether a cold backup directory has been set.
    pub configured: bool,
    /// Where the cold backup goes.
    pub target: String,
    /// The directory the deployment allows the cold backup to be in.
    ///
    /// Empty means the deployment does not allow a cold backup at all:
    /// the service may not write anywhere outside the netdisk.
    pub allowed_root: String,
    /// Whether one is running right now.
    pub running: bool,
    /// What it is doing right now.
    pub current: Option<String>,
    /// When the last one ran.
    pub last_run_at: Option<String>,
    /// When the last one that worked ran.
    pub last_success_at: Option<String>,
    /// Whether the last one worked.
    pub last_ok: Option<bool>,
    /// What the last one said.
    pub last_message: String,
    /// What the last one did.
    pub last_report: Option<BackupReport>,
}

#[derive(Debug, Serialize)]
pub struct BrowseResult {
    pub current_path: String,
    pub parent_path: Option<String>,
    pub items: Vec<FileNode>,
    pub total_count: usize,
    pub dirs_count: usize,
    pub files_count: usize,
    pub disk: Option<DiskInfo>,
    pub thumbnail_token: Option<String>,
    pub favorite_paths: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct FileOperation {
    pub success: bool,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl FileOperation {
    pub fn ok(message: impl Into<String>, path: Option<String>) -> Self {
        Self {
            success: true,
            message: message.into(),
            path,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct TreeNode {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<TreeNode>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UserInfo {
    pub id: String,
    pub username: String,
    pub role: String,
    pub disabled: bool,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct AuthUser {
    pub id: String,
    pub username: String,
    pub role: String,
    /// `None` means a normal session token: permissions come from the
    /// account role. `Some` means an API token with explicit scopes.
    pub scopes: Option<Vec<String>>,
    /// The API token this identity came from, if any.
    ///
    /// A key is a delegation of the account, and a delegation can be
    /// narrower than the account it belongs to.  The account may be an
    /// administrator and still not see through this key what the
    /// administrator sees.  A session has no token here: it is the
    /// account itself.
    pub token_id: Option<String>,
    /// What this key sees where no rule says otherwise: "all" or
    /// "none".  Only a key has one.
    pub default_mode: Option<String>,
    /// The most this key may ever do: "read" or "write".
    ///
    /// A key whose ceiling is "read" may never change anything, no
    /// matter what the rules below it say.  Only a key has one.
    pub max_mode: Option<String>,
    /// Whether this key may run commands inside the sandbox.
    ///
    /// Off unless somebody turns it on for that key: the sandbox gives
    /// a command the machine, and handing that out is a decision, not
    /// a default.  Only a key has one.
    pub sandbox: Option<bool>,
}

impl AuthUser {
    pub fn is_admin(&self) -> bool {
        self.role == "admin"
    }

    /// A token with `write` can also read; `admin` can do both. A
    /// session token (`scopes == None`) is not restricted here.
    pub fn has_scope(&self, scope: &str) -> bool {
        match &self.scopes {
            None => true,
            Some(scopes) => scopes.iter().any(|value| {
                value == scope || value == "admin" || (scope == "read" && value == "write")
            }),
        }
    }

    /// Whether this identity is a key rather than a person at a keyboard.
    pub fn is_key(&self) -> bool {
        self.token_id.is_some()
    }

    /// Whether this key may run commands in the sandbox.
    pub fn may_run_commands(&self) -> bool {
        self.sandbox.unwrap_or(false)
    }

    /// Whether this is an administrator at a keyboard.
    ///
    /// A key carries the role of the account it was issued from, so the
    /// role alone does not make it an administrator: a key is a
    /// delegation, and a delegation never gets the administrator's
    /// blanket powers -- not over the files, and not over the keys and
    /// the users either.  Otherwise a key could hand out a key that is
    /// wider than itself, and the whole idea of a narrower key would be
    /// gone.
    pub fn is_admin_session(&self) -> bool {
        self.is_admin() && !self.is_key()
    }

    pub fn anonymous_admin() -> Self {
        Self {
            id: "".into(),
            username: "admin".into(),
            role: "admin".into(),
            scopes: None,
            token_id: None,
            default_mode: None,
            max_mode: None,
            sandbox: None,
        }
    }
}

/// One rule of a key's view: what it may do at this path.
#[derive(Debug, Clone, Serialize)]
pub struct TokenRule {
    pub id: String,
    pub path: String,
    /// "none" (not even visible), "read" or "write".
    pub mode: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ApiTokenInfo {
    pub id: String,
    pub name: String,
    pub prefix: String,
    pub scopes: Vec<String>,
    /// What the key sees where no rule says otherwise: "all" or "none".
    pub default_mode: String,
    /// The most this key may ever do: "read" or "write".
    pub max_mode: String,
    /// How many rules the key has.
    pub rule_count: i64,
    /// Whether this key may run commands in the sandbox.
    pub sandbox: bool,
    /// Whether this key may delete for good instead of moving things
    /// to the trash.
    ///
    /// Off by default: a key is what an agent holds, and an agent
    /// that can skip the trash can empty the netdisk with one call.
    pub allow_permanent_delete: bool,
    /// Whether the plaintext was kept, so the key can be viewed again
    /// instead of only once.  A key signed "shown once" has this
    /// false -- the server only has its hash and cannot show it.
    pub revealable: bool,
    pub created_at: i64,
    pub expires_at: i64,
    pub last_used_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Share {
    pub id: String,
    pub path: String,
    pub is_dir: bool,
    pub size: i64,
    pub name: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub has_password: bool,
    pub max_downloads: i64,
    pub downloads: i64,
    pub last_access: i64,
    pub revoked: bool,
    pub expired: bool,
    pub used_up: bool,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct VersionEntry {
    pub id: i64,
    pub path: String,
    pub size: i64,
    pub created_at: i64,
    pub note: String,
    pub human: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FavoriteEntry {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: i64,
    pub created_at: i64,
}

#[derive(Debug, Serialize)]
pub struct SearchItem {
    #[serde(flatten)]
    pub node: FileNode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SearchResult {
    pub items: Vec<SearchItem>,
    pub total: usize,
    pub query: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub index_interval: u64,
    pub auto_index_enabled: bool,
    /// How many days a deleted file stays in the trash before it is
    /// cleaned up.  Zero means it is never cleaned up on its own: the
    /// trash only empties when somebody empties it by hand.
    pub trash_retention_days: i64,
    pub index_debounce_seconds: u64,
    pub index_active_hours: String,
    pub max_agent_steps: usize,
    pub storage_path: String,
    /// Where the service keeps its own bookkeeping: the databases, the
    /// settings, the thumbnails.  It is separate from the storage root
    /// so that the files can be moved to another disk without taking
    /// the databases with them.
    pub data_path: String,
    pub theme: String,
    pub auto_digest_enabled: bool,
    pub auto_digest_mode: String,
    pub auto_digest_hour: u32,
    pub auto_digest_interval_hours: u32,
    pub ocr_images: bool,
    pub max_context_tokens: usize,
    pub max_output_tokens: usize,
    pub digest_max_tokens: usize,
    pub thinking_enabled: bool,
    /// Whether a key may run commands in the sandbox.
    ///
    /// The sandbox mounts the storage root, and it cannot be narrowed
    /// to one key's view of it, so a key is kept out of it by default.
    /// Turning this on gives every key the whole root, and it says so
    /// here.
    pub key_sandbox_enabled: bool,
    /// Directories under the storage root that are not indexed.
    ///
    /// They stay in the netdisk -- they can be browsed, downloaded and
    /// found by name -- but their contents are not read, chunked and
    /// put into the search index.  A folder of archives or a pile of
    /// large binaries is not worth reading again on every scan.
    pub index_exclude_dirs: Vec<String>,
    /// Where the cold backup goes.
    ///
    /// It has to be a directory on another disk, inside the one the
    /// deployment allows, and outside the netdisk itself.
    pub cold_backup_path: String,
    /// Whether the cold backup runs by itself.
    pub cold_backup_enabled: bool,
    /// How many days between two cold backups.
    ///
    /// Zero means the cold backup only happens when somebody asks
    /// for it.
    pub cold_backup_interval_days: u64,
    /// Whether the cold backup copies the netdisk files.
    ///
    /// The files the users put in, and with them the trash and the
    /// old versions -- those live inside the storage root.
    pub cold_backup_data: bool,
    /// Whether the cold backup copies the service's own bookkeeping.
    ///
    /// The accounts, the settings, the index.  Small, but it is the
    /// part that says what the netdisk is: without it a restored
    /// netdisk has no users.
    pub cold_backup_manager: bool,
    /// The directories the cold backup copies, relative to the storage
    /// root.
    ///
    /// Empty means the whole netdisk.  A list means only these
    /// directories: a hundred gigabytes of films that nobody wants a
    /// second copy of stays out with one entry here.
    pub cold_backup_include_dirs: Vec<String>,
    /// Whether the trash and the old versions come along with them.
    ///
    /// They are the way back from a mistake, so they come by default;
    /// but the trash holds whatever was deleted, which can be a lot.
    pub cold_backup_include_service_dirs: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            index_interval: 300,
            auto_index_enabled: true,
            trash_retention_days: 0,
            index_debounce_seconds: 10,
            index_active_hours: "all".into(),
            max_agent_steps: 8,
            storage_path: "./data".into(),
            data_path: "./data/.simplefilemanager".into(),
            theme: "light".into(),
            auto_digest_enabled: false,
            auto_digest_mode: "scheduled".into(),
            auto_digest_hour: 23,
            auto_digest_interval_hours: 6,
            ocr_images: false,
            max_context_tokens: 32768,
            max_output_tokens: 4096,
            digest_max_tokens: 4096,
            thinking_enabled: false,
            index_exclude_dirs: Vec::new(),
            cold_backup_path: String::new(),
            cold_backup_enabled: false,
            cold_backup_interval_days: 30,
            cold_backup_data: true,
            cold_backup_manager: true,
            cold_backup_include_dirs: Vec::new(),
            cold_backup_include_service_dirs: true,
            key_sandbox_enabled: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IndexStats {
    pub total_files: u64,
    pub total_dirs: u64,
    pub indexed_files: u64,
    pub indexed_dirs: u64,
    pub storage_used: u64,
    pub last_scan_time: Option<String>,
    pub last_index_time: Option<String>,
    pub unsupported_count: u64,
    pub failed_count: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AutoIndexStatus {
    pub enabled: bool,
    pub running: bool,
    pub interval: u64,
    pub debounce_seconds: u64,
    pub last_scan_time: Option<String>,
    pub last_scan_files: u64,
    pub indexed_files: u64,
    pub pending_changes: u64,
    pub pending_vector_files: u64,
    pub yielded_for_interaction: bool,
    pub paused_remaining: i64,
    pub paused_indefinitely: bool,
    pub active_hours: String,
    pub in_active_hours: bool,
    pub watcher: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChatSession {
    pub id: String,
    pub title: String,
    pub session_type: String,
    pub updated_at: i64,
    pub provider_id: Option<String>,
    pub owner: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub messages: Option<Vec<ChatMessage>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChatMessage {
    pub id: String,
    pub session_id: String,
    pub role: String,
    pub content: String,
    pub reasoning: String,
    pub activity: serde_json::Value,
    pub sources: Option<serde_json::Value>,
    pub timestamp: i64,
    pub ttft_ms: i64,
    pub total_ms: i64,
    pub tokens: i64,
    pub tps: f64,
    pub use_fast: bool,
    pub provider_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LlmProvider {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub is_main: bool,
    pub max_tokens: Option<i64>,
    pub reasoning_budget: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct EmbeddingProvider {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub model: String,
    pub dim: String,
    pub api_key: String,
    pub is_index: bool,
    pub is_search: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

fn default_action_status() -> String {
    "pending".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PlanAction {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub action_type: String,
    #[serde(default)]
    pub source_path: Option<String>,
    #[serde(default)]
    pub target_path: Option<String>,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub reason: String,
    #[serde(default = "default_action_status")]
    pub status: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentPlan {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub status: String,
    pub source: String,
    pub actions: Vec<PlanAction>,
    pub owner: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub decided_at: Option<i64>,
    pub executed_at: Option<i64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrashEntry {
    pub id: String,
    /// Who put this in the bin. Entries from before the bin recorded
    /// this have none, and are treated as the administrator's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    pub name: String,
    pub original_path: String,
    pub rel_path: String,
    pub deleted_at: i64,
    pub deleted_at_human: String,
    pub is_dir: bool,
    pub size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incomplete: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_in_days: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrashListing {
    pub entries: Vec<TrashEntry>,
    pub count: usize,
    pub size: u64,
    pub retention_days: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrashLogEntry {
    pub id: i64,
    pub ts: i64,
    pub entry_id: String,
    pub name: String,
    pub rel_path: String,
    pub size: u64,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DuplicateFile {
    pub path: String,
    pub name: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DuplicateGroup {
    pub hash: String,
    pub size: u64,
    pub copies: usize,
    pub wasted: u64,
    pub files: Vec<DuplicateFile>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UploadLogEntry {
    pub id: i64,
    pub at: f64,
    pub user_id: String,
    pub username: String,
    pub path: String,
    pub name: String,
    pub size: i64,
    pub rel_dir: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CurrentUserResponse {
    pub username: String,
    pub role: String,
    pub is_admin: bool,
    pub authenticated: bool,
}
