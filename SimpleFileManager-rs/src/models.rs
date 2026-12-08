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

    pub fn anonymous_admin() -> Self {
        Self {
            id: "".into(),
            username: "admin".into(),
            role: "admin".into(),
            scopes: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ApiTokenInfo {
    pub id: String,
    pub name: String,
    pub prefix: String,
    pub scopes: Vec<String>,
    pub created_at: i64,
    pub expires_at: i64,
    pub last_used_at: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct Restriction {
    pub path: String,
    pub user_id: String,
    pub restriction: String,
    pub created_at: i64,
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
    pub trash_retention_days: i64,
    pub index_debounce_seconds: u64,
    pub index_active_hours: String,
    pub max_agent_steps: usize,
    pub storage_path: String,
    pub theme: String,
    pub auto_digest_enabled: bool,
    pub auto_digest_mode: String,
    pub auto_digest_hour: u32,
    pub auto_digest_interval_hours: u32,
    pub image_index_enabled: bool,
    pub image_index_window: String,
    pub ocr_enabled: bool,
    pub ocr_window: String,
    pub ocr_images: bool,
    pub max_context_tokens: usize,
    pub max_output_tokens: usize,
    pub digest_max_tokens: usize,
    pub thinking_enabled: bool,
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
            theme: "light".into(),
            auto_digest_enabled: false,
            auto_digest_mode: "scheduled".into(),
            auto_digest_hour: 23,
            auto_digest_interval_hours: 6,
            image_index_enabled: false,
            image_index_window: "09:00-09:30".into(),
            ocr_enabled: false,
            ocr_window: "all".into(),
            ocr_images: false,
            max_context_tokens: 32768,
            max_output_tokens: 4096,
            digest_max_tokens: 4096,
            thinking_enabled: false,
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
pub struct IndexStatus {
    pub is_indexing: bool,
    pub progress: f64,
    pub current_path: Option<String>,
    pub total_files: u64,
    pub indexed_files: u64,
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
pub struct PlanLogEntry {
    pub id: String,
    pub action_id: Option<String>,
    pub action_type: String,
    pub source_path: Option<String>,
    pub target_path: Option<String>,
    pub success: bool,
    pub message: Option<String>,
    pub timestamp: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Digest {
    pub date: String,
    pub content: String,
    pub created_at: i64,
    pub files_count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DigestMeta {
    pub date: String,
    pub created_at: i64,
    pub files_count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct OcrStatus {
    pub enabled: bool,
    pub running: bool,
    pub engine_available: bool,
    pub engine_detail: String,
    pub total: i64,
    pub done: i64,
    pub pending: i64,
    pub failed: i64,
    pub pages: i64,
    pub window: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct OcrDocument {
    pub path: String,
    pub status: String,
    pub pages: i64,
    pub chars: i64,
    pub text: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileVersion {
    pub id: i64,
    pub path: String,
    pub size: i64,
    pub created_at: i64,
    pub note: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChatHistoryResponse {
    pub sessions: Vec<ChatSession>,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanLogResponse {
    pub entries: Vec<PlanLogEntry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ShareListing {
    pub shares: Vec<Share>,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrashEntry {
    pub id: String,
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
pub struct DuplicateListing {
    pub groups: Vec<DuplicateGroup>,
    pub count: usize,
    pub wasted: u64,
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
