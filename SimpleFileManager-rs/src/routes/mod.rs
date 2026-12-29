pub mod ai;
pub mod connect;
pub mod core;

use crate::auth::require_auth;
use crate::state::AppState;
use axum::extract::DefaultBodyLimit;
use axum::middleware;
use axum::routing::{delete, get, patch, post};
use axum::Router;
use std::sync::Arc;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;

pub fn build(state: Arc<AppState>) -> Router {
    let public = Router::new()
        .route("/api/health", get(core::health))
        .route("/api/health/live", get(core::health_live))
        .route("/api/auth/status", get(core::auth_status))
        .route("/api/auth/login", post(core::login))
        .route("/api/auth/verify", get(core::verify))
        .route("/api/auth/logout", post(core::logout))
        .route("/api/thumbnails", get(core::thumbnails))
        .route("/api/share/{id}", get(core::share_info))
        .route("/api/share/{id}/unlock", post(core::share_unlock))
        .route("/api/share/{id}/list", get(core::share_list))
        .route("/api/share/{id}/download", get(core::share_download));

    let protected = Router::new()
        .route("/api/auth/password", post(core::change_password))
        .route("/api/auth/tokens", get(core::api_tokens_list))
        .route("/api/auth/tokens", post(core::api_tokens_create))
        .route("/api/auth/tokens/{id}", delete(core::api_tokens_revoke).patch(core::api_token_rename))
        .route("/api/auth/tokens/{id}/rotate", post(core::api_token_rotate))
        .route("/api/auth/tokens/{id}/secret", get(core::api_token_secret))
        .route("/api/auth/tokens/{id}/hide", post(core::api_token_hide))
        .route("/api/auth/tokens/{id}/acl", get(core::api_token_acl))
        .route("/api/auth/tokens/{id}/acl", post(core::api_token_acl_set))
        .route("/api/auth/tokens/{id}/acl/default", post(core::api_token_acl_default))
        .route(
            "/api/auth/tokens/{id}/acl/permission",
            post(core::api_token_acl_permission),
        )
        .route("/api/auth/tokens/acl/{rule_id}", delete(core::api_token_acl_delete))
        .route("/api/auth/tokens/{id}/scopes", post(core::api_token_scopes))
        .route("/api/auth/acl/global", get(core::api_global_acl))
        .route("/api/auth/acl/global", post(core::api_global_acl_set))
        .route("/api/auth/tokens/{id}/sandbox", post(core::api_token_sandbox))
        .route(
            "/api/auth/tokens/{id}/permanent-delete",
            post(core::api_token_permanent_delete),
        )
        // files
        .route("/api/fs/browse", get(core::fs_browse))
        .route("/api/fs/dir_sizes", get(core::fs_dir_sizes))
        .route("/api/fs/tree", get(core::fs_tree))
        .route("/api/fs/info", get(core::fs_info))
        .route("/api/fs/inspect", get(core::fs_inspect))
        .route("/api/fs/backup_status", get(core::fs_backup_status))
        .route("/api/fs/storage", get(core::fs_storage_status))
        .route("/api/fs/create_folder", post(core::fs_create_folder))
        .route("/api/fs/move", post(core::fs_move))
        .route("/api/fs/copy", post(core::fs_copy))
        .route("/api/fs/delete", post(core::fs_delete))
        .route("/api/fs/batch", post(core::fs_batch))
        // The same resource can also be changed: whole, a range at a
        // time, or at the end.
        .route(
            "/api/fs/content",
            get(core::fs_content)
                .put(core::fs_content_write)
                .patch(core::fs_content_range),
        )
        .route("/api/fs/content/append", post(core::fs_content_append))
        // The pieces a text file is made of.
        .route("/api/fs/units", get(core::fs_units))
        .route(
            "/api/fs/unit",
            get(core::fs_unit)
                .put(core::fs_unit_write)
                .post(core::fs_unit_append),
        )
        .route("/api/fs/preview", get(core::fs_preview))
        .route("/api/fs/download", get(core::fs_download))
        // The same file, but with the header that says "show it".
        .route("/api/fs/inline", get(core::fs_inline))
        // The skill another agent installs to talk to this service.
        // The short path is the one a person says out loud, so it has
        // to work as it stands.
        .route("/api/connect/skill", get(connect::connect_skill))
        .route("/api/connect/skill/list", get(connect::connect_skill_list))
        .route(
            "/api/connect/skill/file/{*path}",
            get(connect::connect_skill_file),
        )
        .route("/api/fs/download-zip", get(core::fs_download_zip))
        .route("/api/fs/stream-token", post(core::fs_stream_token))
        .route("/api/fs/upload", post(core::fs_upload))
        .route("/api/fs/upload/init", post(core::fs_upload_init))
        .route("/api/fs/upload/chunk", post(core::fs_upload_chunk))
        .route("/api/fs/upload/status", get(core::fs_upload_status))
        .route("/api/fs/upload/complete", post(core::fs_upload_complete))
        .route("/api/fs/upload", delete(core::fs_upload_abandon))
        .route("/api/fs/thumbnail", get(core::fs_thumbnail))
        .route("/api/fs/trash", get(core::fs_trash))
        .route(
            "/api/fs/trash/purge-expired",
            post(core::fs_trash_purge_expired),
        )
        .route("/api/fs/trash/log", get(core::fs_trash_log))
        .route("/api/fs/trash/empty", post(core::fs_trash_empty))
        .route("/api/fs/trash/{entry_id}", delete(core::fs_trash_purge))
        .route(
            "/api/fs/trash/{entry_id}/restore",
            post(core::fs_trash_restore),
        )
        .route("/api/fs/versions", get(core::fs_versions))
        .route("/api/fs/versions/{id}", delete(core::fs_version_delete))
        .route(
            "/api/fs/versions/{id}/restore",
            post(core::fs_version_restore),
        )
        .route("/api/fs/duplicates", get(core::fs_duplicates))
        .route("/api/fs/duplicates/scan", post(core::fs_duplicates_scan))
        .route(
            "/api/fs/duplicates/{hash}/clean",
            post(core::fs_duplicates_clean),
        )
        // search
        .route("/api/search/query", get(core::search_query))
        .route("/api/search/hybrid", post(core::search_hybrid))
        // settings
        .route("/api/settings", get(core::settings_get))
        .route("/api/settings", post(core::settings_update))
        .route(
            "/api/settings/services",
            get(core::settings_services).post(core::settings_services_update),
        )
        .route("/api/settings/index_stats", get(core::settings_index_stats))
        .route(
            "/api/settings/index_skipped",
            get(core::settings_index_skipped),
        )
        .route(
            "/api/settings/cold_backup",
            get(core::cold_backup_status).post(core::cold_backup_run),
        )
        .route(
            "/api/settings/cold_backup/stop",
            post(core::cold_backup_stop),
        )
        .route(
            "/api/settings/cold_backup/coverage",
            get(core::cold_backup_coverage),
        )
        .route(
            "/api/settings/index_status",
            get(core::settings_index_stats),
        )
        .route(
            "/api/settings/auto_index_status",
            get(core::settings_auto_index_status),
        )
        .route(
            "/api/settings/auto_index/pause",
            post(core::settings_auto_index_pause),
        )
        .route(
            "/api/settings/auto_index/resume",
            post(core::settings_auto_index_resume),
        )
        .route(
            "/api/settings/auto_index/run",
            post(core::settings_auto_index_run),
        )
        .route(
            "/api/settings/service_health",
            get(core::settings_service_health),
        )
        .route(
            "/api/settings/test_connection",
            post(core::settings_test_connection),
        )
        // users / favorites / shares / uploads
        .route("/api/users/me", get(core::users_me))
        .route("/api/users", get(core::users_list))
        .route("/api/users", post(core::users_create))
        .route("/api/users/{id}", delete(core::users_delete))
        .route("/api/users/{id}/password", post(core::users_set_password))
        .route("/api/users/{id}/disabled", post(core::users_set_disabled))
        .route("/api/users/restrictions", post(core::users_restrict))
        .route(
            "/api/users/restrictions",
            delete(core::users_lift_restriction),
        )
        .route("/api/favorites", get(core::favorites_list))
        .route("/api/favorites", post(core::favorites_add))
        .route("/api/favorites", delete(core::favorites_remove))
        .route("/api/favorites/check", get(core::favorites_check))
        .route("/api/shares", get(core::shares_list))
        .route("/api/shares", post(core::shares_create))
        .route("/api/shares/purge", post(core::shares_purge))
        .route("/api/shares/{id}", delete(core::shares_revoke))
        .route("/api/shares/{id}", patch(core::shares_set_expiry))
        .route(
            "/api/audit",
            get(core::audit_list).delete(core::audit_delete),
        )
        .route("/api/index/missing", get(core::index_missing))
        .route("/api/index/missing", delete(core::index_missing_clear))
        .route("/api/uploads", get(core::uploads_list))
        .route("/api/uploads", delete(core::uploads_clear))
        // ai / providers / chat / rag / images / ocr / plans / digest / organizer / skills
        .route("/api/providers", get(ai::providers_list))
        .route("/api/providers", post(ai::providers_create))
        // Both verbs, because both are in use: a partial update is a
        // PATCH, and the page that edits a provider says so.
        .route(
            "/api/providers/{id}",
            post(ai::providers_update).patch(ai::providers_update),
        )
        .route("/api/providers/{id}", delete(ai::providers_delete))
        .route("/api/providers/{id}/set_main", post(ai::providers_set_main))
        .route(
            "/api/embedding_providers",
            get(ai::embedding_providers_list),
        )
        .route(
            "/api/embedding_providers",
            post(ai::embedding_providers_create),
        )
        .route(
            "/api/embedding_providers/{id}",
            post(ai::embedding_providers_update).patch(ai::embedding_providers_update),
        )
        .route(
            "/api/embedding_providers/{id}",
            delete(ai::embedding_providers_delete),
        )
        .route("/api/chat_history/sessions", get(ai::chat_sessions_list))
        .route("/api/chat_history/sessions", post(ai::chat_sessions_create))
        .route(
            "/api/chat_history/sessions/{id}",
            delete(ai::chat_sessions_delete),
        )
        .route(
            "/api/chat_history/sessions/{id}/title",
            post(ai::chat_sessions_title).put(ai::chat_sessions_title),
        )
        .route("/api/chat_history/messages", post(ai::chat_messages_add))
        .route("/api/agent/tools", get(ai::agent_tools))
        .route("/api/agent/chat", post(ai::agent_chat))
        .route("/api/agent/chat/stream", post(ai::agent_chat_stream))
        .route("/api/agent/chat/abort", post(ai::agent_abort))
        .route("/api/chat", post(ai::chat_query))
        .route("/api/rag/status", get(ai::rag_status))
        .route(
            "/api/rag/files",
            get(ai::rag_indexed_files).delete(ai::rag_delete_file),
        )
        .route("/api/rag/clear", delete(ai::rag_clear))
        .route("/api/rag/query", post(ai::rag_query))
        .route("/api/rag/query/stream", post(ai::rag_query_stream))
        .route("/api/images/search", post(ai::images_search))
        .route(
            "/api/images/search/similar",
            post(ai::images_search_similar),
        )
        .route("/api/images/index/status", get(ai::images_status))
        .route("/api/images/index/start", post(ai::images_start))
        .route("/api/images/index/pause", post(ai::images_pause))
        .route("/api/images/index/resume", post(ai::images_resume))
        .route("/api/ocr/status", get(ai::ocr_status))
        .route("/api/ocr/document", get(ai::ocr_document))
        .route("/api/ocr/start", post(ai::ocr_start))
        .route("/api/ocr/recognise", post(ai::ocr_recognise))
        .route("/api/ocr/pause", post(ai::ocr_pause))
        .route("/api/ocr/resume", post(ai::ocr_resume))
        .route("/api/ocr/stop", post(ai::ocr_stop))
        .route("/api/digest/generate", post(ai::digest_generate))
        .route("/api/digest/latest", get(ai::digest_latest))
        .route("/api/digest/list", get(ai::digest_list))
        .route("/api/digest/{date}", get(ai::digest_get))
        .route("/api/organizer/snapshot", post(ai::organizer_snapshot))
        .route("/api/organizer/latest", get(ai::organizer_latest))
        .route("/api/organizer/snapshots", get(ai::organizer_list))
        .route("/api/organizer/compare", get(ai::organizer_compare))
        .route("/api/organizer/cleanup", delete(ai::organizer_cleanup))
        .route("/api/plans", get(ai::plans_list))
        .route("/api/plans", post(ai::plans_create))
        .route("/api/plans/{id}", get(ai::plans_get))
        .route("/api/plans/{id}", delete(ai::plans_delete))
        .route("/api/plans/{id}/log", get(ai::plans_log))
        .route("/api/plans/{id}/approve", post(ai::plans_approve))
        .route("/api/plans/{id}/reject", post(ai::plans_reject))
        .route("/api/plans/{id}/execute", post(ai::plans_execute))
        .route("/api/skills", get(ai::skills_list).post(ai::skills_add))
        .route("/api/skills/import/zip", post(ai::skills_import_zip))
        .route("/api/skills/import/files", post(ai::skills_import_files))
        .route(
            "/api/skills/{id}/files",
            get(ai::skills_files_list).post(ai::skills_files_upload),
        )
        .route(
            "/api/skills/{id}/files/{*path}",
            get(ai::skills_file_get)
                .put(ai::skills_file_put)
                .delete(ai::skills_file_delete),
        )
        .route(
            "/api/skills/{id}/download/{*path}",
            get(ai::skills_file_download),
        )
        .route("/api/skills/master", patch(ai::skills_master))
        .route(
            "/api/skills/{id}",
            patch(ai::skills_update).delete(ai::skills_delete),
        )
        .route("/api/skills/{id}/toggle", patch(ai::skills_toggle))
        .route(
            "/api/skills/tools/{name}/toggle",
            patch(ai::skills_tool_toggle),
        )
        .route(
            "/api/skills/tools/{name}/executable",
            patch(ai::skills_tool_executable),
        )
        .route("/api/skills/tools/all", patch(ai::skills_tools_all))
        .layer(middleware::from_fn_with_state(state.clone(), require_auth));

    Router::new()
        .merge(public)
        .merge(protected)
        .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .fallback(crate::static_assets::handler)
        .with_state(state)
}
