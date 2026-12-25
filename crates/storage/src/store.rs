use crate::{PostgresStore, SqliteStore};
use async_trait::async_trait;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use websearch_core::models::*;

pub type StorageResult<T> = Result<T, String>;

#[async_trait]
pub trait Store: Send + Sync {
    fn backend_name(&self) -> &'static str;
    fn supports_backup(&self) -> bool;
    async fn health_check(&self) -> bool;
    async fn database_bytes(&self) -> i64;
    async fn backup_to(&self, backup_dir: &Path, keep: usize) -> StorageResult<PathBuf>;

    async fn get_cache(&self, cache_key: &str) -> Option<CacheEntryRow>;
    async fn recent_cache_candidates(&self, limit: usize) -> Vec<CacheEntryRow>;
    async fn store_cache(&self, row: &CacheEntryRow) -> StorageResult<()>;
    async fn record_cache_hit(
        &self,
        cache_key: &str,
        hit_type: &str,
        similarity_score: Option<f64>,
    ) -> StorageResult<()>;
    async fn record_cache_miss(
        &self,
        query: &str,
        reason: &str,
        dimensions: &[String],
    ) -> StorageResult<()>;
    #[allow(clippy::too_many_arguments)]
    async fn list_entries(
        &self,
        query: &str,
        status: &str,
        category: &str,
        engine: &str,
        language: &str,
        time_range: &str,
        hit_type: &str,
        sort: &str,
        limit: i64,
        offset: i64,
    ) -> OverviewData;
    async fn get_entry(&self, cache_key: &str) -> Option<CacheDetail>;
    async fn set_pinned(&self, cache_key: &str, pinned: bool) -> StorageResult<bool>;
    async fn set_ttl(&self, cache_key: &str, ttl_seconds: i64) -> StorageResult<bool>;
    async fn delete_entries(&self, keys: &[String]) -> usize;
    async fn clear_expired(&self) -> usize;
    async fn clear_all(&self) -> usize;
    async fn export_entries(&self) -> Vec<Value>;

    async fn get_fetch_cache(&self, url: &str) -> Option<FetchCacheEntry>;
    async fn store_fetch_cache(&self, url: &str, entry: &FetchCacheEntry, hours: f64) -> bool;
    async fn record_fetch(
        &self,
        url: &str,
        status: Option<i64>,
        elapsed_ms: i64,
        proxy_port: Option<&str>,
        proxy_route: Option<&str>,
        error_type: Option<&str>,
    );
    async fn list_fetches(
        &self,
        query: &str,
        status: &str,
        limit: i64,
        offset: i64,
    ) -> (i64, Vec<FetchRecord>);

    async fn record_engine_call(
        &self,
        engine: &str,
        success: bool,
        elapsed_ms: i64,
        blocked: bool,
        error: Option<&str>,
    );
    async fn engine_health(&self) -> Vec<EngineHealthItem>;
    async fn proxy_health(&self) -> Vec<ProxyHealthItem>;

    async fn insert_logs(&self, records: &[LogRecord]);
    async fn list_logs(&self, level: &str, query: &str, limit: i64, offset: i64) -> LogsResponse;
    async fn prune_logs(&self, retention_days: u64, max_rows: u64);

    async fn get_meta(&self, key: &str) -> Option<String>;
    async fn set_meta(&self, key: &str, value: &str);
}

pub async fn open_store(database_url: &str, sqlite_path: &Path) -> StorageResult<Arc<dyn Store>> {
    if database_url.trim().is_empty() {
        Ok(Arc::new(SqliteStore::open(sqlite_path)?))
    } else {
        Ok(Arc::new(PostgresStore::open(database_url.trim()).await?))
    }
}
