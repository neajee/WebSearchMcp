use crate::state::AppState;
use crate::util::{json_error, json_no_store, query_i64, query_param, same_origin};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use websearch_core::models::LogsResponse;

pub async fn list_cache(
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let limit = match query_i64(&params, "limit", 10) {
        Ok(value) => value.clamp(1, 500),
        Err(message) => return json_error(&message, StatusCode::BAD_REQUEST),
    };
    let offset = match query_i64(&params, "offset", 0) {
        Ok(value) => value.max(0),
        Err(message) => return json_error(&message, StatusCode::BAD_REQUEST),
    };
    let query = query_param(&params, "q", "");
    let status = query_param(&params, "status", "all");
    let category = query_param(&params, "category", "");
    let engine = query_param(&params, "engine", "");
    let language = query_param(&params, "language", "");
    let time_range = query_param(&params, "time_range", "");
    let hit_type = query_param(&params, "hit_type", "");
    let sort = query_param(&params, "sort", "recent");
    let data = state
        .db
        .list_entries(
            &query,
            &status,
            &category,
            &engine,
            &language,
            &time_range,
            &hit_type,
            &sort,
            limit,
            offset,
        )
        .await;
    json_no_store(serde_json::to_value(data).unwrap_or(Value::Null))
}

pub async fn cache_detail(
    State(state): State<Arc<AppState>>,
    Path(cache_key): Path<String>,
) -> Response {
    match state.db.get_entry(&cache_key).await {
        Some(detail) => json_no_store(serde_json::to_value(detail).unwrap_or(Value::Null)),
        None => json_error("Cache entry not found", StatusCode::NOT_FOUND),
    }
}

pub async fn mutate_cache(
    method: Method,
    State(state): State<Arc<AppState>>,
    Path(cache_key): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !same_origin(&headers) {
        return json_error("Same-origin request required", StatusCode::FORBIDDEN);
    }
    if method == Method::DELETE {
        let deleted = state
            .db
            .delete_entries(std::slice::from_ref(&cache_key))
            .await;
        return json_no_store(serde_json::json!({"deleted": deleted}));
    }
    let Ok(value) = serde_json::from_slice::<Value>(&body) else {
        return json_error("Invalid request body", StatusCode::BAD_REQUEST);
    };
    if let Some(pinned) = value.get("pinned").and_then(Value::as_bool) {
        match state.db.set_pinned(&cache_key, pinned).await {
            Ok(updated) => {
                let status = if updated {
                    StatusCode::OK
                } else {
                    StatusCode::NOT_FOUND
                };
                return (status, Json(serde_json::json!({"updated": updated}))).into_response();
            }
            Err(message) => return json_error(&message, StatusCode::SERVICE_UNAVAILABLE),
        }
    }
    if let Some(ttl) = value.get("ttl_seconds").and_then(Value::as_i64) {
        match state.db.set_ttl(&cache_key, ttl).await {
            Ok(updated) => {
                let status = if updated {
                    StatusCode::OK
                } else {
                    StatusCode::NOT_FOUND
                };
                return (status, Json(serde_json::json!({"updated": updated}))).into_response();
            }
            Err(message) => return json_error(&message, StatusCode::SERVICE_UNAVAILABLE),
        }
    }
    json_error("Expected pinned or ttl_seconds", StatusCode::BAD_REQUEST)
}

pub async fn refresh_cache(
    State(state): State<Arc<AppState>>,
    Path(cache_key): Path<String>,
    headers: HeaderMap,
) -> Response {
    if !same_origin(&headers) {
        return json_error("Same-origin request required", StatusCode::FORBIDDEN);
    }
    let Some(item) = state.db.get_entry(&cache_key).await else {
        return json_error("Cache entry not found", StatusCode::NOT_FOUND);
    };
    let filters = item.filters;
    let categories = filters
        .get("categories")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .filter(|items| !items.is_empty())
        .or_else(|| {
            filters
                .get("category")
                .and_then(Value::as_str)
                .map(|value| {
                    value
                        .split(',')
                        .map(str::trim)
                        .filter(|part| !part.is_empty())
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                })
                .filter(|items| !items.is_empty())
        });
    let engines = filters
        .get("engines")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect::<Vec<_>>()
        });
    let mode_options = websearch_search::SearchModeOptions::parse(&filters).unwrap_or_default();
    let result = state
        .search
        .web_search_with_mode(
            &item.entry.query,
            categories,
            engines,
            filters.get("pageno").and_then(Value::as_i64).unwrap_or(1),
            filters
                .get("time_range")
                .and_then(Value::as_str)
                .map(str::to_string),
            filters
                .get("language")
                .and_then(Value::as_str)
                .map(str::to_string),
            filters
                .get("safesearch")
                .and_then(Value::as_i64)
                .unwrap_or(0),
            mode_options,
        )
        .await;
    json_no_store(result)
}

pub async fn cache_actions(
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
    let action = value.get("action").and_then(Value::as_str).unwrap_or("");
    let count = match action {
        "delete" => {
            let keys: Vec<String> = value
                .get("keys")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .take(200)
                        .collect()
                })
                .unwrap_or_default();
            state.db.delete_entries(&keys).await
        }
        "clear_expired" => state.db.clear_expired().await,
        "clear_all" => state.db.clear_all().await,
        _ => return json_error("Unknown cache action", StatusCode::BAD_REQUEST),
    };
    let _ = state
        .db
        .set_meta("last_cleanup_at", &chrono::Utc::now().to_rfc3339())
        .await;
    let _ = state
        .db
        .set_meta("last_cleanup_count", &count.to_string())
        .await;
    let _ = state
        .db
        .set_meta(
            "last_cleanup_trigger",
            if action == "clear_expired" {
                "expired"
            } else {
                action
            },
        )
        .await;
    json_no_store(serde_json::json!({"deleted": count}))
}

pub async fn export_cache(
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let format = query_param(&params, "format", "json").to_lowercase();
    let entries = state.db.export_entries().await;
    if format == "csv" {
        let fields = [
            "cache_key",
            "payload",
            "filters",
            "cached_at",
            "expires_at",
            "exact_hits",
            "similar_hits",
            "last_hit_at",
            "last_hit_type",
            "pinned",
            "ttl_seconds",
        ];
        let mut output = String::new();
        output.push_str(&fields.join(","));
        output.push('\n');
        for entry in entries {
            let row: Vec<String> = fields
                .iter()
                .map(|field| {
                    csv_escape(&match entry.get(*field) {
                        Some(Value::String(value)) => value.clone(),
                        Some(value) => value.to_string(),
                        None => String::new(),
                    })
                })
                .collect();
            output.push_str(&row.join(","));
            output.push('\n');
        }
        let mut response = (
            [
                (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=search-cache.csv",
                ),
            ],
            output,
        )
            .into_response();
        response
            .headers_mut()
            .insert("Cache-Control", "no-store".parse().unwrap());
        return response;
    }
    if format != "json" {
        return json_error("format must be json or csv", StatusCode::BAD_REQUEST);
    }
    let mut response = Json(entries).into_response();
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        "attachment; filename=search-cache.json".parse().unwrap(),
    );
    response
}

fn csv_escape(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\n') || value.contains('\r') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

pub async fn fetch_records(
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let limit = match query_i64(&params, "limit", 50) {
        Ok(value) => value.clamp(1, 500),
        Err(message) => return json_error(&message, StatusCode::BAD_REQUEST),
    };
    let offset = match query_i64(&params, "offset", 0) {
        Ok(value) => value.max(0),
        Err(message) => return json_error(&message, StatusCode::BAD_REQUEST),
    };
    let query = query_param(&params, "q", "");
    let status = query_param(&params, "status", "all");
    let (total, mut items) = state.db.list_fetches(&query, &status, limit, offset).await;
    for item in &mut items {
        if item.proxy_route.is_none() && item.proxy_port.is_some() {
            let (_, label) = websearch_core::proxy::resolve_proxy_route(&item.url);
            item.proxy_route = Some(label.to_string());
        }
    }
    json_no_store(serde_json::json!({"total": total, "items": items}))
}

pub async fn service_logs(
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let limit = match query_i64(&params, "limit", 100) {
        Ok(value) => value.clamp(1, 500),
        Err(message) => return json_error(&message, StatusCode::BAD_REQUEST),
    };
    let offset = match query_i64(&params, "offset", 0) {
        Ok(value) => value.max(0),
        Err(message) => return json_error(&message, StatusCode::BAD_REQUEST),
    };
    let level = query_param(&params, "level", "");
    let query = query_param(&params, "q", "");
    let data: LogsResponse = state.db.list_logs(&level, &query, limit, offset).await;
    json_no_store(serde_json::to_value(data).unwrap_or(Value::Null))
}
