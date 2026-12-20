use crate::state::AppState;
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::mpsc;
use websearch_core::models::LogRecord;

pub fn spawn_log_writer(state: &AppState, mut receiver: mpsc::UnboundedReceiver<LogRecord>) {
    let db = state.db.clone();
    let retention_days = state.config.log_retention_days;
    let max_rows = state.config.log_max_rows;
    tokio::spawn(async move {
        db.prune_logs(retention_days, max_rows).await;
        let mut batch: Vec<LogRecord> = Vec::new();
        let mut interval = tokio::time::interval(Duration::from_millis(500));
        loop {
            tokio::select! {
                record = receiver.recv() => {
                    match record {
                        Some(record) => {
                            batch.push(record);
                            if batch.len() >= 100 {
                                db.insert_logs(&batch).await;
                                batch.clear();
                            }
                        }
                        None => break,
                    }
                }
                _ = interval.tick() => {
                    if !batch.is_empty() {
                        db.insert_logs(&batch).await;
                        batch.clear();
                    }
                }
            }
        }
        if !batch.is_empty() {
            db.insert_logs(&batch).await;
        }
    });
    let db = state.db.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(3600));
        loop {
            interval.tick().await;
            db.prune_logs(retention_days, max_rows).await;
        }
    });
}

pub fn spawn_backup_task(state: &AppState) {
    let hours = state.config.backup_hours;
    if hours == 0 || !state.db.supports_backup() {
        return;
    }
    let db = state.db.clone();
    let backup_dir: PathBuf = state
        .config
        .database_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("backups");
    let keep = state.config.backup_keep.max(1);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(hours * 3600));
        interval.tick().await;
        loop {
            interval.tick().await;
            let _ = db.backup_to(&backup_dir, keep).await;
        }
    });
}
