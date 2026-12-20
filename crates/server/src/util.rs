use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

pub fn json_error(message: &str, status: StatusCode) -> Response {
    let mut response = (status, Json(json!({"error": message}))).into_response();
    response
        .headers_mut()
        .insert("Cache-Control", "no-store".parse().unwrap());
    response
}

pub fn json_no_store(value: Value) -> Response {
    let mut response = Json(value).into_response();
    response
        .headers_mut()
        .insert("Cache-Control", "no-store".parse().unwrap());
    response
}

pub fn same_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get("origin").and_then(|value| value.to_str().ok()) else {
        return false;
    };
    let Ok(parsed) = url::Url::parse(origin) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let forwarded_host = headers
        .get("x-forwarded-host")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let host = forwarded_host.or_else(|| {
        headers
            .get("host")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string)
    });
    let Some(host) = host else { return false };
    let forwarded_scheme = headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .unwrap_or(parsed.scheme());
    let expected = format!("{}://{}", forwarded_scheme, host);
    let Ok(expected) = url::Url::parse(&expected) else {
        return false;
    };
    parsed.scheme() == expected.scheme()
        && parsed.host_str() == expected.host_str()
        && parsed.port_or_known_default() == expected.port_or_known_default()
}

pub fn query_param(
    params: &std::collections::HashMap<String, String>,
    key: &str,
    default: &str,
) -> String {
    params
        .get(key)
        .cloned()
        .unwrap_or_else(|| default.to_string())
}

pub fn query_i64(
    params: &std::collections::HashMap<String, String>,
    key: &str,
    default: i64,
) -> Result<i64, String> {
    match params.get(key) {
        Some(value) if !value.trim().is_empty() => value
            .trim()
            .parse::<i64>()
            .map_err(|_| "Invalid pagination values".to_string()),
        _ => Ok(default),
    }
}
