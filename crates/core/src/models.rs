use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ContentMode {
    #[default]
    None,
    Highlight,
    Full,
}

impl ContentMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "none" | "" => Some(Self::None),
            "highlight" => Some(Self::Highlight),
            "full" => Some(Self::Full),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Highlight => "highlight",
            Self::Full => "full",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentOptions {
    pub mode: ContentMode,
    pub content_chars: usize,
    pub top_k: usize,
}

impl Default for ContentOptions {
    fn default() -> Self {
        Self {
            mode: ContentMode::None,
            content_chars: 0,
            top_k: 0,
        }
    }
}

impl ContentOptions {
    pub fn from_parts(
        mode: ContentMode,
        content_chars: Option<usize>,
        content_top_k: Option<usize>,
    ) -> Self {
        match mode {
            ContentMode::None => Self::default(),
            ContentMode::Highlight => Self {
                mode,
                content_chars: content_chars.unwrap_or(800).clamp(100, 20_000),
                top_k: content_top_k.unwrap_or(5).clamp(1, 10),
            },
            ContentMode::Full => Self {
                mode,
                content_chars: content_chars.unwrap_or(12_000).clamp(500, 50_000),
                top_k: content_top_k.unwrap_or(3).clamp(1, 10),
            },
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub engine: Option<String>,
    #[serde(default)]
    pub engines: Vec<String>,
    pub score: Option<f64>,
    pub published_date: Option<String>,
    #[serde(default)]
    pub query_index: usize,
    #[serde(default)]
    pub rank: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct DroppedCounts {
    #[serde(default)]
    pub outside_time_range: usize,
    #[serde(default)]
    pub unknown_date: usize,
    #[serde(default)]
    pub duplicate: usize,
    #[serde(default)]
    pub unsupported_filter: usize,
    #[serde(default)]
    pub low_relevance: usize,
    #[serde(default)]
    pub adult: usize,
    #[serde(default)]
    pub ad: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Diagnostics {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub explanation: String,
    #[serde(default)]
    pub dropped: DroppedCounts,
    #[serde(default)]
    pub engines_failed: Vec<String>,
    #[serde(default)]
    pub unsupported_filters: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct EngineStat {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub ms: u64,
    #[serde(default)]
    pub returned: usize,
    #[serde(default)]
    pub kept: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct EnginesSummary {
    #[serde(default)]
    pub requested: Vec<String>,
    #[serde(default)]
    pub selected: Vec<String>,
    #[serde(default)]
    pub succeeded: Vec<String>,
    #[serde(default)]
    pub contributed: Vec<String>,
    #[serde(default)]
    pub stats: Vec<EngineStat>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FetchRecord {
    pub url: String,
    pub status: Option<i64>,
    pub elapsed_ms: i64,
    pub proxy_port: Option<String>,
    #[serde(default)]
    pub proxy_route: Option<String>,
    pub error_type: Option<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FetchCacheEntry {
    pub url: String,
    pub status: i64,
    pub content_type: String,
    pub title: String,
    pub markdown: String,
    pub method: String,
    pub proxy: Option<String>,
    pub fetched_at: String,
    pub expires_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CacheEntryRow {
    pub cache_key: String,
    pub query: String,
    pub filters: Value,
    pub payload: Value,
    pub cached_at: String,
    pub expires_at: String,
    pub pinned: bool,
    pub ttl_seconds: Option<i64>,
    pub exact_hits: i64,
    pub similar_hits: i64,
    pub last_hit_at: Option<String>,
    pub last_hit_type: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CacheEntry {
    pub cache_key: String,
    pub query: String,
    pub category: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engines: Option<Vec<String>>,
    pub language: Option<String>,
    pub time_range: Option<String>,
    pub page: i64,
    pub result_count: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub results: Option<Vec<SearchResult>>,
    pub cached_at: String,
    pub expires_at: String,
    pub expired: bool,
    pub pinned: bool,
    pub exact_hits: i64,
    pub similar_hits: i64,
    pub last_hit_at: Option<String>,
    pub last_hit_type: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HitEvent {
    pub at: String,
    #[serde(rename = "type")]
    pub hit_type: String,
    pub similarity_score: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CacheDetail {
    #[serde(flatten)]
    pub entry: CacheEntry,
    pub filters: Value,
    pub ttl_remaining_seconds: Option<i64>,
    pub ttl_seconds: Option<i64>,
    pub hit_history: Vec<HitEvent>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct DailyPoint {
    pub day: String,
    pub exact: i64,
    pub similar: i64,
    pub misses: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TtlBucket {
    pub key: String,
    pub label: String,
    pub count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HotHit {
    pub cache_key: String,
    pub query: String,
    pub exact_hits: i64,
    pub similar_hits: i64,
    pub total_hits: i64,
    pub result_count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExpiringEntry {
    pub cache_key: String,
    pub query: String,
    pub expires_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MissReason {
    pub reason: String,
    pub count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MissDimension {
    pub dimension: String,
    pub count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EngineHealthItem {
    pub engine: String,
    pub calls: i64,
    pub successes: i64,
    pub failures: i64,
    pub blocked: i64,
    pub success_rate: f64,
    pub avg_ms: i64,
    pub last_error: Option<String>,
    pub last_seen: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProxyHealthItem {
    pub proxy: String,
    pub kind: String,
    pub calls: i64,
    pub successes: i64,
    pub failures: i64,
    pub success_rate: f64,
    pub avg_ms: i64,
    pub last_error: Option<String>,
    pub last_seen: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OverviewData {
    pub entries: Vec<CacheEntry>,
    pub total: i64,
    pub matched: i64,
    pub fresh: i64,
    pub expired: i64,
    pub exact_hits: i64,
    pub similar_hits: i64,
    pub total_hits: i64,
    pub total_lookups_14d: i64,
    pub hit_rate_14d: f64,
    pub daily: Vec<DailyPoint>,
    pub hot_hits: Vec<HotHit>,
    pub expiring_soon: Vec<ExpiringEntry>,
    pub miss_reasons: Vec<MissReason>,
    pub miss_dimensions: Vec<MissDimension>,
    pub database_bytes: i64,
    pub ttl_buckets: Vec<TtlBucket>,
    pub expiring_24h_count: i64,
    pub last_cleanup_at: Option<String>,
    pub last_cleanup_count: i64,
    pub last_cleanup_trigger: Option<String>,
    pub cleanup_grace_hours: u64,
    pub saved_requests: i64,
    pub avg_upstream_ms: f64,
    pub upstream_calls_sampled: i64,
    pub estimated_saved_ms: i64,
    pub stale_hits_14d: i64,
    pub proxy_health: Vec<ProxyHealthItem>,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LogRecord {
    pub timestamp: String,
    pub level: String,
    pub logger: String,
    pub message: String,
    pub event: Option<String>,
    #[serde(flatten)]
    pub fields: serde_json::Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LogsResponse {
    pub items: Vec<LogRecord>,
    pub total_loaded: i64,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TestFetchResponse {
    pub url: String,
    pub status: Option<i64>,
    pub title: String,
    pub markdown: String,
    pub method: String,
    pub proxy_port: Option<String>,
    pub elapsed_ms: i64,
    pub cache_status: String,
    pub requires_js: bool,
    pub truncated: bool,
    pub max_chars: usize,
    pub warning: Option<String>,
    pub cached_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_type: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FetchItemResponse {
    pub url: String,
    pub status: String,
    pub http_status: Option<i64>,
    pub title: Option<String>,
    pub markdown: Option<String>,
    pub method: Option<String>,
    pub cache_status: Option<String>,
    pub requires_js: bool,
    pub warning: Option<String>,
    pub cached_at: Option<String>,
    pub content_type: Option<String>,
    pub proxy_port: Option<String>,
    #[serde(default)]
    pub proxy_route: Option<String>,
    pub max_chars: usize,
    pub max_tokens: Option<usize>,
    pub truncated: bool,
    pub ms: i64,
    pub error_code: Option<String>,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BatchFetchResponse {
    pub results: Vec<FetchItemResponse>,
    pub batch_total_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EngineInfo {
    pub name: String,
    pub enabled: bool,
    pub categories: Vec<String>,
    pub shortcut: String,
    pub overridden: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ApplyState {
    pub status: String,
    pub updated_at: Option<String>,
    pub error: Option<String>,
}
