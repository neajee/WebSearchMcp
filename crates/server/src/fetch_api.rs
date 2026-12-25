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
use websearch_fetch::FetchMethod;

const DEFAULT_FETCH_MAX_CHARS: usize = 12_000;
const MAX_FETCH_URLS: usize = 20;

#[derive(Clone)]
struct FetchTarget {
    url: String,
    max_chars: usize,
    max_tokens: Option<usize>,
    method: FetchMethod,
}

fn parse_method(value: &str) -> Result<FetchMethod, String> {
    FetchMethod::parse(value).ok_or_else(|| {
        "method must be one of auto, http, obscura, read_page, scrape_page, parallel, firecrawl, context"
            .to_string()
    })
}

fn method_argument(arguments: &Value) -> Result<Option<FetchMethod>, String> {
    let value = arguments
        .get("method")
        .or_else(|| arguments.get("mode"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    value.map(parse_method).transpose()
}

fn parse_fetch_targets(arguments: &Value) -> Result<Vec<FetchTarget>, String> {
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
    let global_method = method_argument(arguments)?;
    let default_method = global_method.unwrap_or(if global_render {
        FetchMethod::Obscura
    } else {
        FetchMethod::Auto
    });
    let url_value = arguments.get("url").cloned().unwrap_or(Value::Null);
    let mut raw: Vec<(String, Option<usize>, Option<usize>, FetchMethod)> = Vec::new();
    match url_value {
        Value::String(url) => raw.push((url, None, None, default_method)),
        Value::Array(items) => {
            for item in items.iter().take(MAX_FETCH_URLS) {
                match item {
                    Value::String(url) => raw.push((url.clone(), None, None, default_method)),
                    Value::Object(map) => {
                        let Some(url) = map.get("url").and_then(Value::as_str) else {
                            continue;
                        };
                        let inline_method = map
                            .get("method")
                            .or_else(|| map.get("mode"))
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|value| !value.is_empty())
                            .map(parse_method)
                            .transpose()?;
                        let inline_render = map.get("render").and_then(Value::as_bool);
                        let method = inline_method.unwrap_or_else(|| match inline_render {
                            Some(true) => FetchMethod::Obscura,
                            Some(false) => global_method.unwrap_or(FetchMethod::Auto),
                            None => default_method,
                        });
                        raw.push((
                            url.to_string(),
                            map.get("max_chars")
                                .and_then(Value::as_u64)
                                .map(|value| value as usize),
                            map.get("max_tokens")
                                .and_then(Value::as_u64)
                                .map(|value| value as usize),
                            method,
                        ));
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    let targets: Vec<FetchTarget> = raw
        .into_iter()
        .enumerate()
        .filter(|(_, (url, _, _, _))| !url.trim().is_empty())
        .map(
            |(index, (url, inline_limit, inline_tokens, method))| FetchTarget {
                url,
                max_chars: inline_limit
                    .or_else(|| per_url_limits.get(index).copied().flatten())
                    .or(global_max_chars)
                    .unwrap_or(DEFAULT_FETCH_MAX_CHARS),
                max_tokens: inline_tokens
                    .or_else(|| per_url_token_limits.get(index).copied().flatten())
                    .or(global_max_tokens),
                method,
            },
        )
        .collect();
    Ok(targets)
}

fn explicit_route_label(method: FetchMethod) -> Option<&'static str> {
    match method {
        FetchMethod::ReadPage | FetchMethod::ScrapePage => Some("RustXNG 直连"),
        FetchMethod::Parallel => Some("Parallel MCP"),
        FetchMethod::Firecrawl => Some("Firecrawl MCP"),
        FetchMethod::Context => Some("Context.dev MCP"),
        FetchMethod::Auto | FetchMethod::Http | FetchMethod::Obscura => None,
    }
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
        .fetch_with_method(
            &target.url,
            Some(target.max_chars),
            target.method,
            target.max_tokens,
        )
        .await
    {
        Ok(outcome) => {
            let ms = started.elapsed().as_millis() as i64;
            let (_, route_label) = websearch_core::proxy::resolve_proxy_route(&outcome.url);
            let proxy_route = match outcome.method.as_str() {
                "read_page" | "scrape_page" => Some("RustXNG 直连".to_string()),
                "parallel" => Some("Parallel MCP".to_string()),
                "firecrawl" => Some("Firecrawl MCP".to_string()),
                "context" => Some("Context.dev MCP".to_string()),
                _ => outcome.proxy_port.as_ref().map(|_| route_label.to_string()),
            };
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
            let explicit_route = explicit_route_label(target.method);
            let proxy_port = if explicit_route.is_some() {
                None
            } else {
                state.fetch.error_proxy_port_hint()
            };
            let (_, route_label) = websearch_core::proxy::resolve_proxy_route(&target.url);
            let proxy_route = match explicit_route {
                Some(label) => Some(label.to_string()),
                None => proxy_port.as_ref().map(|_| route_label.to_string()),
            };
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

pub async fn run_fetch_batch(
    state: &Arc<AppState>,
    arguments: &Value,
) -> Result<BatchFetchResponse, String> {
    let started = Instant::now();
    let targets = parse_fetch_targets(arguments)?;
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
    Ok(BatchFetchResponse {
        results: results.into_iter().map(|(_, result)| result).collect(),
        batch_total_ms: started.elapsed().as_millis() as i64,
    })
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
    let targets = match parse_fetch_targets(&value) {
        Ok(targets) => targets,
        Err(message) => return json_error(&message, StatusCode::BAD_REQUEST),
    };
    if targets.is_empty() {
        return json_error("url is required", StatusCode::BAD_REQUEST);
    }
    let response = match run_fetch_batch(&state, &value).await {
        Ok(response) => response,
        Err(message) => return json_error(&message, StatusCode::BAD_REQUEST),
    };
    (StatusCode::OK, Json(response)).into_response()
}
