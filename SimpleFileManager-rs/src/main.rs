mod ai;
mod audit;
mod auth;
mod backup;
mod backupmigrate;
mod config;
mod connect;
mod content;
mod db;
mod doc_extract;
mod duplicates;
mod error;
mod favorites;
mod files;
mod inspect;
mod migrate;
#[cfg(test)]
mod migrate_tests;
mod models;
mod organizer;
mod permissions;
mod rootmigrate;
mod routes;
mod sandbox;
mod search;
mod settings;
mod shares;
mod sizes;
mod state;
mod static_assets;
mod storage;
mod trash;
mod units;
mod upload_log;
mod util;
mod versions;

use std::sync::Arc;
use std::time::Duration;
use tracing_subscriber::EnvFilter;

fn start_background(state: Arc<state::AppState>) {
    // The first scan runs a few seconds after startup, so the service is
    // answering before the disk gets busy.
    {
        let state = state.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let settings = state.settings.get();
            if settings.auto_index_enabled
                && settings::active_hours_contains(
                    &settings.index_active_hours,
                    chrono::Local::now().time(),
                )
            {
                let _ = search::scan_once(&state).await;
            }
        });
    }

    // Periodic scan. The interval is re-read each tick so a settings
    // change takes effect without a restart.
    {
        let state = state.clone();
        tokio::spawn(async move {
            loop {
                let interval = state.settings.get().index_interval.max(30);
                tokio::time::sleep(Duration::from_secs(interval)).await;
                let settings = state.settings.get();
                if !settings.auto_index_enabled
                    || !settings::active_hours_contains(
                        &settings.index_active_hours,
                        chrono::Local::now().time(),
                    )
                    || state.scan.is_paused()
                {
                    continue;
                }
                if state.scan.running.load(std::sync::atomic::Ordering::SeqCst) {
                    continue;
                }
                let _ = search::scan_once(&state).await;
            }
        });
    }

    // Trash retention: once an hour is enough for a day-scale window.
    {
        let state = state.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(3600)).await;
                let days = state.settings.get().trash_retention_days;
                if days > 0 {
                    let _ = trash::purge_expired(&state, days);
                }
            }
        });
    }

    // The cold backup: every few weeks, the netdisk is copied to
    // another disk.  The interval is re-read each tick, so a change
    // takes effect without a restart.
    //
    // A failed run is not waited out for a whole interval: the disk
    // may simply have been unplugged, and the next chance to copy is
    // worth taking.
    {
        let state = state.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(3600)).await;
                let settings = state.settings.get();
                if !settings.cold_backup_enabled {
                    continue;
                }
                if settings.cold_backup_path.trim().is_empty() {
                    continue;
                }
                let record = state.backup.record();
                let now = util::now_secs();
                let interval = settings.cold_backup_interval_days.max(1) as i64 * 86_400;
                if record.last_success_epoch > 0 && now - record.last_success_epoch < interval {
                    continue;
                }
                // Do not try again and again within the same hour.
                if record.last_run_epoch > 0 && now - record.last_run_epoch < 6 * 3600 {
                    continue;
                }
                if let Err(e) = backup::start(state.clone(), None) {
                    tracing::info!("这次没冷备：{e}");
                }
            }
        });
    }

    // Expired session tokens are left behind in the table: one row per
    // login, and nothing ever removes them. They are worth nothing to
    // anybody once they expire, so they go. The same holds for the
    // long-lived API tokens whose validity has run out.
    {
        let state = state.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(3600)).await;
                let now = util::now_secs();
                let _ = state.db.call_sync(|conn| {
                    conn.execute("DELETE FROM tokens WHERE expires < ?1", [now as f64])?;
                    conn.execute(
                        "DELETE FROM api_tokens WHERE expires_at > 0 AND expires_at < ?1",
                        [now],
                    )?;
                    Ok(())
                });
            }
        });
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("failed to install Ctrl+C handler");
    };
    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to install SIGTERM handler")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,tower_http=info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .init();

    // The migration runs before anything is opened, and it is the only
    // command that is not the server.
    let argv: Vec<String> = std::env::args().collect();
    if argv.len() > 1 && argv[1] == "migrate-root" {
        return rootmigrate::run(&argv[2..]);
    }
    // Moving the cold backup to another disk: the page can pick a
    // directory, but it cannot change which disk the service may
    // write to.
    if argv.len() > 1 && argv[1] == "migrate-backup" {
        return backupmigrate::run(&argv[2..]);
    }
    // What the last cold backup did.
    if argv.len() > 1 && argv[1] == "backup-status" {
        return backupmigrate::status(&argv[2..]);
    }

    let cfg = config::Config::load()?;
    tracing::info!(
        "storage root: {} | data: {}",
        cfg.storage_root.display(),
        cfg.data_dir.display()
    );
    let state = state::AppState::new(cfg)?;
    // The device the storage root is on is written down, so that a
    // disk that is unplugged can be told from a netdisk that is
    // empty.  It is only written down when the root is there.
    if storage::status(&state).is_ready() {
        storage::remember_device(&state);
    } else {
        tracing::warn!(
            "存储根不在它该在的盘上：{}",
            state.cfg.storage_root.display()
        );
    }
    start_background(state.clone());

    let app = routes::build(state.clone());
    let listener = tokio::net::TcpListener::bind(&state.cfg.bind).await?;
    tracing::info!(
        "SimpleFileManager-rs listening on http://{}",
        state.cfg.bind
    );
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}
