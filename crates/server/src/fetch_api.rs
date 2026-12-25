use crate::state::AppState;
use crate::util::{json_error, same_origin};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use futures::StreamExt;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Instant;
use websearch_core::models::{BatchFetchResponse, FetchItemResponse};

const DEFAULT_FETCH_MAX_CHARS: usize = 12_000;
const MAX_FETCH_URLS: usize = 10;

#[derive(Clone)]
struct FetchTarget {
    url: String,
    max_chars: usize,
    max_tokens: Option<usize>,
    render: bool,
}

fn parse_fetch_targets(arguments: &Value) -> Vec<FetchTarget> {
    let global_max_chars = match arguments.get("max_chars") {
        Some(Value::Number(number)) => number.as_u64().map(|value| value as usize),
        _ => None,
    };
    let per_url_limits: Vec<Option<usize>> = arguments
        .get("max_chars")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| item.as_u64().map(|value| value as usize))
                .collect()
        })
        .unwrap_or_default();
    let global_max_tokens = match arguments.get("max_tokens") {
        Some(Value::Number(number)) => number.as_u64().map(|value| value as usize),
        _ => None,
    };
    let per_url_token_limits: Vec<Option<usize>> = arguments
        .get("max_tokens")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| item.as_u64().map(|value| value as usize))
                .collect()
        })
        .unwrap_or_default();
    let global_render = arguments
        .get("render")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let url_value = arguments.get("url").cloned().unwrap_or(Value::Null);
    let raw: Vec<(String, Option<usize>, Option<usize>, Option<bool>)> = match url_value {
        Value::String(url) => vec![(url, None, None, None)],
        Value::Array(items) => items
            .iter()
            .filter_map(|item| match item {
                Value::String(url) => Some((url.clone(), None, None, None)),
                Value::Object(map) => map.get("url").and_then(Value::as_str).map(|url| {
                    (
                        url.to_string(),
                        map.get("max_chars")
                            .and_then(Value::as_u64)
                            .map(|value| value as usize),
                        map.get("max_tokens")
                            .and_then(Value::as_u64)
                            .map(|value| value as usize),
                        map.get("render").and_then(Value::as_bool),
                    )
                }),
                _ => None,
            })
            .filter(|(url, _, _, _)| !url.trim().is_empty())
            .take(MAX_FETCH_URLS)
            .collect(),
        _ => Vec::new(),
    };
    raw.into_iter()
        .enumerate()
        .filter(|(_, (url, _, _, _))| !url.trim().is_empty())
        .map(
            |(index, (url, inline_limit, inline_tokens, inline_render))| FetchTarget {
                url,
                max_chars: inline_limit
                    .or_else(|| per_url_limits.get(index).copied().flatten())
                    .or(global_max_chars)
                    .unwrap_or(DEFAULT_FETCH_MAX_CHARS),
                max_tokens: inline_tokens
                    .or_else(|| per_url_token_limits.get(index).copied().flatten())
                    .or(global_max_tokens),
                render: inline_render.unwrap_or(global_render),
            },
        )
        .collect()
}

fn classify_fetch_error(error: &str) -> &'static str {
    let lower = error.to_lowercase();
    if lower.contains("timeout") || lower.contains("timed out") {
        "timeout"
    } else if lower.contains("max_fetch_bytes") || lower.contains("too large") {
        "too_large"
    } else if lower.contains("too many redirects") {
        "too_many_redirects"
    } else if lower.contains("invalid")
        || lower.contains("private")
        || lower.contains("loopback")
        || lower.contains("not allowed")
        || lower.contains("scheme")
        || lower.contains("url")
    {
        "invalid_url"
    } else {
        "fetch_failed"
    }
}

async fn fetch_one(
    state: Arc<AppState>,
    index: usize,
    target: FetchTarget,
) -> (usize, FetchItemResponse) {
    let started = Instant::now();
    match state
        .fetch
        .fetch(
            &target.url,
            Some(target.max_chars),
            target.render,
            target.max_tokens,
        )
        .await
    {
        Ok(outcome) => {
            let ms = started.elapsed().as_millis() as i64;
            let (_, route_label) = websearch_core::proxy::resolve_proxy_route(&outcome.url);
            let proxy_route = outcome.proxy_port.as_ref().map(|_| route_label.to_string());
            if outcome.cache_status != "hit" {
                state
                    .fetch
                    .record_fetch(
                        &outcome.url,
                        outcome.status,
                        ms,
                        outcome.proxy_port.as_deref(),
                        proxy_route.as_deref(),
                        None,
                    )
                    .await;
            }
            state.logger.log(
                "INFO",
                "websearch_mcp.fetch",
                "fetch completed",
                Some("fetch.completed"),
                json!({
                    "status": outcome.status,
                    "method": outcome.method,
                    "elapsed_ms": ms,
                    "truncated": outcome.truncated,
                    "max_chars": outcome.max_chars,
                }),
            );
            (
                index,
                FetchItemResponse {
                    url: outcome.url,
                    status: "ok".to_string(),
                    http_status: outcome.status,
                    title: Some(outcome.title),
                    markdown: Some(outcome.markdown),
                    method: Some(outcome.method),
                    cache_status: Some(outcome.cache_status),
                    requires_js: outcome.requires_js,
                    warning: outcome.warning,
                    cached_at: outcome.cached_at,
                    content_type: Some(outcome.content_type),
                    proxy_port: outcome.proxy_port,
                    proxy_route,
                    max_chars: outcome.max_chars,
                    max_tokens: outcome.max_tokens,
                    truncated: outcome.truncated,
                    ms,
                    error_code: None,
                    message: None,
                },
            )
        }
        Err(error) => {
            let ms = started.elapsed().as_millis() as i64;
            let error_code = classify_fetch_error(&error);
            let proxy_port = state.fetch.error_proxy_port_hint();
            let (_, route_label) = websearch_core::proxy::resolve_proxy_route(&target.url);
            let proxy_route = proxy_port.as_ref().map(|_| route_label.to_string());
            state
                .fetch
                .record_fetch(
                    &target.url,
                    None,
                    ms,
                    proxy_port.as_deref(),
                    proxy_route.as_deref(),
                    Some(error_code),
                )
                .await;
            state.logger.log(
                "ERROR",
                "websearch_mcp.fetch",
                "fetch failed",
                Some("fetch.failed"),
                json!({
                    "elapsed_ms": ms,
                    "error_type": error_code,
                    "proxy_port": proxy_port,
                    "message": error.chars().take(300).collect::<String>()
                }),
            );
            (
                index,
                FetchItemResponse {
                    url: target.url,
                    status: "error".to_string(),
                    http_status: None,
                    title: None,
                    markdown: None,
                    method: None,
                    cache_status: None,
                    requires_js: false,
                    warning: None,
                    cached_at: None,
                    content_type: None,
                    proxy_port,
                    proxy_route,
                    max_chars: target.max_chars,
                    max_tokens: target.max_tokens,
                    truncated: false,
                    ms,
                    error_code: Some(error_code.to_string()),
                    message: Some(error),
                },
            )
        }
    }
}

pub async fn run_fetch_batch(state: &Arc<AppState>, arguments: &Value) -> BatchFetchResponse {
    let started = Instant::now();
    let targets = parse_fetch_targets(arguments);
    let concurrency = state.config.fetch_concurrency.max(1);
    let results = futures::stream::iter(
        targets
            .into_iter()
            .enumerate()
            .map(|(index, target)| fetch_one(state.clone(), index, target)),
    )
    .buffer_unordered(concurrency)
    .collect::<Vec<_>>()
    .await;
    let mut results = results;
    results.sort_by_key(|(index, _)| *index);
    BatchFetchResponse {
        results: results.into_iter().map(|(_, result)| result).collect(),
        batch_total_ms: started.elapsed().as_millis() as i64,
    }
}

pub async fn fetch_batch_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !same_origin(&headers) {
        return json_error("Same-origin request required", StatusCode::FORBIDDEN);
    }
    let Ok(value) = serde_json::from_slice::<Value>(&body) else {
        return json_error("Invalid request body", StatusCode::BAD_REQUEST);
    };
    let targets = parse_fetch_targets(&value);
    if targets.is_empty() {
        return json_error("url is required", StatusCode::BAD_REQUEST);
    }
    let response = run_fetch_batch(&state, &value).await;
    (StatusCode::OK, Json(response)).into_response()
}
