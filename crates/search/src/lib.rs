pub mod breaker;
pub mod content;
pub mod engine_meta;
pub mod exa;
pub mod providers;
pub mod quality;
pub mod rustxng;

use chrono::{Duration, NaiveDate, SecondsFormat, Utc};
use engine_meta::{analyze_filters, requested_filters_json, EngineCatalog};
use futures::future::join_all;
use quality::{
    clean_and_rank, dedupe_url_key, filter_blocked_content, filter_by_time_range,
    filter_low_relevance, normalize_published_dates, rerank_by_query_relevance,
};
pub use rustxng::RustXngClient;
use rustxng::RustXngSearch;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::mpsc::UnboundedSender;
use websearch_core::logging::ServiceLogger;
use websearch_core::models::{
    CacheEntryRow, ContentOptions, Diagnostics, DroppedCounts, EngineStat, EnginesSummary,
    SearchResult,
};
use websearch_fetch::FetchService;
use websearch_core::ranking::{jaccard, normalize_query, sequence_similarity, tokens};
use websearch_core::runtime_settings::SettingsStore;
use websearch_core::url_utils::query_key;
use websearch_storage::Store;

pub const PAGE_SIZE: usize = 10;
pub const MAX_CONCURRENT_QUERIES: usize = 5;
pub const MAX_BATCH_QUERIES: usize = MAX_CONCURRENT_QUERIES;
const MAX_RESULTS_WINDOW: usize = 200;
const MAX_MERGED_RESULTS: usize = PAGE_SIZE * 2;
/// Bump when ranking/relevance or engine defaults change so older cached
/// payloads are ignored instead of served with obsolete quality.
const CACHE_QUALITY_VERSION: u64 = 9;

pub type EventSender = UnboundedSender<(String, Value)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SearchMode {
    #[default]
    Search,
    Research,
}

impl SearchMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "search" | "default" => Some(Self::Search),
            "research" | "deep" => Some(Self::Research),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Search => "search",
            Self::Research => "research",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SearchModeOptions {
    pub mode: SearchMode,
    pub research_depth: Option<u8>,
    pub research_max_queries: Option<usize>,
    pub research_max_sources: Option<usize>,
}

impl SearchModeOptions {
    pub fn parse(arguments: &Value) -> Result<Self, String> {
        let mode_text = arguments
            .get("mode")
            .or_else(|| arguments.get("search_mode"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let mode = match mode_text {
            Some(text) => SearchMode::parse(text)
                .ok_or_else(|| "mode must be one of search, research".to_string())?,
            None => SearchMode::Search,
        };
        let research_depth = optional_u8(arguments.get("research_depth"), "research_depth", 1, 3)?;
        let research_max_queries =
            optional_usize(arguments.get("research_max_queries"), "research_max_queries", 1, 10)?;
        let research_max_sources =
            optional_usize(arguments.get("research_max_sources"), "research_max_sources", 1, 50)?;
        Ok(Self {
            mode,
            research_depth,
            research_max_queries,
            research_max_sources,
        })
    }
}

fn optional_u8(value: Option<&Value>, name: &str, min: u64, max: u64) -> Result<Option<u8>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let number = value
        .as_u64()
        .ok_or_else(|| format!("{name} must be an integer between {min} and {max}"))?;
    if number == 0 {
        return Ok(None);
    }
    if !(min..=max).contains(&number) {
        return Err(format!("{name} must be between {min} and {max}"));
    }
    Ok(Some(number as u8))
}

fn optional_usize(value: Option<&Value>, name: &str, min: u64, max: u64) -> Result<Option<usize>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let number = value
        .as_u64()
        .ok_or_else(|| format!("{name} must be an integer between {min} and {max}"))?;
    if number == 0 {
        return Ok(None);
    }
    if !(min..=max).contains(&number) {
        return Err(format!("{name} must be between {min} and {max}"));
    }
    Ok(Some(number as usize))
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct SearchTimings {
    pub cache_ms: u64,
    pub rustxng_ms: u64,
    pub total_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PerQueryResult {
    pub query_index: usize,
    pub query: String,
    pub result_count: usize,
    pub timings: SearchTimings,
    pub diagnostics: Diagnostics,
    pub warnings: Vec<String>,
    pub cache_status: String,
    pub stale: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchResponse {
    pub query: String,
    pub queries: Vec<String>,
    pub requested_filters: Value,
    pub applied_filters: Value,
    pub unsupported_filters: Vec<String>,
    pub per_query: Vec<PerQueryResult>,
    pub results: Vec<SearchResult>,
    pub page_size: usize,
    pub has_more: bool,
    pub total_available: usize,
    pub engines: EnginesSummary,
    pub duplicates: usize,
    pub diagnostics: Diagnostics,
    pub timings: SearchTimings,
    pub cache_status: String,
    pub stale: bool,
    pub from_cache: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub research: Option<Value>,
    pub warnings: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct SearchService {
    pub db: Arc<dyn Store>,
    pub rustxng: RustXngClient,
    pub settings: Arc<SettingsStore>,
    pub logger: ServiceLogger,
    pub fetch: FetchService,
    pub upstream_semaphore: Arc<tokio::sync::Semaphore>,
    pub upstream_spacing: Arc<tokio::sync::Mutex<tokio::time::Instant>>,
    pub search_min_interval_ms: u64,
    pub providers: Vec<providers::SearchProvider>,
}

fn value_string(value: &Option<String>) -> Option<String> {
    value
        .as_ref()
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
}

/// Internal filter document used for cache keys and cache matching. It carries
/// the page number separately from the user-facing requested_filters object.
fn filters_json(
    categories: &Option<Vec<String>>,
    engines: &Option<Vec<String>>,
    pageno: i64,
    time_range: &Option<String>,
    language: &Option<String>,
    safesearch: i64,
    content: ContentOptions,
    mode_options: &SearchModeOptions,
) -> Value {
    let mut value = requested_filters_json(categories, engines, language, time_range, safesearch);
    if let Some(map) = value.as_object_mut() {
        map.insert("pageno".to_string(), json!(pageno.max(1)));
        map.insert(
            "content".to_string(),
            json!(content.mode.as_str()),
        );
        map.insert("content_chars".to_string(), json!(content.content_chars));
        map.insert("content_top_k".to_string(), json!(content.top_k));
        map.insert("mode".to_string(), json!(mode_options.mode.as_str()));
        map.insert(
            "research_depth".to_string(),
            json!(mode_options.research_depth.unwrap_or(0)),
        );
        map.insert(
            "research_max_queries".to_string(),
            json!(mode_options.research_max_queries.unwrap_or(0)),
        );
        map.insert(
            "research_max_sources".to_string(),
            json!(mode_options.research_max_sources.unwrap_or(0)),
        );
    }
    value
}

fn filters_match(row_filters: &Value, filters: &Value) -> bool {
    let categories_match = row_filters
        .get("categories")
        .cloned()
        .unwrap_or_else(|| json!([]))
        == filters
            .get("categories")
            .cloned()
            .unwrap_or_else(|| json!([]));
    let engines_match = row_filters
        .get("engines")
        .cloned()
        .unwrap_or_else(|| json!([]))
        == filters.get("engines").cloned().unwrap_or_else(|| json!([]));
    let language_match = row_filters.get("language").and_then(Value::as_str)
        == filters.get("language").and_then(Value::as_str);
    let time_range_match = row_filters.get("time_range").and_then(Value::as_str)
        == filters.get("time_range").and_then(Value::as_str);
    let safesearch_match = row_filters
        .get("safesearch")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        == filters
            .get("safesearch")
            .and_then(Value::as_i64)
            .unwrap_or(0);
    let pageno_match = row_filters
        .get("pageno")
        .and_then(Value::as_i64)
        .unwrap_or(1)
        == filters.get("pageno").and_then(Value::as_i64).unwrap_or(1);
    let content_match = row_filters
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or("none")
        == filters
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or("none");
    let content_chars_match = row_filters
        .get("content_chars")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        == filters
            .get("content_chars")
            .and_then(Value::as_u64)
            .unwrap_or(0);
    let content_top_k_match = row_filters
        .get("content_top_k")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        == filters
            .get("content_top_k")
            .and_then(Value::as_u64)
            .unwrap_or(0);
    let mode_match = row_filters
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("search")
        == filters
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("search");
    let research_match = ["research_depth", "research_max_queries", "research_max_sources"]
        .iter()
        .all(|key| {
            row_filters.get(*key).and_then(Value::as_u64).unwrap_or(0)
                == filters.get(*key).and_then(Value::as_u64).unwrap_or(0)
        });
    categories_match
        && engines_match
        && language_match
        && time_range_match
        && safesearch_match
        && pageno_match
        && content_match
        && content_chars_match
        && content_top_k_match
        && mode_match
        && research_match
}

fn ttl_hours(
    settings: &websearch_core::runtime_settings::RuntimeSettings,
    time_range: &Option<String>,
) -> u64 {
    match value_string(time_range).as_deref() {
        Some("day") => settings.ttl_hours.day,
        Some("week") => settings.ttl_hours.week,
        Some("month") => settings.ttl_hours.month,
        Some("year") => settings.ttl_hours.year,
        _ => settings.ttl_hours.default,
    }
}

fn is_iso_date(value: &str) -> bool {
    NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok()
}

fn cache_payload_current(row: &CacheEntryRow) -> bool {
    let dates_valid = row
        .payload
        .get("results")
        .and_then(Value::as_array)
        .map(|items| {
            items.iter().all(|item| match item.get("published_date") {
                Some(Value::String(value)) => is_iso_date(value),
                Some(Value::Null) | None => true,
                _ => false,
            })
        })
        .unwrap_or(false);
    let per_query_valid = row
        .payload
        .get("per_query")
        .and_then(Value::as_array)
        .map(|items| {
            !items.is_empty()
                && items
                    .iter()
                    .all(|item| item.get("diagnostics").is_some() && item.get("timings").is_some())
        })
        .unwrap_or(false);
    let requested = row.payload.get("requested_filters");
    let requested_valid = requested
        .and_then(|value| value.get("categories"))
        .map(Value::is_array)
        .unwrap_or(false)
        && requested.and_then(|value| value.get("pageno")).is_none();
    dates_valid
        && per_query_valid
        && requested_valid
        && row.payload.get("diagnostics").is_some()
        && row.payload.get("engines").is_some()
        && row.payload.get("duplicates").is_some()
        && row.payload.get("from_cache").is_some()
        && row
            .payload
            .get("applied_filters")
            .and_then(|value| value.get("pageno"))
            .is_some()
        && row
            .payload
            .get("cache_quality_version")
            .and_then(Value::as_u64)
            == Some(CACHE_QUALITY_VERSION)
}

fn result_engine_names(item: &SearchResult) -> Vec<String> {
    let mut names = Vec::new();
    if let Some(engine) = &item.engine {
        let lower = engine.trim().to_lowercase();
        if !lower.is_empty() {
            names.push(lower);
        }
    }
    for engine in &item.engines {
        let lower = engine.trim().to_lowercase();
        if !lower.is_empty() && !names.contains(&lower) {
            names.push(lower);
        }
    }
    names
}

fn count_engines(results: &[SearchResult]) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for item in results {
        for name in result_engine_names(item) {
            *counts.entry(name).or_insert(0) += 1;
        }
    }
    counts
}

fn used_engines_from(results: &[SearchResult]) -> Vec<String> {
    let mut set = BTreeSet::new();
    for item in results {
        for name in result_engine_names(item) {
            set.insert(name);
        }
    }
    set.into_iter().collect()
}

fn reason_status(reason: &str) -> &'static str {
    let lower = reason.to_lowercase();
    if lower.contains("timeout") || lower.contains("timed out") {
        "timeout"
    } else if lower.contains("too many")
        || lower.contains("rate")
        || lower.contains("429")
        || lower.contains("quota")
    {
        "rate_limited"
    } else if lower.contains("rest")
        || lower.contains("suspend")
        || lower.contains("skip")
        || lower.contains("circuit")
    {
        "skipped"
    } else {
        "error"
    }
}

#[allow(clippy::too_many_arguments)]
fn build_engines_summary(
    requested: &[String],
    selected: &[String],
    skipped: &[String],
    unresponsive: &[(String, String)],
    suspended: &[(String, String, u64)],
    raw_counts: &HashMap<String, usize>,
    kept_counts: &HashMap<String, usize>,
    upstream_ms: u64,
) -> EnginesSummary {
    let mut failed: HashMap<String, String> = HashMap::new();
    for (name, reason) in unresponsive {
        failed.insert(name.to_lowercase(), reason.clone());
    }
    let mut suspended_names: HashSet<String> = HashSet::new();
    for (name, _, _) in suspended {
        suspended_names.insert(name.to_lowercase());
    }
    let skipped_names: HashSet<String> = skipped.iter().map(|name| name.to_lowercase()).collect();
    let mut stats = Vec::new();
    let mut succeeded = Vec::new();
    let mut contributed = Vec::new();
    for name in selected {
        let lower = name.to_lowercase();
        let status = if let Some(reason) = failed.get(&lower) {
            reason_status(reason)
        } else if suspended_names.contains(&lower) || skipped_names.contains(&lower) {
            "skipped"
        } else {
            "ok"
        };
        let returned = raw_counts.get(&lower).copied().unwrap_or(0);
        let kept = kept_counts.get(&lower).copied().unwrap_or(0);
        if status == "ok" {
            succeeded.push(name.clone());
        }
        if kept > 0 {
            contributed.push(name.clone());
        }
        stats.push(EngineStat {
            name: name.clone(),
            status: status.to_string(),
            ms: if status == "skipped" { 0 } else { upstream_ms },
            returned,
            kept,
        });
    }
    EnginesSummary {
        requested: requested.to_vec(),
        selected: selected.to_vec(),
        succeeded,
        contributed,
        stats,
    }
}

fn error_engines_summary(
    requested: &[String],
    selected: &[String],
    skipped: &[String],
    status: &str,
    upstream_ms: u64,
) -> EnginesSummary {
    let skipped_names: HashSet<String> = skipped.iter().map(|name| name.to_lowercase()).collect();
    let mut stats = Vec::new();
    for name in selected {
        let lower = name.to_lowercase();
        let item_status = if skipped_names.contains(&lower) {
            "skipped"
        } else {
            status
        };
        stats.push(EngineStat {
            name: name.clone(),
            status: item_status.to_string(),
            ms: if item_status == "skipped" {
                0
            } else {
                upstream_ms
            },
            returned: 0,
            kept: 0,
        });
    }
    EnginesSummary {
        requested: requested.to_vec(),
        selected: selected.to_vec(),
        succeeded: Vec::new(),
        contributed: Vec::new(),
        stats,
    }
}

fn merged_engines(list: &[EnginesSummary]) -> EnginesSummary {
    fn push_unique(target: &mut Vec<String>, values: &[String]) {
        for value in values {
            if !target.iter().any(|item| item.eq_ignore_ascii_case(value)) {
                target.push(value.clone());
            }
        }
    }
    let mut result = EnginesSummary::default();
    let mut stats: HashMap<String, EngineStat> = HashMap::new();
    for summary in list {
        push_unique(&mut result.requested, &summary.requested);
        push_unique(&mut result.selected, &summary.selected);
        push_unique(&mut result.succeeded, &summary.succeeded);
        push_unique(&mut result.contributed, &summary.contributed);
        for stat in &summary.stats {
            let key = stat.name.to_lowercase();
            if let Some(existing) = stats.get_mut(&key) {
                existing.returned += stat.returned;
                existing.kept += stat.kept;
                existing.ms = existing.ms.max(stat.ms);
                if existing.status != "ok" && stat.status == "ok" {
                    existing.status = "ok".to_string();
                } else if existing.status == "ok" && stat.status != "ok" {
                    // keep ok if another query succeeded with this engine
                } else if existing.status == "skipped" && stat.status != "skipped" {
                    existing.status = stat.status.clone();
                }
            } else {
                stats.insert(key, stat.clone());
            }
        }
    }
    let mut names: Vec<String> = stats.keys().cloned().collect();
    names.sort();
    result.stats = names
        .into_iter()
        .filter_map(|name| stats.remove(&name))
        .collect();
    result
}

fn requested_engines_from_filters(requested_filters: &Value) -> Vec<String> {
    requested_filters
        .get("engines")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn engines_failed_from(engines: &EnginesSummary) -> Vec<String> {
    engines
        .stats
        .iter()
        .filter(|stat| matches!(stat.status.as_str(), "timeout" | "error" | "rate_limited"))
        .map(|stat| stat.name.clone())
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn build_single_diagnostics(
    total_available: usize,
    result_count: usize,
    raw_count: usize,
    mut dropped: DroppedCounts,
    unsupported_filters: &[String],
    unsupported_details: &BTreeMap<String, String>,
    engines: &EnginesSummary,
    upstream_error: Option<&str>,
    fatal_message: Option<&str>,
    empty_query: bool,
) -> Diagnostics {
    dropped.unsupported_filter = unsupported_filters.len();
    let mut details = unsupported_details.clone();
    for key in unsupported_filters {
        details
            .entry(key.clone())
            .or_insert_with(|| format!("Filter '{key}' is not supported by all selected engines."));
    }
    let unsupported_note = if details.is_empty() {
        String::new()
    } else {
        let reasons = details
            .iter()
            .map(|(key, reason)| format!("{key}: {reason}"))
            .collect::<Vec<_>>()
            .join("; ");
        format!(" Unsupported filters: {reasons}")
    };
    let engines_failed = engines_failed_from(engines);
    if empty_query {
        return Diagnostics {
            code: "empty_query".to_string(),
            explanation: format!("Query is empty; no engines were searched.{unsupported_note}"),
            dropped,
            engines_failed,
            unsupported_filters: details,
        };
    }
    if let Some(fatal) = fatal_message {
        return Diagnostics {
            code: "unsupported_combination".to_string(),
            explanation: format!("{fatal}{unsupported_note}"),
            dropped,
            engines_failed,
            unsupported_filters: details,
        };
    }
    if let Some(error) = upstream_error {
        let lower = error.to_lowercase();
        let rate_limited = lower.contains("429")
            || lower.contains("too many")
            || lower.contains("rate limit")
            || lower.contains("rate_limited");
        let code = if rate_limited {
            "rate_limited"
        } else {
            "all_engines_failed"
        };
        let failed_names = if engines_failed.is_empty() {
            if engines.selected.is_empty() {
                "all selected engines".to_string()
            } else {
                engines.selected.join(", ")
            }
        } else {
            engines_failed.join(", ")
        };
        return Diagnostics {
            code: code.to_string(),
            explanation: format!(
                "All selected engines failed for this query ({failed_names}): {error}.{unsupported_note}"
            ),
            dropped,
            engines_failed,
            unsupported_filters: details,
        };
    }
    if total_available == 0 || result_count == 0 {
        if total_available == 0
            && raw_count > 0
            && (dropped.outside_time_range
                + dropped.unknown_date
                + dropped.duplicate
                + dropped.low_relevance
                + dropped.adult
                + dropped.ad)
                > 0
        {
            return Diagnostics {
                code: "filtered_out".to_string(),
                explanation: format!(
                    "All {} upstream result(s) were filtered out: {} outside time_range, {} unknown date, {} low relevance, {} adult/spam, {} ad, {} duplicate(s).{unsupported_note}",
                    raw_count,
                    dropped.outside_time_range,
                    dropped.unknown_date,
                    dropped.low_relevance,
                    dropped.adult,
                    dropped.ad,
                    dropped.duplicate
                ),
                dropped,
                engines_failed,
                unsupported_filters: details,
            };
        }
        if engines.stats.is_empty() || engines.succeeded.is_empty() {
            let all_rate_limited = !engines.stats.is_empty()
                && engines
                    .stats
                    .iter()
                    .filter(|stat| stat.status != "skipped")
                    .all(|stat| stat.status == "rate_limited");
            let code = if all_rate_limited {
                "rate_limited"
            } else {
                "all_engines_failed"
            };
            let failed = engines
                .stats
                .iter()
                .filter(|stat| stat.status != "ok")
                .map(|stat| format!("{} ({})", stat.name, stat.status))
                .collect::<Vec<_>>()
                .join(", ");
            return Diagnostics {
                code: code.to_string(),
                explanation: format!(
                    "No engines produced results; unavailable engines: {}.{unsupported_note}",
                    if failed.is_empty() {
                        "none".to_string()
                    } else {
                        failed
                    }
                ),
                dropped,
                engines_failed,
                unsupported_filters: details,
            };
        }
        let failed_suffix = if engines_failed.is_empty() {
            String::new()
        } else {
            format!(" Failed engines: {}.", engines_failed.join(", "))
        };
        let explanation = if total_available > 0 && result_count == 0 {
            format!(
                "No results are available on this page; {} total result(s) exist on earlier pages.{}",
                total_available,
                unsupported_note
            )
        } else {
            format!(
                "Engines responded normally but returned no matching results for this query.{}",
                failed_suffix
            )
        };
        let mut explanation = explanation;
        if !explanation.ends_with(&unsupported_note) && !unsupported_note.is_empty() {
            explanation.push_str(&unsupported_note);
        }
        return Diagnostics {
            code: "no_match".to_string(),
            explanation,
            dropped,
            engines_failed,
            unsupported_filters: details,
        };
    }
    Diagnostics {
        code: "ok".to_string(),
        explanation: format!(
            "Found {} result(s) from {} contributing engine(s).{}",
            total_available,
            engines.contributed.len(),
            unsupported_note
        ),
        dropped,
        engines_failed,
        unsupported_filters: details,
    }
}

fn batch_diagnostics(per_query: &[PerQueryResult], result_count: usize) -> Diagnostics {
    let mut dropped = DroppedCounts::default();
    let mut engines_failed: Vec<String> = Vec::new();
    let mut unsupported: BTreeMap<String, String> = BTreeMap::new();
    let mut codes: Vec<String> = Vec::new();
    let mut explanations: Vec<String> = Vec::new();
    for item in per_query {
        dropped.outside_time_range += item.diagnostics.dropped.outside_time_range;
        dropped.unknown_date += item.diagnostics.dropped.unknown_date;
        dropped.duplicate += item.diagnostics.dropped.duplicate;
        dropped.unsupported_filter += item.diagnostics.dropped.unsupported_filter;
        dropped.low_relevance += item.diagnostics.dropped.low_relevance;
        dropped.adult += item.diagnostics.dropped.adult;
        dropped.ad += item.diagnostics.dropped.ad;
        for name in &item.diagnostics.engines_failed {
            if !engines_failed
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(name))
            {
                engines_failed.push(name.clone());
            }
        }
        for (key, reason) in &item.diagnostics.unsupported_filters {
            unsupported
                .entry(key.clone())
                .or_insert_with(|| reason.clone());
        }
        codes.push(item.diagnostics.code.clone());
        explanations.push(format!("{}: {}", item.query, item.diagnostics.explanation));
    }
    let unsupported_note = if unsupported.is_empty() {
        String::new()
    } else {
        format!(
            " Unsupported filters: {}",
            unsupported
                .iter()
                .map(|(key, reason)| format!("{key}: {reason}"))
                .collect::<Vec<_>>()
                .join("; ")
        )
    };
    if result_count > 0 {
        return Diagnostics {
            code: "ok".to_string(),
            explanation: format!(
                "Returned {result_count} result(s) across {} queries.{unsupported_note}",
                per_query.len()
            ),
            dropped,
            engines_failed,
            unsupported_filters: unsupported,
        };
    }
    if per_query.is_empty() || codes.iter().all(|code| code == "empty_query") {
        return Diagnostics {
            code: "empty_query".to_string(),
            explanation: format!(
                "No queries were supplied or all queries were empty.{unsupported_note}"
            ),
            dropped,
            engines_failed,
            unsupported_filters: unsupported,
        };
    }
    let all_rate_limited = codes.iter().all(|code| code == "rate_limited");
    let all_failed = codes
        .iter()
        .all(|code| code == "all_engines_failed" || code == "rate_limited");
    let any_filtered = codes.iter().any(|code| code == "filtered_out");
    let code = if all_rate_limited {
        "rate_limited"
    } else if all_failed {
        "all_engines_failed"
    } else if any_filtered {
        "filtered_out"
    } else if codes.iter().all(|code| code == "unsupported_combination") {
        "unsupported_combination"
    } else {
        "no_match"
    };
    Diagnostics {
        code: code.to_string(),
        explanation: format!("{}{}", explanations.join(" | "), unsupported_note),
        dropped,
        engines_failed,
        unsupported_filters: unsupported,
    }
}

fn emit_event(events: &Option<EventSender>, name: &str, mut payload: Value) {
    if let Value::Object(map) = &mut payload {
        map.insert("type".to_string(), Value::String(name.to_string()));
    }
    if let Some(sender) = events {
        let _ = sender.send((name.to_string(), payload));
    }
}

fn emit_plan(
    events: &Option<EventSender>,
    query_index: usize,
    selected: &[String],
    unsupported: &[String],
) {
    emit_event(
        events,
        "plan",
        json!({
            "query_index": query_index,
            "selected_engines": selected,
            "unsupported_filters": unsupported,
        }),
    );
}

fn emit_partial(events: &Option<EventSender>, query_index: usize, results: &[SearchResult]) {
    let mut items = results.to_vec();
    for (index, item) in items.iter_mut().enumerate() {
        item.query_index = query_index;
        item.rank = index + 1;
    }
    emit_event(
        events,
        "partial",
        json!({
            "query_index": query_index,
            "results": items,
        }),
    );
}

fn emit_engine_events(events: &Option<EventSender>, query_index: usize, engines: &EnginesSummary) {
    for stat in &engines.stats {
        emit_event(
            events,
            "engine",
            json!({
                "query_index": query_index,
                "name": stat.name,
                "status": stat.status,
                "ms": stat.ms,
                "returned": stat.returned,
            }),
        );
    }
}

impl SearchService {
    pub fn empty_response(
        &self,
        queries: Vec<String>,
        pageno: i64,
        requested_filters: Value,
        warning: &str,
    ) -> SearchResponse {
        let warnings = vec![warning.to_string()];
        let requested_engines = requested_engines_from_filters(&requested_filters);
        let engines = EnginesSummary {
            requested: requested_engines,
            ..Default::default()
        };
        let diagnostics = Diagnostics {
            code: "empty_query".to_string(),
            explanation: format!("Query is empty; no engines were searched. ({warning})"),
            dropped: DroppedCounts::default(),
            engines_failed: Vec::new(),
            unsupported_filters: BTreeMap::new(),
        };
        let timings = SearchTimings::default();
        let per_query = queries
            .iter()
            .enumerate()
            .map(|(index, query)| PerQueryResult {
                query_index: index,
                query: query.clone(),
                result_count: 0,
                timings: timings.clone(),
                diagnostics: diagnostics.clone(),
                warnings: warnings.clone(),
                cache_status: "miss".to_string(),
                stale: false,
                error: None,
            })
            .collect();
        SearchResponse {
            query: queries.first().cloned().unwrap_or_default(),
            queries,
            requested_filters,
            applied_filters: json!({"pageno": pageno.max(1)}),
            unsupported_filters: Vec::new(),
            per_query,
            results: Vec::new(),
            page_size: PAGE_SIZE,
            has_more: false,
            total_available: 0,
            engines,
            duplicates: 0,
            diagnostics,
            timings,
            cache_status: "miss".to_string(),
            stale: false,
            from_cache: false,
            research: None,
            warnings,
            error: None,
        }
    }

    fn response_from_cached(
        &self,
        row: &CacheEntryRow,
        query: &str,
        cache_status: &str,
        stale: bool,
        timings: SearchTimings,
        extra_warning: Option<&str>,
    ) -> Option<SearchResponse> {
        let mut response = serde_json::from_value::<SearchResponse>(row.payload.clone()).ok()?;
        response.query = query.to_string();
        response.queries = vec![query.to_string()];
        response.cache_status = cache_status.to_string();
        response.stale = stale;
        response.from_cache = true;
        response.timings = timings.clone();
        if let Some(warning) = extra_warning {
            if !response.warnings.iter().any(|item| item == warning) {
                response.warnings.push(warning.to_string());
            }
        }
        if let Some(first) = response.per_query.first_mut() {
            first.query = query.to_string();
            first.query_index = 0;
            first.result_count = response.results.len();
            first.cache_status = cache_status.to_string();
            first.stale = stale;
            first.timings = timings.clone();
            first.warnings = response.warnings.clone();
        } else {
            response.per_query = vec![PerQueryResult {
                query_index: 0,
                query: query.to_string(),
                result_count: response.results.len(),
                timings: timings.clone(),
                diagnostics: response.diagnostics.clone(),
                warnings: response.warnings.clone(),
                cache_status: cache_status.to_string(),
                stale,
                error: response.error.clone(),
            }];
        }
        Some(response)
    }

    #[allow(clippy::too_many_arguments)]
    async fn research_search_with_events(
        &self,
        query: &str,
        mode_options: &SearchModeOptions,
        categories: &Option<Vec<String>>,
        engines: &Option<Vec<String>>,
        pageno: i64,
        time_range: &Option<String>,
        language: &Option<String>,
        safesearch: i64,
        query_index: usize,
        events: &Option<EventSender>,
        started: Instant,
        cache_ms: u64,
        key: String,
        requested_filters: Value,
        filters: Value,
    ) -> Value {
        let engine_name = "rustxng-research".to_string();
        emit_plan(events, query_index, std::slice::from_ref(&engine_name), &[]);
        let mut warnings = Vec::new();
        if categories.as_ref().is_some_and(|items| !items.is_empty())
            || engines.as_ref().is_some_and(|items| !items.is_empty())
        {
            warnings.push(
                "mode=research ignores categories/engines filters; RustXNG plans its own searches."
                    .to_string(),
            );
        }
        if time_range.as_ref().is_some_and(|value| !value.trim().is_empty())
            || language.as_ref().is_some_and(|value| !value.trim().is_empty())
        {
            warnings.push(
                "mode=research ignores time_range/language filters; RustXNG uses its configured defaults."
                    .to_string(),
            );
        }
        let native_options = websearch_fetch::NativeResearchOptions {
            depth: mode_options.research_depth,
            max_queries: mode_options.research_max_queries,
            max_sources: mode_options.research_max_sources,
        };
        let upstream_started = Instant::now();
        let result = {
            let _permit = self.upstream_semaphore.acquire().await.ok();
            self.fetch.rustxng_research(query, &native_options).await
        };
        let upstream_ms = upstream_started.elapsed().as_millis() as u64;
        match result {
            Ok(report) => {
                let raw_sources: Vec<Value> = report
                    .get("sources")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let raw_count = raw_sources.len();
                let mut results = Vec::with_capacity(raw_count);
                for (index, source) in raw_sources.iter().enumerate() {
                    let Some(url) = source
                        .get("url")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                    else {
                        continue;
                    };
                    let content = source
                        .get("content")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let title = source
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim();
                    let snippet: String = content
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .chars()
                        .take(500)
                        .collect();
                    let published = source
                        .get("published")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    results.push(SearchResult {
                        title: if title.is_empty() {
                            url.to_string()
                        } else {
                            title.to_string()
                        },
                        url: url.to_string(),
                        snippet,
                        engine: Some(engine_name.clone()),
                        engines: vec![engine_name.clone()],
                        score: None,
                        published_date: published,
                        query_index,
                        rank: index + 1,
                        content: if content.is_empty() {
                            None
                        } else {
                            Some(content)
                        },
                    });
                }
                let blocked = filter_blocked_content(results, safesearch);
                let dropped = DroppedCounts {
                    adult: blocked.dropped_adult,
                    ad: blocked.dropped_ad,
                    ..Default::default()
                };
                if blocked.dropped_adult > 0 {
                    warnings.push(format!(
                        "Safety filter removed {} adult/porn or spam source(s).",
                        blocked.dropped_adult
                    ));
                }
                if blocked.dropped_ad > 0 {
                    warnings.push(format!(
                        "Safety filter removed {} advertising source(s).",
                        blocked.dropped_ad
                    ));
                }
                let mut results = blocked.results;
                let total = results.len();
                for (index, item) in results.iter_mut().enumerate() {
                    item.query_index = query_index;
                    item.rank = index + 1;
                }
                if let Some(reason) = report.get("stop_reason").and_then(Value::as_str) {
                    warnings.push(format!("Research stopped early: {reason}."));
                }
                if report
                    .get("truncated")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    warnings.push("Research output was truncated by its budget.".to_string());
                }
                if results.is_empty() {
                    warnings.push("Research returned no sources.".to_string());
                }
                let sub_queries = report
                    .get("queries")
                    .and_then(Value::as_array)
                    .map(Vec::len)
                    .unwrap_or(1);
                let mut research_meta = report.clone();
                if let Some(obj) = research_meta.as_object_mut() {
                    obj.remove("sources");
                }
                let diagnostics = Diagnostics {
                    code: if results.is_empty() {
                        "no_match".to_string()
                    } else {
                        "ok".to_string()
                    },
                    explanation: format!(
                        "Research gathered {total} source(s) across {sub_queries} sub-query(ies)."
                    ),
                    dropped,
                    engines_failed: Vec::new(),
                    unsupported_filters: BTreeMap::new(),
                };
                let engines = EnginesSummary {
                    requested: Vec::new(),
                    selected: vec![engine_name.clone()],
                    succeeded: vec![engine_name.clone()],
                    contributed: if results.is_empty() {
                        Vec::new()
                    } else {
                        vec![engine_name.clone()]
                    },
                    stats: vec![EngineStat {
                        name: engine_name.clone(),
                        status: "ok".to_string(),
                        ms: upstream_ms,
                        returned: raw_count,
                        kept: results.len(),
                    }],
                };
                let timings = SearchTimings {
                    cache_ms,
                    rustxng_ms: upstream_ms,
                    total_ms: started.elapsed().as_millis() as u64,
                };
                let response = SearchResponse {
                    query: query.to_string(),
                    queries: vec![query.to_string()],
                    requested_filters,
                    applied_filters: json!({"pageno": pageno.max(1), "mode": "research"}),
                    unsupported_filters: Vec::new(),
                    per_query: vec![PerQueryResult {
                        query_index,
                        query: query.to_string(),
                        result_count: results.len(),
                        timings: timings.clone(),
                        diagnostics: diagnostics.clone(),
                        warnings: warnings.clone(),
                        cache_status: "miss".to_string(),
                        stale: false,
                        error: None,
                    }],
                    results,
                    page_size: PAGE_SIZE,
                    has_more: false,
                    total_available: total,
                    engines: engines.clone(),
                    duplicates: 0,
                    diagnostics: diagnostics.clone(),
                    timings,
                    cache_status: "miss".to_string(),
                    stale: false,
                    from_cache: false,
                    research: Some(research_meta),
                    warnings: warnings.clone(),
                    error: None,
                };
                emit_engine_events(events, query_index, &engines);
                if response.total_available > 0 {
                    let settings = self.settings.snapshot();
                    let hours = settings.ttl_hours.default.max(1);
                    let now = Utc::now();
                    let expires = now + Duration::hours(hours as i64);
                    let mut cache_payload = serde_json::to_value(&response).unwrap_or(Value::Null);
                    if let Value::Object(map) = &mut cache_payload {
                        map.insert(
                            "cache_status".to_string(),
                            Value::String("miss".to_string()),
                        );
                        map.insert(
                            "cache_quality_version".to_string(),
                            Value::Number(CACHE_QUALITY_VERSION.into()),
                        );
                    }
                    let row = CacheEntryRow {
                        cache_key: key,
                        query: query.to_string(),
                        filters,
                        payload: cache_payload,
                        cached_at: now.to_rfc3339_opts(SecondsFormat::Millis, true),
                        expires_at: expires.to_rfc3339_opts(SecondsFormat::Millis, true),
                        pinned: false,
                        ttl_seconds: Some((hours * 3600) as i64),
                        exact_hits: 0,
                        similar_hits: 0,
                        last_hit_at: None,
                        last_hit_type: None,
                    };
                    let _ = self.db.store_cache(&row).await;
                }
                let _ = self.db.record_cache_miss(query, "no_cache", &[]).await;
                self.logger.log(
                    "INFO",
                    "web_search_mcp.search",
                    "research search completed",
                    Some("search.research_completed"),
                    json!({"returned": response.results.len(), "upstream_ms": upstream_ms}),
                );
                serde_json::to_value(response).unwrap_or(Value::Null)
            }
            Err(error) => {
                let lower = error.to_lowercase();
                let rate_limited = lower.contains("429")
                    || lower.contains("too many")
                    || lower.contains("rate limit");
                let status = if rate_limited {
                    "rate_limited"
                } else {
                    "error"
                };
                let engines = error_engines_summary(
                    &[],
                    std::slice::from_ref(&engine_name),
                    &[],
                    status,
                    upstream_ms,
                );
                let dropped = DroppedCounts::default();
                let diagnostics = Diagnostics {
                    code: if rate_limited {
                        "rate_limited".to_string()
                    } else {
                        "all_engines_failed".to_string()
                    },
                    explanation: format!("RustXNG research failed: {error}"),
                    dropped: dropped.clone(),
                    engines_failed: vec![engine_name.clone()],
                    unsupported_filters: BTreeMap::new(),
                };
                warnings.push(format!("RustXNG research failed: {error}"));
                let timings = SearchTimings {
                    cache_ms,
                    rustxng_ms: upstream_ms,
                    total_ms: started.elapsed().as_millis() as u64,
                };
                let response = SearchResponse {
                    query: query.to_string(),
                    queries: vec![query.to_string()],
                    requested_filters,
                    applied_filters: json!({"pageno": pageno.max(1), "mode": "research"}),
                    unsupported_filters: Vec::new(),
                    per_query: vec![PerQueryResult {
                        query_index,
                        query: query.to_string(),
                        result_count: 0,
                        timings: timings.clone(),
                        diagnostics: diagnostics.clone(),
                        warnings: warnings.clone(),
                        cache_status: "miss".to_string(),
                        stale: false,
                        error: Some(error.clone()),
                    }],
                    results: Vec::new(),
                    page_size: PAGE_SIZE,
                    has_more: false,
                    total_available: 0,
                    engines: engines.clone(),
                    duplicates: 0,
                    diagnostics: diagnostics.clone(),
                    timings,
                    cache_status: "miss".to_string(),
                    stale: false,
                    from_cache: false,
                    research: None,
                    warnings,
                    error: Some(error),
                };
                emit_engine_events(events, query_index, &engines);
                emit_event(
                    events,
                    "error",
                    json!({"code": diagnostics.code, "message": diagnostics.explanation}),
                );
                let _ = self
                    .db
                    .record_cache_miss(query, "research_error", &["upstream".to_string()])
                    .await;
                serde_json::to_value(response).unwrap_or(Value::Null)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn web_search(
        &self,
        query: &str,
        categories: Option<Vec<String>>,
        engines: Option<Vec<String>>,
        pageno: i64,
        time_range: Option<String>,
        language: Option<String>,
        safesearch: i64,
    ) -> Value {
        self.web_search_with_events(
            query,
            categories,
            engines,
            pageno,
            time_range,
            language,
            safesearch,
            ContentOptions::default(),
            0,
            None,
            true,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn web_search_with_mode(
        &self,
        query: &str,
        categories: Option<Vec<String>>,
        engines: Option<Vec<String>>,
        pageno: i64,
        time_range: Option<String>,
        language: Option<String>,
        safesearch: i64,
        mode_options: SearchModeOptions,
    ) -> Value {
        self.web_search_with_mode_events(
            query,
            categories,
            engines,
            pageno,
            time_range,
            language,
            safesearch,
            mode_options,
            ContentOptions::default(),
            0,
            None,
            true,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn web_search_with_events(
        &self,
        query: &str,
        categories: Option<Vec<String>>,
        engines: Option<Vec<String>>,
        pageno: i64,
        time_range: Option<String>,
        language: Option<String>,
        safesearch: i64,
        content: ContentOptions,
        query_index: usize,
        events: Option<EventSender>,
        emit_start: bool,
    ) -> Value {
        self.web_search_with_mode_events(
            query,
            categories,
            engines,
            pageno,
            time_range,
            language,
            safesearch,
            SearchModeOptions::default(),
            content,
            query_index,
            events,
            emit_start,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn web_search_with_mode_events(
        &self,
        query: &str,
        categories: Option<Vec<String>>,
        engines: Option<Vec<String>>,
        pageno: i64,
        time_range: Option<String>,
        language: Option<String>,
        safesearch: i64,
        mode_options: SearchModeOptions,
        content: ContentOptions,
        query_index: usize,
        events: Option<EventSender>,
        emit_start: bool,
    ) -> Value {
        let started = Instant::now();
        let trimmed = query.trim();
        let pageno = pageno.clamp(1, 1000);
        let mut requested_filters =
            requested_filters_json(&categories, &engines, &language, &time_range, safesearch);
        if mode_options.mode == SearchMode::Research {
            if let Some(map) = requested_filters.as_object_mut() {
                map.insert("mode".to_string(), json!("research"));
                if let Some(depth) = mode_options.research_depth {
                    map.insert("research_depth".to_string(), json!(depth));
                }
                if let Some(max_queries) = mode_options.research_max_queries {
                    map.insert("research_max_queries".to_string(), json!(max_queries));
                }
                if let Some(max_sources) = mode_options.research_max_sources {
                    map.insert("research_max_sources".to_string(), json!(max_sources));
                }
            }
        }
        let filters = filters_json(
            &categories,
            &engines,
            pageno,
            &time_range,
            &language,
            safesearch,
            content,
            &mode_options,
        );
        if emit_start {
            emit_event(&events, "start", json!({"queries": [trimmed]}));
        }
        if trimmed.is_empty() {
            let response = self.empty_response(
                vec![String::new()],
                pageno,
                requested_filters,
                "Empty query",
            );
            emit_plan(&events, query_index, &[], &[]);
            emit_event(
                &events,
                "error",
                json!({"code": "empty_query", "message": response.diagnostics.explanation}),
            );
            return serde_json::to_value(response).unwrap_or(Value::Null);
        }
        let normalized = normalize_query(trimmed);
        let key = query_key(&normalized, &filters);
        let now = Utc::now();
        let cache_started = Instant::now();

        if let Some(row) = self.db.get_cache(&key).await {
            let valid = cache_payload_current(&row)
                && (row.pinned
                    || chrono::DateTime::parse_from_rfc3339(&row.expires_at)
                        .map(|expires| expires.with_timezone(&Utc) > now)
                        .unwrap_or(false));
            if valid {
                let _ = self.db.record_cache_hit(&key, "exact", None).await;
                let timings = SearchTimings {
                    cache_ms: cache_started.elapsed().as_millis() as u64,
                    rustxng_ms: 0,
                    total_ms: started.elapsed().as_millis() as u64,
                };
                if let Some(response) =
                    self.response_from_cached(&row, trimmed, "hit", false, timings, None)
                {
                    emit_plan(
                        &events,
                        query_index,
                        &response.engines.selected,
                        &response.unsupported_filters,
                    );
                    emit_partial(&events, query_index, &response.results);
                    emit_engine_events(&events, query_index, &response.engines);
                    self.logger.log(
                        "INFO",
                        "web_search_mcp.search",
                        "web_search cache hit",
                        Some("search.cache_hit"),
                        json!({"cache_status": "hit", "returned": response.results.len()}),
                    );
                    return serde_json::to_value(response).unwrap_or(Value::Null);
                }
            }
        }

        if mode_options.mode == SearchMode::Research {
            return self
                .research_search_with_events(
                    trimmed,
                    &mode_options,
                    &categories,
                    &engines,
                    pageno,
                    &time_range,
                    &language,
                    safesearch,
                    query_index,
                    &events,
                    started,
                    cache_started.elapsed().as_millis() as u64,
                    key,
                    requested_filters,
                    filters,
                )
                .await;
        }

        let settings_snapshot = self.settings.snapshot();
        let query_tokens = tokens(&normalized);
        let mut best_similar: Option<(f64, CacheEntryRow)> = None;
        for row in self.db.recent_cache_candidates(200).await {
            if !cache_payload_current(&row) {
                continue;
            }
            if !filters_match(&row.filters, &filters) {
                continue;
            }
            let candidate_norm = normalize_query(&row.query);
            let candidate_tokens = tokens(&candidate_norm);
            let jac = jaccard(&query_tokens, &candidate_tokens);
            let seq = sequence_similarity(&normalized, &candidate_norm);
            if jac >= settings_snapshot.fuzzy_min_jaccard
                || seq >= settings_snapshot.fuzzy_min_sequence
            {
                let score = jac.max(seq);
                if best_similar
                    .as_ref()
                    .map(|(current, _)| score > *current)
                    .unwrap_or(true)
                {
                    best_similar = Some((score, row));
                }
            }
        }
        let mut similar_preliminary: Option<SearchResponse> = None;
        if let Some((similarity, row)) = best_similar {
            let valid = row.pinned
                || chrono::DateTime::parse_from_rfc3339(&row.expires_at)
                    .map(|expires| expires.with_timezone(&Utc) > now)
                    .unwrap_or(false);
            if valid {
                let _ = self
                    .db
                    .record_cache_hit(&row.cache_key, "similar", Some(similarity))
                    .await;
                let timings = SearchTimings {
                    cache_ms: cache_started.elapsed().as_millis() as u64,
                    rustxng_ms: 0,
                    total_ms: started.elapsed().as_millis() as u64,
                };
                if let Some(response) =
                    self.response_from_cached(&row, trimmed, "similar", false, timings, None)
                {
                    emit_partial(&events, query_index, &response.results);
                    similar_preliminary = Some(response);
                }
            }
        }

        let cache_lookup_ms = cache_started.elapsed().as_millis() as u64;
        let mut catalog = match self.rustxng.config().await {
            Ok(config) => EngineCatalog::from_config(&config),
            Err(_) => EngineCatalog::default(),
        };
        let provider_names: Vec<String> = self
            .providers
            .iter()
            .filter(|provider| provider.enabled())
            .map(|provider| provider.name().to_string())
            .collect();
        for name in &provider_names {
            if !catalog
                .engines
                .iter()
                .any(|engine| engine.name.eq_ignore_ascii_case(name))
            {
                catalog.engines.push(engine_meta::EngineMeta {
                    name: name.clone(),
                    enabled: true,
                    categories: vec![
                        "general".to_string(),
                        "web".to_string(),
                        "it".to_string(),
                        "science".to_string(),
                    ],
                    paging: false,
                    language_support: true,
                    time_range_support: false,
                    safesearch: false,
                });
            }
        }
        let analysis = analyze_filters(
            &catalog,
            &categories,
            &engines,
            &language,
            &time_range,
            safesearch,
            pageno,
        );
        let requested_engines = requested_engines_from_filters(&analysis.requested_filters);
        let unsupported_filters = analysis.unsupported_filters.clone();
        let unsupported_details = analysis.unsupported_details.clone();
        emit_plan(
            &events,
            query_index,
            &analysis.selected_engines,
            &unsupported_filters,
        );
        if let Some(error) = &analysis.fatal_error {
            let timings = SearchTimings {
                cache_ms: cache_lookup_ms,
                rustxng_ms: 0,
                total_ms: started.elapsed().as_millis() as u64,
            };
            let engines = EnginesSummary {
                requested: requested_engines.clone(),
                ..Default::default()
            };
            let diagnostics = build_single_diagnostics(
                0,
                0,
                0,
                DroppedCounts::default(),
                &unsupported_filters,
                &unsupported_details,
                &engines,
                None,
                Some(error),
                false,
            );
            let response = SearchResponse {
                query: trimmed.to_string(),
                queries: vec![trimmed.to_string()],
                requested_filters: analysis.requested_filters,
                applied_filters: analysis.applied_filters,
                unsupported_filters,
                per_query: vec![PerQueryResult {
                    query_index,
                    query: trimmed.to_string(),
                    result_count: 0,
                    timings: timings.clone(),
                    diagnostics: diagnostics.clone(),
                    warnings: analysis.warnings.clone(),
                    cache_status: "miss".to_string(),
                    stale: false,
                    error: Some(error.clone()),
                }],
                results: Vec::new(),
                page_size: PAGE_SIZE,
                has_more: false,
                total_available: 0,
                engines,
                duplicates: 0,
                diagnostics: diagnostics.clone(),
                timings,
                cache_status: "miss".to_string(),
                stale: false,
                from_cache: false,
                research: None,
                warnings: analysis.warnings.clone(),
                error: Some(error.clone()),
            };
            emit_event(
                &events,
                "error",
                json!({"code": diagnostics.code, "message": diagnostics.explanation}),
            );
            let _ = self
                .db
                .record_cache_miss(trimmed, "filter_error", &["filters".to_string()])
                .await;
            return serde_json::to_value(response).unwrap_or(Value::Null);
        }

        let selected_engines = analysis.selected_engines.clone();
        let enabled_provider_names: HashSet<String> =
            provider_names.iter().map(|name| name.to_lowercase()).collect();
        let rustxng_base: Vec<String> = selected_engines
            .iter()
            .filter(|engine| !enabled_provider_names.contains(&engine.to_lowercase()))
            .cloned()
            .collect();
        let (allowed_rust, skipped_rust) = self.rustxng.filter_engines(&rustxng_base);
        let mut skipped_engines = skipped_rust;
        let mut active_providers: Vec<providers::SearchProvider> = Vec::new();
        for provider in &self.providers {
            let name = provider.name();
            if !provider.enabled()
                || !selected_engines
                    .iter()
                    .any(|engine| engine.eq_ignore_ascii_case(name))
            {
                continue;
            }
            let (allowed, skipped) = self.rustxng.filter_engines(&[name.to_string()]);
            skipped_engines.extend(skipped);
            if allowed
                .iter()
                .any(|engine| engine.eq_ignore_ascii_case(name))
            {
                active_providers.push(provider.clone());
            }
        }
        let effective_engines = allowed_rust;
        let run_rustxng = !rustxng_base.is_empty() && !effective_engines.is_empty();
        let mut breaker_warnings = Vec::new();
        if !skipped_engines.is_empty() {
            breaker_warnings.push(format!(
                "Circuit breaker skipped recently failing engines: {}",
                skipped_engines.join(", ")
            ));
        }
        if !run_rustxng && active_providers.is_empty() && !selected_engines.is_empty() {
            let message = format!(
                "All selected engines are cooling down after recent failures: {}",
                skipped_engines.join(", ")
            );
            let mut response_warnings = analysis.warnings.clone();
            response_warnings.extend(breaker_warnings.clone());
            response_warnings.push(message.clone());
            let timings = SearchTimings {
                cache_ms: cache_lookup_ms,
                rustxng_ms: 0,
                total_ms: started.elapsed().as_millis() as u64,
            };
            let engines = error_engines_summary(
                &requested_engines,
                &selected_engines,
                &skipped_engines,
                "skipped",
                0,
            );
            let dropped = DroppedCounts {
                unsupported_filter: unsupported_filters.len(),
                ..Default::default()
            };
            let diagnostics = build_single_diagnostics(
                0,
                0,
                0,
                dropped,
                &unsupported_filters,
                &unsupported_details,
                &engines,
                Some(&message),
                None,
                false,
            );
            let response = SearchResponse {
                query: trimmed.to_string(),
                queries: vec![trimmed.to_string()],
                requested_filters: analysis.requested_filters,
                applied_filters: analysis.applied_filters,
                unsupported_filters,
                per_query: vec![PerQueryResult {
                    query_index,
                    query: trimmed.to_string(),
                    result_count: 0,
                    timings: timings.clone(),
                    diagnostics: diagnostics.clone(),
                    warnings: response_warnings.clone(),
                    cache_status: "miss".to_string(),
                    stale: false,
                    error: Some(message),
                }],
                results: Vec::new(),
                page_size: PAGE_SIZE,
                has_more: false,
                total_available: 0,
                engines: engines.clone(),
                duplicates: 0,
                diagnostics: diagnostics.clone(),
                timings,
                cache_status: "miss".to_string(),
                stale: false,
                from_cache: false,
                research: None,
                warnings: response_warnings,
                error: Some(diagnostics.explanation.clone()),
            };
            emit_engine_events(&events, query_index, &engines);
            emit_event(
                &events,
                "error",
                json!({"code": diagnostics.code, "message": diagnostics.explanation}),
            );
            let _ = self
                .db
                .record_cache_miss(trimmed, "breaker_open", &["circuit".to_string()])
                .await;
            return serde_json::to_value(response).unwrap_or(Value::Null);
        }
        let search_engines = if run_rustxng {
            Some(effective_engines)
        } else {
            None
        };
        let fetch_limit = ((pageno as usize) * PAGE_SIZE)
            .max(50)
            .min(MAX_RESULTS_WINDOW);
        let upstream_started = Instant::now();
        let rust_future = async {
            if !run_rustxng {
                return Ok(RustXngSearch::default());
            }
            let _upstream_permit = self.upstream_semaphore.acquire().await.ok();
            if self.search_min_interval_ms > 0 {
                let mut next = self.upstream_spacing.lock().await;
                let now = tokio::time::Instant::now();
                if *next > now {
                    tokio::time::sleep_until(*next).await;
                }
                *next = tokio::time::Instant::now()
                    + std::time::Duration::from_millis(self.search_min_interval_ms);
            }
            self.rustxng
                .search(
                    trimmed,
                    categories.clone(),
                    search_engines,
                    1,
                    time_range.as_deref(),
                    language.as_deref(),
                    safesearch,
                    fetch_limit,
                )
                .await
        };
        let provider_future = async {
            let futures = active_providers.iter().map(|provider| {
                let provider = provider.clone();
                let query = trimmed.to_string();
                async move {
                    let started = Instant::now();
                    let result = provider.search(&query, fetch_limit).await;
                    let elapsed = started.elapsed().as_millis() as i64;
                    (provider.name().to_string(), elapsed, result)
                }
            });
            join_all(futures).await
        };
        let (mut upstream, provider_outcomes) = tokio::join!(rust_future, provider_future);
        let upstream_ms = upstream_started.elapsed().as_millis() as u64;

        let mut provider_results = Vec::new();
        let mut provider_errors: Vec<(String, String)> = Vec::new();
        let mut provider_ok_names: Vec<String> = Vec::new();
        for (name, provider_ms, result) in provider_outcomes {
            match result {
                Ok(items) => {
                    provider_ok_names.push(name.clone());
                    self.db
                        .record_engine_call(&name, true, provider_ms, false, None)
                        .await;
                    provider_results.extend(items);
                }
                Err(error) => {
                    self.db
                        .record_engine_call(&name, false, provider_ms, false, Some(&error))
                        .await;
                    self.logger.log(
                        "WARNING",
                        "web_search_mcp.search",
                        "downstream search provider failed",
                        Some("search.provider_failed"),
                        json!({
                            "provider": name,
                            "error": error.chars().take(300).collect::<String>()
                        }),
                    );
                    provider_errors.push((name, error));
                }
            }
        }
        let any_provider_ok = !provider_ok_names.is_empty();

        let mut warnings = analysis.warnings.clone();
        warnings.extend(breaker_warnings);
        let created_at = Utc::now();

        let mut rustxng_pre_failed = false;
        let mut rustxng_pre_error: Option<String> = None;
        if upstream.is_err() && any_provider_ok {
            let error = upstream.err().unwrap_or_default();
            self.db
                .record_engine_call("rustxng", false, upstream_ms as i64, false, Some(&error))
                .await;
            self.logger.log(
                "WARNING",
                "web_search_mcp.search",
                "rustxng search failed; downstream MCP fallback used",
                Some("search.upstream_failed"),
                json!({"error_type": "RustXngError"}),
            );
            let mut fallback = RustXngSearch::default();
            fallback.results = std::mem::take(&mut provider_results);
            for (name, message) in &provider_errors {
                fallback
                    .unresponsive_engines
                    .push((name.clone(), message.clone()));
            }
            for engine in &rustxng_base {
                if skipped_engines
                    .iter()
                    .any(|skipped| skipped.eq_ignore_ascii_case(engine))
                {
                    continue;
                }
                fallback
                    .unresponsive_engines
                    .push((engine.clone(), error.clone()));
            }
            rustxng_pre_failed = true;
            rustxng_pre_error = Some(error);
            upstream = Ok(fallback);
        }
        if let Some(error) = &rustxng_pre_error {
            warnings.push(format!(
                "RustXNG search failed; returning downstream MCP results only: {error}"
            ));
        }

        let upstream = match upstream {
            Ok(mut result) => {
                if !rustxng_pre_failed {
                    self.db
                        .record_engine_call("rustxng", true, upstream_ms as i64, false, None)
                        .await;
                    if !provider_results.is_empty() {
                        result.results.extend(provider_results);
                    }
                    for (name, error) in provider_errors {
                        result.unresponsive_engines.push((name, error));
                    }
                }
                result
            }
            Err(error) => {
                for (name, message) in &provider_errors {
                    warnings.push(format!("{name} search failed: {message}"));
                }
                self.db
                    .record_engine_call("rustxng", false, upstream_ms as i64, false, Some(&error))
                    .await;
                self.logger.log(
                    "WARNING",
                    "web_search_mcp.search",
                    "rustxng search failed",
                    Some("search.upstream_failed"),
                    json!({"error_type": "RustXngError"}),
                );
                let grace = Duration::hours(settings_snapshot.stale_grace_hours as i64);
                let mut fallback: Option<CacheEntryRow> = None;
                for row in self.db.recent_cache_candidates(200).await {
                    if !cache_payload_current(&row) {
                        continue;
                    }
                    if !filters_match(&row.filters, &filters) {
                        continue;
                    }
                    let expires = chrono::DateTime::parse_from_rfc3339(&row.expires_at)
                        .map(|expires| expires.with_timezone(&Utc))
                        .unwrap_or(created_at);
                    if created_at - expires <= grace {
                        let candidate_norm = normalize_query(&row.query);
                        let candidate_tokens = tokens(&candidate_norm);
                        let jac = jaccard(&query_tokens, &candidate_tokens);
                        let seq = sequence_similarity(&normalized, &candidate_norm);
                        if row.cache_key == key
                            || jac >= settings_snapshot.fuzzy_min_jaccard
                            || seq >= settings_snapshot.fuzzy_min_sequence
                        {
                            fallback = Some(row);
                            break;
                        }
                    }
                }
                if let Some(row) = fallback {
                    let _ = self
                        .db
                        .record_cache_hit(&row.cache_key, "stale", None)
                        .await;
                    let timings = SearchTimings {
                        cache_ms: cache_lookup_ms,
                        rustxng_ms: upstream_ms,
                        total_ms: started.elapsed().as_millis() as u64,
                    };
                    if let Some(response) = self.response_from_cached(
                        &row,
                        trimmed,
                        "stale",
                        true,
                        timings,
                        Some("上游搜索失败，已返回宽限期内的缓存结果，可能已过时。"),
                    ) {
                        emit_plan(
                            &events,
                            query_index,
                            &response.engines.selected,
                            &response.unsupported_filters,
                        );
                        emit_engine_events(&events, query_index, &response.engines);
                        return serde_json::to_value(response).unwrap_or(Value::Null);
                    }
                }
                let lower = error.to_lowercase();
                let rate_limited = lower.contains("429")
                    || lower.contains("too many")
                    || lower.contains("rate limit");
                let status = if rate_limited {
                    "rate_limited"
                } else {
                    "error"
                };
                let engines = error_engines_summary(
                    &requested_engines,
                    &analysis.selected_engines,
                    &skipped_engines,
                    status,
                    upstream_ms,
                );
                if let Some(mut cached) = similar_preliminary.take() {
                    let timings = SearchTimings {
                        cache_ms: cached.timings.cache_ms,
                        rustxng_ms: upstream_ms,
                        total_ms: started.elapsed().as_millis() as u64,
                    };
                    let mut dropped = cached.diagnostics.dropped.clone();
                    dropped.duplicate = 0;
                    let diagnostics = build_single_diagnostics(
                        cached.total_available,
                        cached.results.len(),
                        cached.total_available,
                        dropped,
                        &cached.unsupported_filters,
                        &BTreeMap::new(),
                        &engines,
                        Some(&error),
                        None,
                        false,
                    );
                    cached.warnings.push(format!(
                        "Fresh upstream search failed after similar cache preview: {error}. Returning cached similar results only."
                    ));
                    cached.timings = timings.clone();
                    cached.cache_status = "similar".to_string();
                    cached.stale = false;
                    cached.from_cache = true;
                    cached.diagnostics = diagnostics.clone();
                    cached.engines = engines.clone();
                    cached.per_query = vec![PerQueryResult {
                        query_index,
                        query: trimmed.to_string(),
                        result_count: cached.results.len(),
                        timings,
                        diagnostics,
                        warnings: cached.warnings.clone(),
                        cache_status: "similar".to_string(),
                        stale: false,
                        error: Some(error.clone()),
                    }];
                    emit_engine_events(&events, query_index, &engines);
                    emit_event(
                        &events,
                        "error",
                        json!({"code": cached.diagnostics.code, "message": cached.diagnostics.explanation}),
                    );
                    return serde_json::to_value(cached).unwrap_or(Value::Null);
                }
                let message = format!("RustXNG search failed: {error}");
                warnings.push(message.clone());
                let timings = SearchTimings {
                    cache_ms: cache_lookup_ms,
                    rustxng_ms: upstream_ms,
                    total_ms: started.elapsed().as_millis() as u64,
                };
                let dropped = DroppedCounts {
                    unsupported_filter: unsupported_filters.len(),
                    ..Default::default()
                };
                let diagnostics = build_single_diagnostics(
                    0,
                    0,
                    0,
                    dropped,
                    &unsupported_filters,
                    &unsupported_details,
                    &engines,
                    Some(&error),
                    None,
                    false,
                );
                let response = SearchResponse {
                    query: trimmed.to_string(),
                    queries: vec![trimmed.to_string()],
                    requested_filters: analysis.requested_filters,
                    applied_filters: analysis.applied_filters,
                    unsupported_filters,
                    per_query: vec![PerQueryResult {
                        query_index,
                        query: trimmed.to_string(),
                        result_count: 0,
                        timings: timings.clone(),
                        diagnostics: diagnostics.clone(),
                        warnings: warnings.clone(),
                        cache_status: "miss".to_string(),
                        stale: false,
                        error: Some(message.clone()),
                    }],
                    results: Vec::new(),
                    page_size: PAGE_SIZE,
                    has_more: false,
                    total_available: 0,
                    engines: engines.clone(),
                    duplicates: 0,
                    diagnostics: diagnostics.clone(),
                    timings,
                    cache_status: "miss".to_string(),
                    stale: false,
                    from_cache: false,
                    research: None,
                    warnings,
                    error: Some(message),
                };
                emit_engine_events(&events, query_index, &engines);
                emit_event(
                    &events,
                    "error",
                    json!({"code": diagnostics.code, "message": diagnostics.explanation}),
                );
                let _ = self
                    .db
                    .record_cache_miss(trimmed, "upstream_error", &["upstream".to_string()])
                    .await;
                return serde_json::to_value(response).unwrap_or(Value::Null);
            }
        };

        let RustXngSearch {
            results: raw_results,
            unresponsive_engines,
            suspended_engines,
        } = upstream;
        let raw_count = raw_results.len();
        let raw_counts = count_engines(&raw_results);
        if !unresponsive_engines.is_empty() {
            warnings.push(format!(
                "Upstream engines unavailable: {}",
                unresponsive_engines
                    .iter()
                    .map(|(name, reason)| format!("{name} ({reason})"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if !suspended_engines.is_empty() {
            warnings.push(format!(
                "Upstream engines temporarily suspended: {}",
                suspended_engines
                    .iter()
                    .map(|(name, reason, seconds)| format!("{name} ({reason}, {seconds}s)"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let now = Utc::now();
        let (mut cleaned, duplicates) = clean_and_rank(raw_results, query_index);
        normalize_published_dates(&mut cleaned, now);
        let blocked_outcome = filter_blocked_content(cleaned, safesearch);
        cleaned = blocked_outcome.results;
        if blocked_outcome.dropped_adult > 0 {
            warnings.push(format!(
                "Safety filter removed {} adult/porn or spam result(s).",
                blocked_outcome.dropped_adult
            ));
        }
        if blocked_outcome.dropped_ad > 0 {
            warnings.push(format!(
                "Safety filter removed {} advertising result(s).",
                blocked_outcome.dropped_ad
            ));
        }
        rerank_by_query_relevance(&mut cleaned, trimmed);
        let relevance_outcome = filter_low_relevance(cleaned, trimmed);
        cleaned = relevance_outcome.results;
        let low_relevance_dropped = relevance_outcome.dropped;
        if low_relevance_dropped > 0 {
            warnings.push(format!(
                "Filtered {low_relevance_dropped} low-relevance result(s) that did not match query terms."
            ));
        }
        let mut dropped = DroppedCounts {
            duplicate: duplicates,
            unsupported_filter: unsupported_filters.len(),
            low_relevance: low_relevance_dropped,
            adult: blocked_outcome.dropped_adult,
            ad: blocked_outcome.dropped_ad,
            ..Default::default()
        };
        if let Some(range) = value_string(&time_range) {
            let outcome = filter_by_time_range(cleaned, &range, now);
            cleaned = outcome.results;
            dropped.outside_time_range = outcome.dropped_out_of_range;
            dropped.unknown_date = outcome.dropped_unknown_date;
            let removed = outcome.dropped_out_of_range + outcome.dropped_unknown_date;
            if removed > 0 {
                let mut dropped_by_engine: Vec<String> = outcome
                    .dropped_by_engine
                    .iter()
                    .map(|(engine, count)| format!("{engine}: {count}"))
                    .collect();
                dropped_by_engine.sort();
                warnings.push(format!(
                    "time_range={range} filtered results: removed {removed} ({} outside range, {} unknown date) from {}.",
                    outcome.dropped_out_of_range,
                    outcome.dropped_unknown_date,
                    dropped_by_engine.join(", ")
                ));
            }
        }
        let mut fresh_used_engines = used_engines_from(&cleaned);
        if !provider_ok_names.is_empty() {
            fresh_used_engines.extend(provider_ok_names.iter().cloned());
            fresh_used_engines.sort();
            fresh_used_engines.dedup();
        }
        self.rustxng.record_engine_outcomes(
            &unresponsive_engines,
            &suspended_engines,
            &fresh_used_engines,
        );
        let kept_counts = count_engines(&cleaned);
        let total_available = cleaned.len();
        let offset = ((pageno - 1) as usize).saturating_mul(PAGE_SIZE);
        let page_results: Vec<SearchResult> = cleaned
            .iter()
            .skip(offset)
            .take(PAGE_SIZE)
            .cloned()
            .collect();
        let has_more = offset + page_results.len() < total_available;
        if offset >= total_available && total_available > 0 {
            warnings.push(format!(
                "pageno={pageno} is beyond the available results ({total_available} total, page size {PAGE_SIZE})."
            ));
        }
        if cleaned.is_empty() {
            if unresponsive_engines.is_empty() && suspended_engines.is_empty() {
                warnings.push(
                    "No results were returned by the selected engines for these filters."
                        .to_string(),
                );
            }
            if !unsupported_filters.is_empty() {
                warnings.push(format!(
                    "Unsupported filters for the selected engines: {}",
                    unsupported_filters.join(", ")
                ));
            }
        }
        let mut engines_summary = build_engines_summary(
            &requested_engines,
            &analysis.selected_engines,
            &skipped_engines,
            &unresponsive_engines,
            &suspended_engines,
            &raw_counts,
            &kept_counts,
            upstream_ms,
        );
        let mut final_results = page_results.clone();
        let mut final_duplicates = duplicates;
        if let Some(cached) = &similar_preliminary {
            let mut seen: HashSet<String> = final_results
                .iter()
                .map(|item| dedupe_url_key(&item.url))
                .filter(|key| !key.is_empty())
                .collect();
            for item in &cached.results {
                let key = dedupe_url_key(&item.url);
                if key.is_empty() || !seen.insert(key) {
                    final_duplicates += 1;
                    continue;
                }
                if final_results.len() >= MAX_MERGED_RESULTS {
                    break;
                }
                let mut item = item.clone();
                item.query_index = query_index;
                final_results.push(item);
            }
            engines_summary = merged_engines(&[engines_summary.clone(), cached.engines.clone()]);
            engines_summary.requested = requested_engines.clone();
            engines_summary.selected = analysis.selected_engines.clone();
        }
        for (index, item) in final_results.iter_mut().enumerate() {
            item.query_index = query_index;
            item.rank = index + 1;
        }
        if content.mode != websearch_core::models::ContentMode::None {
            let report = crate::content::enrich_results(&self.fetch, &mut final_results, content).await;
            if report.attempted > 0 {
                if report.failed > 0 {
                    warnings.push(format!(
                        "content={} fetched {}/{} result(s) ({} failed, {} ms).",
                        content.mode.as_str(),
                        report.succeeded,
                        report.attempted,
                        report.failed,
                        report.ms
                    ));
                }
            }
        }
        dropped.duplicate = final_duplicates;
        let response_total_available = total_available.max(final_results.len());
        let diagnostics = build_single_diagnostics(
            response_total_available,
            final_results.len(),
            raw_count,
            dropped.clone(),
            &unsupported_filters,
            &unsupported_details,
            &engines_summary,
            None,
            None,
            false,
        );
        let response_cache_status = if similar_preliminary.is_some() {
            "similar"
        } else {
            "miss"
        };
        let timings = SearchTimings {
            cache_ms: cache_lookup_ms,
            rustxng_ms: upstream_ms,
            total_ms: started.elapsed().as_millis() as u64,
        };
        let response = SearchResponse {
            query: trimmed.to_string(),
            queries: vec![trimmed.to_string()],
            requested_filters: analysis.requested_filters,
            applied_filters: analysis.applied_filters,
            unsupported_filters: unsupported_filters.clone(),
            per_query: vec![PerQueryResult {
                query_index,
                query: trimmed.to_string(),
                result_count: final_results.len(),
                timings: timings.clone(),
                diagnostics: diagnostics.clone(),
                warnings: warnings.clone(),
                cache_status: response_cache_status.to_string(),
                stale: false,
                error: None,
            }],
            results: final_results,
            page_size: PAGE_SIZE,
            has_more,
            total_available: response_total_available,
            engines: engines_summary.clone(),
            duplicates: final_duplicates,
            diagnostics: diagnostics.clone(),
            timings: timings.clone(),
            cache_status: response_cache_status.to_string(),
            stale: false,
            from_cache: false,
            research: None,
            warnings: warnings.clone(),
            error: None,
        };
        emit_engine_events(&events, query_index, &engines_summary);
        if matches!(
            diagnostics.code.as_str(),
            "all_engines_failed" | "rate_limited" | "unsupported_combination" | "empty_query"
        ) {
            emit_event(
                &events,
                "error",
                json!({"code": diagnostics.code, "message": diagnostics.explanation}),
            );
        }
        if response_total_available > 0 {
            let hours = ttl_hours(&settings_snapshot, &time_range).max(1);
            let expires = created_at + Duration::hours(hours as i64);
            let mut cache_payload = serde_json::to_value(&response).unwrap_or(Value::Null);
            if let Value::Object(map) = &mut cache_payload {
                map.insert(
                    "cache_status".to_string(),
                    Value::String("miss".to_string()),
                );
                map.insert(
                    "cache_quality_version".to_string(),
                    Value::Number(CACHE_QUALITY_VERSION.into()),
                );
            }
            let row = CacheEntryRow {
                cache_key: key.clone(),
                query: trimmed.to_string(),
                filters: filters.clone(),
                payload: cache_payload,
                cached_at: created_at.to_rfc3339_opts(SecondsFormat::Millis, true),
                expires_at: expires.to_rfc3339_opts(SecondsFormat::Millis, true),
                pinned: false,
                ttl_seconds: Some((hours * 3600) as i64),
                exact_hits: 0,
                similar_hits: 0,
                last_hit_at: None,
                last_hit_type: None,
            };
            let _ = self.db.store_cache(&row).await;
        }
        let _ = self.db.record_cache_miss(trimmed, "no_cache", &[]).await;
        self.logger.log(
            "INFO",
            "web_search_mcp.search",
            "web_search completed",
            Some("search.completed"),
            json!({
                "returned": response.results.len(),
                "total_available": response.total_available,
                "cache_status": response_cache_status,
                "used_engines": response.engines.contributed,
            }),
        );
        serde_json::to_value(response).unwrap_or(Value::Null)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn web_search_many(
        &self,
        queries: Vec<String>,
        categories: Option<Vec<String>>,
        engines: Option<Vec<String>>,
        pageno: i64,
        time_range: Option<String>,
        language: Option<String>,
        safesearch: i64,
    ) -> Value {
        self.web_search_many_with_events(
            queries,
            categories,
            engines,
            pageno,
            time_range,
            language,
            safesearch,
            ContentOptions::default(),
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn web_search_many_with_events(
        &self,
        queries: Vec<String>,
        categories: Option<Vec<String>>,
        engines: Option<Vec<String>>,
        pageno: i64,
        time_range: Option<String>,
        language: Option<String>,
        safesearch: i64,
        content: ContentOptions,
        events: Option<EventSender>,
    ) -> Value {
        self.web_search_many_with_mode_events(
            queries,
            categories,
            engines,
            pageno,
            time_range,
            language,
            safesearch,
            SearchModeOptions::default(),
            content,
            events,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn web_search_many_with_mode_events(
        &self,
        queries: Vec<String>,
        categories: Option<Vec<String>>,
        engines: Option<Vec<String>>,
        pageno: i64,
        time_range: Option<String>,
        language: Option<String>,
        safesearch: i64,
        mode_options: SearchModeOptions,
        content: ContentOptions,
        events: Option<EventSender>,
    ) -> Value {
        let started = Instant::now();
        let paginated = pageno.clamp(1, 1000);
        let mut normalized_queries: Vec<String> = queries
            .into_iter()
            .map(|item| item.trim().to_string())
            .filter(|item| !item.is_empty())
            .collect();
        if normalized_queries.is_empty() {
            let requested_filters =
                requested_filters_json(&categories, &engines, &language, &time_range, safesearch);
            if events.is_some() {
                emit_event(&events, "start", json!({"queries": []}));
                emit_plan(&events, 0, &[], &[]);
                emit_event(
                    &events,
                    "error",
                    json!({"code": "empty_query", "message": "No queries were supplied or all queries were empty."}),
                );
            }
            let response =
                self.empty_response(Vec::new(), paginated, requested_filters, "Empty query");
            return serde_json::to_value(response).unwrap_or(Value::Null);
        }
        let ignored_queries = normalized_queries
            .len()
            .saturating_sub(MAX_CONCURRENT_QUERIES);
        if ignored_queries > 0 {
            normalized_queries.truncate(MAX_CONCURRENT_QUERIES);
        }
        if events.is_some() {
            emit_event(&events, "start", json!({"queries": normalized_queries}));
        }
        let futures = normalized_queries.iter().enumerate().map(|(index, query)| {
            let service = self.clone();
            let query = query.clone();
            let categories = categories.clone();
            let engines = engines.clone();
            let time_range = time_range.clone();
            let language = language.clone();
            let mode_options = mode_options.clone();
            let events = events.clone();
            async move {
                let value = service
                    .web_search_with_mode_events(
                        &query, categories, engines, paginated, time_range, language, safesearch,
                        mode_options, content, index, events, false,
                    )
                    .await;
                serde_json::from_value::<SearchResponse>(value).ok()
            }
        });
        let responses: Vec<Option<SearchResponse>> = join_all(futures).await;
        let responses: Vec<SearchResponse> = responses
            .into_iter()
            .enumerate()
            .map(|(index, response)| {
                response.unwrap_or_else(|| {
                    let diagnostics = Diagnostics {
                        code: "all_engines_failed".to_string(),
                        explanation: "Invalid search response.".to_string(),
                        dropped: DroppedCounts::default(),
                        engines_failed: Vec::new(),
                        unsupported_filters: BTreeMap::new(),
                    };
                    SearchResponse {
                        query: normalized_queries.get(index).cloned().unwrap_or_default(),
                        queries: Vec::new(),
                        requested_filters: json!({}),
                        applied_filters: json!({"pageno": paginated}),
                        unsupported_filters: Vec::new(),
                        per_query: Vec::new(),
                        results: Vec::new(),
                        page_size: PAGE_SIZE,
                        has_more: false,
                        total_available: 0,
                        engines: EnginesSummary::default(),
                        duplicates: 0,
                        diagnostics: diagnostics.clone(),
                        timings: SearchTimings::default(),
                        cache_status: "miss".to_string(),
                        stale: false,
                        from_cache: false,
                        research: None,
                        warnings: vec!["Invalid search response".to_string()],
                        error: Some("Invalid search response".to_string()),
                    }
                })
            })
            .collect();

        let mut merged: Vec<SearchResult> = Vec::new();
        let mut per_query = Vec::new();
        let mut warnings: Vec<String> = Vec::new();
        let mut unsupported: BTreeSet<String> = BTreeSet::new();
        let mut statuses = BTreeSet::new();
        let mut stale_any = false;
        let mut all_from_cache = true;
        let mut rustxng_ms = 0_u64;
        let mut cache_ms = 0_u64;
        let mut total_available = 0_usize;
        let mut has_more = false;
        let mut duplicates = 0_usize;
        let mut q_engines: Vec<EnginesSummary> = Vec::new();
        let mut first_error: Option<String> = None;
        let mut all_errors = true;
        let requested_filters = responses
            .first()
            .map(|response| response.requested_filters.clone())
            .unwrap_or_else(|| {
                requested_filters_json(&categories, &engines, &language, &time_range, safesearch)
            });
        let applied_filters = responses
            .first()
            .map(|response| response.applied_filters.clone())
            .unwrap_or_else(|| json!({"pageno": paginated}));
        for (index, response) in responses.iter().enumerate() {
            let mut response_results = response.results.clone();
            response_results.sort_by(|a, b| a.rank.cmp(&b.rank));
            for (position, mut item) in response_results.into_iter().enumerate() {
                item.query_index = index;
                item.rank = position + 1;
                merged.push(item);
            }
            for warning in &response.warnings {
                if !warnings.contains(warning) {
                    warnings.push(warning.clone());
                }
            }
            unsupported.extend(response.unsupported_filters.iter().cloned());
            statuses.insert(response.cache_status.clone());
            stale_any |= response.stale;
            all_from_cache &= response.from_cache;
            rustxng_ms = rustxng_ms.max(response.timings.rustxng_ms);
            cache_ms = cache_ms.max(response.timings.cache_ms);
            total_available += response.total_available;
            has_more |= response.has_more;
            duplicates += response.duplicates;
            q_engines.push(response.engines.clone());
            if response.error.is_none() {
                all_errors = false;
            } else if first_error.is_none() {
                first_error = response.error.clone();
            }
            let query = normalized_queries.get(index).cloned().unwrap_or_default();
            if let Some(existing) = response.per_query.first() {
                let mut item = existing.clone();
                item.query_index = index;
                item.query = query;
                item.result_count = response_results_count(response);
                per_query.push(item);
            } else {
                per_query.push(PerQueryResult {
                    query_index: index,
                    query,
                    result_count: response_results_count(response),
                    timings: response.timings.clone(),
                    diagnostics: response.diagnostics.clone(),
                    warnings: response.warnings.clone(),
                    cache_status: response.cache_status.clone(),
                    stale: response.stale,
                    error: response.error.clone(),
                });
            }
        }
        merged.sort_by(|a, b| {
            a.query_index
                .cmp(&b.query_index)
                .then_with(|| a.rank.cmp(&b.rank))
        });
        if ignored_queries > 0 {
            warnings.push(format!(
                "Batch limited to {MAX_CONCURRENT_QUERIES} concurrent queries; {ignored_queries} additional query(s) were ignored."
            ));
        }
        let cache_status = if statuses.len() == 1 {
            statuses
                .into_iter()
                .next()
                .unwrap_or_else(|| "miss".to_string())
        } else if statuses.is_empty() {
            "miss".to_string()
        } else {
            "mixed".to_string()
        };
        let total_results = merged.len();
        let diagnostics = batch_diagnostics(&per_query, total_results);
        let timing = SearchTimings {
            cache_ms,
            rustxng_ms,
            total_ms: started.elapsed().as_millis() as u64,
        };
        let engines = merged_engines(&q_engines);
        let response = SearchResponse {
            query: normalized_queries.first().cloned().unwrap_or_default(),
            queries: normalized_queries,
            requested_filters,
            applied_filters,
            unsupported_filters: unsupported.into_iter().collect(),
            per_query,
            results: merged,
            page_size: PAGE_SIZE,
            has_more,
            total_available,
            engines,
            duplicates,
            diagnostics,
            timings: timing,
            cache_status,
            stale: stale_any,
            from_cache: all_from_cache && !responses.is_empty(),
            research: None,
            warnings,
            error: if all_errors { first_error } else { None },
        };
        serde_json::to_value(response).unwrap_or(Value::Null)
    }
}

fn response_results_count(response: &SearchResponse) -> usize {
    response.results.len()
}
