mod commands;
mod downloader;
mod engine;
mod models_manifest;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(engine::AppState::default())
        .invoke_handler(tauri::generate_handler![
            commands::list_curated_models,
            commands::list_remote_files,
            commands::download_model,
            commands::list_local_models,
            commands::delete_model,
            commands::load_model,
            commands::unload_model,
            commands::model_state,
            commands::stop_generation,
            commands::chat,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
