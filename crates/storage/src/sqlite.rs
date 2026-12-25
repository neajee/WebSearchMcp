use crate::store::{StorageResult, Store};
use async_trait::async_trait;
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use websearch_core::models::*;
use websearch_core::url_utils::normalize_url;

pub struct SqliteStore {
    path: PathBuf,
    connection: Mutex<Connection>,
}

fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn parse_time(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn parse_json(value: &str) -> Value {
    serde_json::from_str(value).unwrap_or(Value::Null)
}

fn row_to_cache_row(row: &Row<'_>) -> rusqlite::Result<CacheEntryRow> {
    Ok(CacheEntryRow {
        cache_key: row.get(0)?,
        query: row.get(1)?,
        filters: parse_json(&row.get::<_, String>(2)?),
        payload: parse_json(&row.get::<_, String>(3)?),
        cached_at: row.get(4)?,
        expires_at: row.get(5)?,
        pinned: row.get::<_, i64>(6)? != 0,
        ttl_seconds: row.get(7)?,
        exact_hits: row.get(8)?,
        similar_hits: row.get(9)?,
        last_hit_at: row.get(10)?,
        last_hit_type: row.get(11)?,
    })
}

fn row_to_cache_entry(row: &CacheEntryRow, now: &DateTime<Utc>) -> CacheEntry {
    let filters = &row.filters;
    let results: Vec<SearchResult> = row
        .payload
        .get("results")
        .cloned()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default();
    let category = filters
        .get("categories")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str())
                .collect::<Vec<_>>()
                .join(",")
        })
        .filter(|value| !value.is_empty())
        .or_else(|| {
            filters
                .get("category")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| "general".to_string());
    let engines = filters
        .get("engines")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect::<Vec<_>>()
        });
    let language = filters
        .get("language")
        .and_then(Value::as_str)
        .map(str::to_string);
    let time_range = filters
        .get("time_range")
        .and_then(Value::as_str)
        .map(str::to_string);
    let page = filters.get("pageno").and_then(Value::as_i64).unwrap_or(1);
    let expired = parse_time(&row.expires_at)
        .map(|expires| expires <= *now)
        .unwrap_or(false);
    CacheEntry {
        cache_key: row.cache_key.clone(),
        query: row.query.clone(),
        category,
        engines: engines.filter(|items| !items.is_empty()),
        language,
        time_range,
        page,
        result_count: results.len() as i64,
        results: Some(results),
        cached_at: row.cached_at.clone(),
        expires_at: row.expires_at.clone(),
        expired,
        pinned: row.pinned,
        exact_hits: row.exact_hits,
        similar_hits: row.similar_hits,
        last_hit_at: row.last_hit_at.clone(),
        last_hit_type: row.last_hit_type.clone(),
    }
}

impl SqliteStore {
    pub fn open(path: &Path) -> StorageResult<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let connection = Connection::open(path).map_err(|e| e.to_string())?;
        let store = Self {
            path: path.to_path_buf(),
            connection: Mutex::new(connection),
        };
        store.init()?;
        Ok(store)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.connection.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn init(&self) -> StorageResult<()> {
        self.lock()
            .execute_batch(
                r#"
                PRAGMA journal_mode = WAL;
                PRAGMA synchronous = NORMAL;
                PRAGMA busy_timeout = 5000;
                CREATE TABLE IF NOT EXISTS search_cache (
                    cache_key TEXT PRIMARY KEY,
                    query TEXT NOT NULL,
                    filters TEXT NOT NULL,
                    payload TEXT NOT NULL,
                    cached_at TEXT NOT NULL,
                    expires_at TEXT NOT NULL,
                    pinned INTEGER NOT NULL DEFAULT 0,
                    ttl_seconds INTEGER,
                    exact_hits INTEGER NOT NULL DEFAULT 0,
                    similar_hits INTEGER NOT NULL DEFAULT 0,
                    last_hit_at TEXT,
                    last_hit_type TEXT
                );
                CREATE TABLE IF NOT EXISTS cache_hit_events (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    cache_key TEXT,
                    hit_type TEXT NOT NULL,
                    similarity_score REAL,
                    at TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS cache_miss_events (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    day TEXT NOT NULL,
                    query_hash TEXT NOT NULL,
                    reason TEXT NOT NULL,
                    dimensions TEXT NOT NULL,
                    at TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_cache_hit_at ON cache_hit_events(at);
                CREATE INDEX IF NOT EXISTS idx_cache_miss_at ON cache_miss_events(at);
                CREATE TABLE IF NOT EXISTS fetch_cache (
                    cache_key TEXT PRIMARY KEY,
                    url TEXT NOT NULL,
                    status INTEGER,
                    content_type TEXT,
                    title TEXT,
                    markdown TEXT,
                    method TEXT,
                    proxy TEXT,
                    fetched_at TEXT NOT NULL,
                    expires_at TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS fetch_events (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    url TEXT NOT NULL,
                    status INTEGER,
                    elapsed_ms INTEGER NOT NULL,
                    proxy_port TEXT,
                    proxy_route TEXT,
                    error_type TEXT,
                    created_at TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_fetch_created_at ON fetch_events(created_at);
                CREATE TABLE IF NOT EXISTS engine_health (
                    engine TEXT PRIMARY KEY,
                    calls INTEGER NOT NULL DEFAULT 0,
                    successes INTEGER NOT NULL DEFAULT 0,
                    failures INTEGER NOT NULL DEFAULT 0,
                    blocked INTEGER NOT NULL DEFAULT 0,
                    total_ms INTEGER NOT NULL DEFAULT 0,
                    last_error TEXT,
                    last_seen TEXT
                );
                CREATE TABLE IF NOT EXISTS service_logs (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    timestamp TEXT NOT NULL,
                    level TEXT NOT NULL,
                    logger TEXT NOT NULL,
                    message TEXT NOT NULL,
                    event TEXT,
                    fields TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_service_logs_timestamp ON service_logs(timestamp);
                CREATE TABLE IF NOT EXISTS meta (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL
                );
                "#,
            )
            .map_err(|e| e.to_string())?;
        // Upgrade older SQLite databases created before proxy_route existed.
        let connection = self.lock();
        let _ = connection.execute("ALTER TABLE fetch_events ADD COLUMN proxy_route TEXT", []);
        Ok(())
    }
}

#[async_trait]
impl Store for SqliteStore {
    fn backend_name(&self) -> &'static str {
        "sqlite"
    }

    fn supports_backup(&self) -> bool {
        true
    }

    async fn health_check(&self) -> bool {
        self.lock()
            .query_row("SELECT 1", [], |row| row.get::<_, i64>(0))
            .map(|value| value == 1)
            .unwrap_or(false)
    }

    async fn database_bytes(&self) -> i64 {
        let main = fs::metadata(&self.path)
            .map(|meta| meta.len() as i64)
            .unwrap_or(0);
        let wal = fs::metadata(format!("{}-wal", self.path.display()))
            .map(|meta| meta.len() as i64)
            .unwrap_or(0);
        main + wal
    }

    async fn backup_to(&self, backup_dir: &Path, keep: usize) -> StorageResult<PathBuf> {
        fs::create_dir_all(backup_dir).map_err(|e| e.to_string())?;
        let name = format!("search-{}.sqlite3", Utc::now().format("%Y%m%d-%H%M%S"));
        let target = backup_dir.join(name);
        let escaped = target.to_string_lossy().replace('\'', "''");
        let connection = self.lock();
        connection
            .execute_batch(&format!("VACUUM INTO '{}'", escaped))
            .map_err(|e| e.to_string())?;
        drop(connection);
        let mut files: Vec<_> = fs::read_dir(backup_dir)
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("search-"))
            .collect();
        files.sort_by_key(|entry| entry.file_name());
        if files.len() > keep {
            let remove_count = files.len() - keep;
            for entry in files.into_iter().take(remove_count) {
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(target)
    }

    async fn get_cache(&self, cache_key: &str) -> Option<CacheEntryRow> {
        self.lock()
            .query_row(
                "SELECT cache_key, query, filters, payload, cached_at, expires_at, pinned, ttl_seconds,
                        exact_hits, similar_hits, last_hit_at, last_hit_type
                 FROM search_cache WHERE cache_key = ?1",
                params![cache_key],
                row_to_cache_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    async fn recent_cache_candidates(&self, limit: usize) -> Vec<CacheEntryRow> {
        let connection = self.lock();
        let Ok(mut statement) = connection.prepare(
            "SELECT cache_key, query, filters, payload, cached_at, expires_at, pinned, ttl_seconds,
                    exact_hits, similar_hits, last_hit_at, last_hit_type
             FROM search_cache ORDER BY cached_at DESC LIMIT ?1",
        ) else {
            return Vec::new();
        };
        statement
            .query_map(params![limit as i64], row_to_cache_row)
            .ok()
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    async fn store_cache(&self, row: &CacheEntryRow) -> StorageResult<()> {
        self.lock()
            .execute(
                "INSERT INTO search_cache
                 (cache_key, query, filters, payload, cached_at, expires_at, pinned, ttl_seconds,
                  exact_hits, similar_hits, last_hit_at, last_hit_type)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, 0, NULL, NULL)
                 ON CONFLICT(cache_key) DO UPDATE SET
                   query = excluded.query,
                   filters = excluded.filters,
                   payload = excluded.payload,
                   cached_at = excluded.cached_at,
                   expires_at = excluded.expires_at,
                   ttl_seconds = excluded.ttl_seconds,
                   exact_hits = 0,
                   similar_hits = 0,
                   last_hit_at = NULL,
                   last_hit_type = NULL",
                params![
                    row.cache_key,
                    row.query,
                    serde_json::to_string(&row.filters).unwrap_or_else(|_| "{}".to_string()),
                    serde_json::to_string(&row.payload).unwrap_or_else(|_| "{}".to_string()),
                    row.cached_at,
                    row.expires_at,
                    i64::from(row.pinned),
                    row.ttl_seconds,
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    async fn record_cache_hit(
        &self,
        cache_key: &str,
        hit_type: &str,
        similarity_score: Option<f64>,
    ) -> StorageResult<()> {
        let now = now_iso();
        let connection = self.lock();
        let column = if hit_type == "exact" {
            "exact_hits"
        } else {
            "similar_hits"
        };
        connection
            .execute(
                &format!(
                    "UPDATE search_cache SET {column} = {column} + 1, last_hit_at = ?1, last_hit_type = ?2 WHERE cache_key = ?3"
                ),
                params![now, hit_type, cache_key],
            )
            .map_err(|e| e.to_string())?;
        connection
            .execute(
                "INSERT INTO cache_hit_events (cache_key, hit_type, similarity_score, at) VALUES (?1, ?2, ?3, ?4)",
                params![cache_key, hit_type, similarity_score, now],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    async fn record_cache_miss(
        &self,
        query: &str,
        reason: &str,
        dimensions: &[String],
    ) -> StorageResult<()> {
        use sha2::{Digest, Sha256};
        let now = Utc::now();
        let query_hash = hex::encode(&Sha256::digest(query.as_bytes())[..8]);
        self.lock()
            .execute(
                "INSERT INTO cache_miss_events (day, query_hash, reason, dimensions, at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    now.date_naive().to_string(),
                    query_hash,
                    reason,
                    serde_json::to_string(dimensions).unwrap_or_else(|_| "[]".to_string()),
                    now.to_rfc3339_opts(SecondsFormat::Millis, true)
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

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
    ) -> OverviewData {
        let now = Utc::now();
        let all_rows = self.recent_cache_candidates(10_000).await;
        let total = all_rows.len() as i64;
        let query_lower = query.trim().to_lowercase();
        let mut entries: Vec<CacheEntry> = all_rows
            .iter()
            .map(|row| row_to_cache_entry(row, &now))
            .filter(|entry| {
                if !query_lower.is_empty() && !entry.query.to_lowercase().contains(&query_lower) {
                    return false;
                }
                if (status == "fresh" && entry.expired) || (status == "expired" && !entry.expired) {
                    return false;
                }
                if status == "pinned" && !entry.pinned {
                    return false;
                }
                if !category.is_empty() && entry.category != category {
                    return false;
                }
                if !engine.is_empty()
                    && !entry
                        .engines
                        .as_ref()
                        .map(|items| items.iter().any(|item| item == engine))
                        .unwrap_or(false)
                {
                    return false;
                }
                if !language.is_empty() && entry.language.as_deref() != Some(language) {
                    return false;
                }
                if !time_range.is_empty() && entry.time_range.as_deref() != Some(time_range) {
                    return false;
                }
                if !hit_type.is_empty() && entry.last_hit_type.as_deref() != Some(hit_type) {
                    return false;
                }
                true
            })
            .collect();
        match sort {
            "hits" => entries
                .sort_by_key(|entry| std::cmp::Reverse(entry.exact_hits + entry.similar_hits)),
            "expires" => entries.sort_by(|a, b| a.expires_at.cmp(&b.expires_at)),
            _ => {}
        }
        let matched = entries.len() as i64;
        let fresh = entries.iter().filter(|entry| !entry.expired).count() as i64;
        let expired = entries.iter().filter(|entry| entry.expired).count() as i64;
        let exact_hits: i64 = entries.iter().map(|entry| entry.exact_hits).sum();
        let similar_hits: i64 = entries.iter().map(|entry| entry.similar_hits).sum();
        let page_entries: Vec<CacheEntry> = entries
            .into_iter()
            .skip(offset.max(0) as usize)
            .take(limit.max(0) as usize)
            .collect();

        let day_limit = (now - Duration::days(14)).date_naive().to_string();
        let (
            daily_map,
            total_lookups_14d,
            hits_14d,
            stale_hits_14d,
            miss_reasons,
            dimension_counts,
        ) = {
            let connection = self.lock();
            let mut daily_map: HashMap<String, DailyPoint> = HashMap::new();
            for index in 0..=14 {
                let day = (now - Duration::days(14 - index)).date_naive().to_string();
                daily_map.insert(
                    day.clone(),
                    DailyPoint {
                        day,
                        ..Default::default()
                    },
                );
            }
            let mut total_lookups_14d = 0_i64;
            let mut hits_14d = 0_i64;
            let mut stale_hits_14d = 0_i64;
            if let Ok(mut statement) = connection.prepare(
                "SELECT substr(at, 1, 10) AS day, hit_type, count(*) FROM cache_hit_events WHERE at >= ?1 GROUP BY day, hit_type",
            ) {
                if let Ok(rows) = statement.query_map(params![day_limit], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?))
                }) {
                    for (day, kind, count) in rows.flatten() {
                        let point = daily_map.entry(day.clone()).or_insert_with(|| DailyPoint { day, ..Default::default() });
                        match kind.as_str() {
                            "exact" => {
                                point.exact += count;
                                hits_14d += count;
                            }
                            "stale" => {
                                point.stale = Some(point.stale.unwrap_or(0) + count);
                                hits_14d += count;
                                stale_hits_14d += count;
                            }
                            _ => {
                                point.similar += count;
                                hits_14d += count;
                            }
                        }
                        total_lookups_14d += count;
                    }
                }
            }
            let mut miss_reasons = Vec::new();
            if let Ok(mut statement) = connection.prepare(
                "SELECT reason, count(*) FROM cache_miss_events WHERE at >= ?1 GROUP BY reason ORDER BY count(*) DESC",
            ) {
                if let Ok(rows) = statement.query_map(params![day_limit], |row| {
                    Ok(MissReason { reason: row.get(0)?, count: row.get(1)? })
                }) {
                    miss_reasons = rows.flatten().collect();
                }
            }
            if let Ok(mut statement) = connection
                .prepare("SELECT day, count(*) FROM cache_miss_events WHERE at >= ?1 GROUP BY day")
            {
                if let Ok(rows) = statement.query_map(params![day_limit], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                }) {
                    for (day, count) in rows.flatten() {
                        if let Some(point) = daily_map.get_mut(&day) {
                            point.misses += count;
                            total_lookups_14d += count;
                        }
                    }
                }
            }
            let mut dimension_counts: HashMap<String, i64> = HashMap::new();
            if let Ok(mut statement) =
                connection.prepare("SELECT dimensions FROM cache_miss_events WHERE at >= ?1")
            {
                if let Ok(rows) =
                    statement.query_map(params![day_limit], |row| row.get::<_, String>(0))
                {
                    for text in rows.flatten() {
                        if let Ok(values) = serde_json::from_str::<Vec<String>>(&text) {
                            for value in values {
                                *dimension_counts.entry(value).or_default() += 1;
                            }
                        }
                    }
                }
            }
            (
                daily_map,
                total_lookups_14d,
                hits_14d,
                stale_hits_14d,
                miss_reasons,
                dimension_counts,
            )
        };
        let mut miss_dimensions: Vec<MissDimension> = dimension_counts
            .into_iter()
            .map(|(dimension, count)| MissDimension { dimension, count })
            .collect();
        miss_dimensions.sort_by_key(|item| std::cmp::Reverse(item.count));
        let mut daily: Vec<DailyPoint> = daily_map.into_values().collect();
        daily.sort_by(|a, b| a.day.cmp(&b.day));
        let hit_rate_14d = if total_lookups_14d > 0 {
            100.0 * hits_14d as f64 / total_lookups_14d as f64
        } else {
            0.0
        };
        let mut hot_hits: Vec<HotHit> = all_rows
            .iter()
            .map(|row| {
                let entry = row_to_cache_entry(row, &now);
                HotHit {
                    cache_key: entry.cache_key,
                    query: entry.query,
                    exact_hits: entry.exact_hits,
                    similar_hits: entry.similar_hits,
                    total_hits: entry.exact_hits + entry.similar_hits,
                    result_count: entry.result_count,
                }
            })
            .filter(|item| item.total_hits > 0)
            .collect();
        hot_hits.sort_by_key(|item| std::cmp::Reverse(item.total_hits));
        hot_hits.truncate(10);
        let expiring_soon: Vec<ExpiringEntry> = all_rows
            .iter()
            .filter_map(|row| {
                let expires = parse_time(&row.expires_at)?;
                (expires > now && expires <= now + Duration::hours(24)).then(|| ExpiringEntry {
                    cache_key: row.cache_key.clone(),
                    query: row.query.clone(),
                    expires_at: row.expires_at.clone(),
                })
            })
            .take(10)
            .collect();
        let expiring_24h_count = expiring_soon.len() as i64;
        let mut buckets = [0_i64; 5];
        for row in &all_rows {
            let Some(expires) = parse_time(&row.expires_at) else {
                continue;
            };
            let remaining = expires - now;
            let index = if remaining <= Duration::zero() {
                4
            } else if remaining <= Duration::days(1) {
                0
            } else if remaining <= Duration::days(7) {
                1
            } else if remaining <= Duration::days(31) {
                2
            } else {
                3
            };
            buckets[index] += 1;
        }
        let ttl_buckets = vec![
            TtlBucket {
                key: "day".into(),
                label: "24 小时内".into(),
                count: buckets[0],
            },
            TtlBucket {
                key: "week".into(),
                label: "7 天内".into(),
                count: buckets[1],
            },
            TtlBucket {
                key: "month".into(),
                label: "30 天内".into(),
                count: buckets[2],
            },
            TtlBucket {
                key: "long".into(),
                label: "30 天以上".into(),
                count: buckets[3],
            },
            TtlBucket {
                key: "expired".into(),
                label: "已过期".into(),
                count: buckets[4],
            },
        ];
        OverviewData {
            entries: page_entries,
            total,
            matched,
            fresh,
            expired,
            exact_hits,
            similar_hits,
            total_hits: exact_hits + similar_hits,
            total_lookups_14d,
            hit_rate_14d,
            daily,
            hot_hits,
            expiring_soon,
            miss_reasons,
            miss_dimensions,
            database_bytes: self.database_bytes().await,
            ttl_buckets,
            expiring_24h_count,
            last_cleanup_at: self.get_meta("last_cleanup_at").await,
            last_cleanup_count: self
                .get_meta("last_cleanup_count")
                .await
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(0),
            last_cleanup_trigger: self.get_meta("last_cleanup_trigger").await,
            cleanup_grace_hours: 0,
            saved_requests: exact_hits + similar_hits,
            avg_upstream_ms: 0.0,
            upstream_calls_sampled: 0,
            estimated_saved_ms: 0,
            stale_hits_14d,
            proxy_health: self.proxy_health().await,
            limit,
            offset,
        }
    }

    async fn get_entry(&self, cache_key: &str) -> Option<CacheDetail> {
        let row = self.get_cache(cache_key).await?;
        let now = Utc::now();
        let entry = row_to_cache_entry(&row, &now);
        let ttl_remaining_seconds =
            parse_time(&row.expires_at).map(|expires| (expires - now).num_seconds().max(0));
        let mut history = Vec::new();
        if let Ok(mut statement) = self.lock().prepare(
            "SELECT at, hit_type, similarity_score FROM cache_hit_events WHERE cache_key = ?1 ORDER BY at DESC LIMIT 100",
        ) {
            if let Ok(rows) = statement.query_map(params![cache_key], |row| {
                Ok(HitEvent { at: row.get(0)?, hit_type: row.get(1)?, similarity_score: row.get(2)? })
            }) {
                history = rows.flatten().collect();
            }
        }
        Some(CacheDetail {
            entry,
            filters: row.filters,
            ttl_remaining_seconds,
            ttl_seconds: row.ttl_seconds,
            hit_history: history,
        })
    }

    async fn set_pinned(&self, cache_key: &str, pinned: bool) -> StorageResult<bool> {
        Ok(self
            .lock()
            .execute(
                "UPDATE search_cache SET pinned = ?1 WHERE cache_key = ?2",
                params![i64::from(pinned), cache_key],
            )
            .map_err(|e| e.to_string())?
            > 0)
    }

    async fn set_ttl(&self, cache_key: &str, ttl_seconds: i64) -> StorageResult<bool> {
        let expires = Utc::now() + Duration::seconds(ttl_seconds.max(1));
        Ok(self
            .lock()
            .execute(
                "UPDATE search_cache SET ttl_seconds = ?1, expires_at = ?2 WHERE cache_key = ?3",
                params![
                    ttl_seconds,
                    expires.to_rfc3339_opts(SecondsFormat::Millis, true),
                    cache_key
                ],
            )
            .map_err(|e| e.to_string())?
            > 0)
    }

    async fn delete_entries(&self, keys: &[String]) -> usize {
        let connection = self.lock();
        let mut deleted = 0;
        for key in keys {
            deleted += connection
                .execute(
                    "DELETE FROM search_cache WHERE cache_key = ?1",
                    params![key],
                )
                .unwrap_or(0);
        }
        deleted
    }

    async fn clear_expired(&self) -> usize {
        self.lock()
            .execute(
                "DELETE FROM search_cache WHERE pinned = 0 AND expires_at < ?1",
                params![now_iso()],
            )
            .unwrap_or(0)
    }

    async fn clear_all(&self) -> usize {
        self.lock()
            .execute("DELETE FROM search_cache", [])
            .unwrap_or(0)
    }

    async fn export_entries(&self) -> Vec<Value> {
        let now = Utc::now();
        self.recent_cache_candidates(10_000)
            .await
            .into_iter()
            .map(|row| {
                let entry = row_to_cache_entry(&row, &now);
                json!({
                    "cache_key": entry.cache_key,
                    "query": entry.query,
                    "payload": row.payload,
                    "filters": row.filters,
                    "cached_at": entry.cached_at,
                    "expires_at": entry.expires_at,
                    "exact_hits": entry.exact_hits,
                    "similar_hits": entry.similar_hits,
                    "last_hit_at": entry.last_hit_at,
                    "last_hit_type": entry.last_hit_type,
                    "pinned": entry.pinned,
                    "ttl_seconds": row.ttl_seconds,
                })
            })
            .collect()
    }

    async fn get_fetch_cache(&self, url: &str) -> Option<FetchCacheEntry> {
        let key = normalize_url(url);
        if key.is_empty() {
            return None;
        }
        self.lock()
            .query_row(
                "SELECT url, status, content_type, title, markdown, method, proxy, fetched_at, expires_at
                 FROM fetch_cache WHERE cache_key = ?1 AND expires_at > ?2",
                params![key, now_iso()],
                |row| {
                    Ok(FetchCacheEntry {
                        url: row.get(0)?,
                        status: row.get::<_, Option<i64>>(1)?.unwrap_or(200),
                        content_type: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        title: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                        markdown: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                        method: row.get::<_, Option<String>>(5)?.unwrap_or_else(|| "cache".to_string()),
                        proxy: row.get(6)?,
                        fetched_at: row.get(7)?,
                        expires_at: row.get(8)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    async fn store_fetch_cache(&self, url: &str, entry: &FetchCacheEntry, hours: f64) -> bool {
        if hours <= 0.0 || entry.markdown.is_empty() {
            return false;
        }
        let key = normalize_url(url);
        if key.is_empty() {
            return false;
        }
        let expires_at = (Utc::now() + Duration::seconds((hours * 3600.0) as i64))
            .to_rfc3339_opts(SecondsFormat::Millis, true);
        self.lock()
            .execute(
                "INSERT INTO fetch_cache
                 (cache_key, url, status, content_type, title, markdown, method, proxy, fetched_at, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(cache_key) DO UPDATE SET
                   url = excluded.url, status = excluded.status, content_type = excluded.content_type,
                   title = excluded.title, markdown = excluded.markdown, method = excluded.method,
                   proxy = excluded.proxy, fetched_at = excluded.fetched_at, expires_at = excluded.expires_at",
                params![
                    key, entry.url, entry.status, entry.content_type, entry.title,
                    entry.markdown, entry.method, entry.proxy, entry.fetched_at, expires_at
                ],
            )
            .is_ok()
    }

    async fn record_fetch(
        &self,
        url: &str,
        status: Option<i64>,
        elapsed_ms: i64,
        proxy_port: Option<&str>,
        proxy_route: Option<&str>,
        error_type: Option<&str>,
    ) {
        let _ = self.lock().execute(
            "INSERT INTO fetch_events (url, status, elapsed_ms, proxy_port, proxy_route, error_type, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                url,
                status,
                elapsed_ms,
                proxy_port,
                proxy_route,
                error_type,
                now_iso()
            ],
        );
    }

    async fn list_fetches(
        &self,
        query: &str,
        status: &str,
        limit: i64,
        offset: i64,
    ) -> (i64, Vec<FetchRecord>) {
        let mut clauses: Vec<String> = Vec::new();
        let mut filter_values: Vec<String> = Vec::new();
        if !query.trim().is_empty() {
            filter_values.push(format!("%{}%", query.trim()));
            clauses.push(format!("url LIKE ?{}", filter_values.len()));
        }
        match status {
            "failed" => clauses.push("(error_type IS NOT NULL OR status >= 400)".to_string()),
            "success" => clauses.push("(error_type IS NULL AND status < 400)".to_string()),
            _ => {}
        }
        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        let connection = self.lock();
        let total: i64 = connection
            .query_row(
                &format!("SELECT count(*) FROM fetch_events {where_sql}"),
                rusqlite::params_from_iter(filter_values.iter()),
                |row| row.get(0),
            )
            .unwrap_or(0);
        let mut values: Vec<Box<dyn rusqlite::types::ToSql>> = filter_values
            .into_iter()
            .map(|value| Box::new(value) as Box<dyn rusqlite::types::ToSql>)
            .collect();
        values.push(Box::new(limit.max(0)));
        values.push(Box::new(offset.max(0)));
        let limit_index = values.len() - 1;
        let offset_index = values.len();
        let sql = format!(
            "SELECT url, status, elapsed_ms, proxy_port, proxy_route, error_type, created_at
             FROM fetch_events {where_sql} ORDER BY created_at DESC LIMIT ?{limit_index} OFFSET ?{offset_index}"
        );
        let mut records = Vec::new();
        if let Ok(mut statement) = connection.prepare(&sql) {
            let bound: Vec<&dyn rusqlite::types::ToSql> =
                values.iter().map(|value| value.as_ref()).collect();
            if let Ok(rows) = statement.query_map(bound.as_slice(), |row| {
                Ok(FetchRecord {
                    url: row.get(0)?,
                    status: row.get(1)?,
                    elapsed_ms: row.get(2)?,
                    proxy_port: row.get(3)?,
                    proxy_route: row.get(4)?,
                    error_type: row.get(5)?,
                    created_at: row.get(6)?,
                })
            }) {
                records = rows.flatten().collect();
            }
        }
        (total, records)
    }

    async fn record_engine_call(
        &self,
        engine: &str,
        success: bool,
        elapsed_ms: i64,
        blocked: bool,
        error: Option<&str>,
    ) {
        let _ = self.lock().execute(
            "INSERT INTO engine_health (engine, calls, successes, failures, blocked, total_ms, last_error, last_seen)
             VALUES (?1, 1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(engine) DO UPDATE SET
               calls = calls + 1,
               successes = successes + excluded.successes,
               failures = failures + excluded.failures,
               blocked = blocked + excluded.blocked,
               total_ms = total_ms + excluded.total_ms,
               last_error = COALESCE(excluded.last_error, last_error),
               last_seen = excluded.last_seen",
            params![
                engine, i64::from(success), i64::from(!success), i64::from(blocked),
                elapsed_ms.max(0), error, now_iso()
            ],
        );
    }

    async fn engine_health(&self) -> Vec<EngineHealthItem> {
        let connection = self.lock();
        let Ok(mut statement) = connection.prepare(
            "SELECT engine, calls, successes, failures, blocked, total_ms, last_error, last_seen
             FROM engine_health ORDER BY calls DESC LIMIT 200",
        ) else {
            return Vec::new();
        };
        let rows = statement.query_map([], |row| {
            let calls: i64 = row.get(1)?;
            let successes: i64 = row.get(2)?;
            let failures: i64 = row.get(3)?;
            let blocked: i64 = row.get(4)?;
            let total_ms: i64 = row.get(5)?;
            Ok(EngineHealthItem {
                engine: row.get(0)?,
                calls,
                successes,
                failures,
                blocked,
                success_rate: if calls > 0 {
                    100.0 * successes as f64 / calls as f64
                } else {
                    0.0
                },
                avg_ms: if calls > 0 { total_ms / calls } else { 0 },
                last_error: row.get(6)?,
                last_seen: row.get(7)?,
            })
        });
        rows.ok()
            .map(|iter| iter.flatten().collect())
            .unwrap_or_default()
    }

    async fn proxy_health(&self) -> Vec<ProxyHealthItem> {
        let connection = self.lock();
        let Ok(mut statement) = connection.prepare(
            "SELECT COALESCE(proxy_port, 'direct') AS proxy,
                    count(*) AS calls,
                    sum(CASE WHEN error_type IS NULL AND (status IS NULL OR status < 400) THEN 1 ELSE 0 END) AS successes,
                    sum(CASE WHEN error_type IS NOT NULL OR status >= 400 THEN 1 ELSE 0 END) AS failures,
                    avg(elapsed_ms) AS avg_ms,
                    max(created_at) AS last_seen
             FROM fetch_events GROUP BY COALESCE(proxy_port, 'direct') ORDER BY calls DESC",
        ) else {
            return Vec::new();
        };
        let rows = statement.query_map([], |row| {
            let proxy: String = row.get(0)?;
            let calls: i64 = row.get(1)?;
            let successes: i64 = row.get(2)?;
            let failures: i64 = row.get(3)?;
            Ok(ProxyHealthItem {
                kind: if proxy == "direct" {
                    "direct".to_string()
                } else {
                    "proxy".to_string()
                },
                proxy,
                calls,
                successes,
                failures,
                success_rate: if calls > 0 {
                    100.0 * successes as f64 / calls as f64
                } else {
                    0.0
                },
                avg_ms: row.get::<_, Option<f64>>(4)?.unwrap_or(0.0) as i64,
                last_error: None,
                last_seen: row.get(5)?,
            })
        });
        let mut items: Vec<ProxyHealthItem> = rows
            .ok()
            .map(|iter| iter.flatten().collect())
            .unwrap_or_default();
        for item in &mut items {
            item.last_error = connection
                .query_row(
                    "SELECT error_type FROM fetch_events WHERE COALESCE(proxy_port, 'direct') = ?1 AND error_type IS NOT NULL ORDER BY created_at DESC LIMIT 1",
                    params![item.proxy],
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .ok()
                .flatten();
        }
        items
    }

    async fn insert_logs(&self, records: &[LogRecord]) {
        if records.is_empty() {
            return;
        }
        let mut connection = self.lock();
        let Ok(tx) = connection.transaction() else {
            return;
        };
        for record in records {
            let _ = tx.execute(
                "INSERT INTO service_logs (timestamp, level, logger, message, event, fields) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    record.timestamp, record.level, record.logger, record.message, record.event,
                    serde_json::to_string(&record.fields).unwrap_or_else(|_| "{}".to_string())
                ],
            );
        }
        let _ = tx.commit();
    }

    async fn list_logs(&self, level: &str, query: &str, limit: i64, offset: i64) -> LogsResponse {
        let mut clauses = Vec::new();
        if !level.trim().is_empty() {
            clauses.push("level = ?");
        }
        if !query.trim().is_empty() {
            clauses.push("(message LIKE ? OR logger LIKE ?)");
        }
        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        let connection = self.lock();
        let mut filter_values: Vec<String> = Vec::new();
        if !level.trim().is_empty() {
            filter_values.push(level.to_uppercase());
        }
        if !query.trim().is_empty() {
            let pattern = format!("%{}%", query.trim());
            filter_values.push(pattern.clone());
            filter_values.push(pattern);
        }
        let total: i64 = connection
            .query_row(
                &format!("SELECT count(*) FROM service_logs {where_sql}"),
                rusqlite::params_from_iter(filter_values.iter()),
                |row| row.get(0),
            )
            .unwrap_or(0);
        let mut values: Vec<Box<dyn rusqlite::types::ToSql>> = filter_values
            .into_iter()
            .map(|value| Box::new(value) as Box<dyn rusqlite::types::ToSql>)
            .collect();
        values.push(Box::new(limit.max(0)));
        values.push(Box::new(offset.max(0)));
        let limit_index = values.len() - 1;
        let offset_index = values.len();
        let sql = format!(
            "SELECT timestamp, level, logger, message, event, fields FROM service_logs {where_sql} ORDER BY timestamp DESC LIMIT ?{limit_index} OFFSET ?{offset_index}"
        );
        let mut items = Vec::new();
        if let Ok(mut statement) = connection.prepare(&sql) {
            let bound: Vec<&dyn rusqlite::types::ToSql> =
                values.iter().map(|value| value.as_ref()).collect();
            if let Ok(rows) = statement.query_map(bound.as_slice(), |row| {
                let fields_text: String = row.get(5)?;
                let fields = serde_json::from_str::<serde_json::Map<String, Value>>(&fields_text)
                    .unwrap_or_default();
                Ok(LogRecord {
                    timestamp: row.get(0)?,
                    level: row.get(1)?,
                    logger: row.get(2)?,
                    message: row.get(3)?,
                    event: row.get(4)?,
                    fields,
                })
            }) {
                items = rows.flatten().collect();
            }
        }
        LogsResponse {
            items,
            total_loaded: total,
            limit,
            offset,
        }
    }

    async fn prune_logs(&self, retention_days: u64, max_rows: u64) {
        let connection = self.lock();
        if retention_days > 0 {
            let cutoff = (Utc::now() - Duration::days(retention_days as i64))
                .to_rfc3339_opts(SecondsFormat::Millis, true);
            let _ = connection.execute(
                "DELETE FROM service_logs WHERE timestamp < ?1",
                params![cutoff],
            );
        }
        if max_rows > 0 {
            let _ = connection.execute(
                "DELETE FROM service_logs WHERE id NOT IN (SELECT id FROM service_logs ORDER BY id DESC LIMIT ?1)",
                params![max_rows as i64],
            );
        }
    }

    async fn get_meta(&self, key: &str) -> Option<String> {
        self.lock()
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    async fn set_meta(&self, key: &str, value: &str) {
        let _ = self.lock().execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        );
    }
}
