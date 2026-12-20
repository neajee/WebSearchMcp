use crate::state::AppState;
use crate::util::json_no_store;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use futures::future::join_all;
use serde_json::json;
use std::ffi::CString;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use websearch_fetch::probe_obscura_endpoint;
use websearch_search::RustXngClient;

pub async fn console_page(State(state): State<Arc<AppState>>) -> Response {
    let path = &state.config.console_html;
    let candidates = [
        path.clone(),
        Path::new("frontend/dist/index.html").to_path_buf(),
        Path::new("/opt/websearch/index.html").to_path_buf(),
    ];
    for candidate in candidates {
        if let Ok(html) = tokio::fs::read_to_string(&candidate).await {
            let mut response = Html(html).into_response();
            response
                .headers_mut()
                .insert("Cache-Control", "no-store".parse().unwrap());
            return response;
        }
    }
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Html("<!doctype html><meta charset=utf-8><title>WebSearch</title><p>WebSearch console is not built. Run npm run build in frontend/.</p>"),
    )
        .into_response()
}

pub async fn healthz(State(state): State<Arc<AppState>>) -> Response {
    let database_ok = state.db.health_check().await;

    let rustxng_started = Instant::now();
    let rustxng_check = check_rustxng(&state.search.rustxng).await;
    let rustxng_latency = rustxng_started.elapsed().as_millis() as u64;

    let obscura_check = check_obscura(&state).await;

    let disk_check = disk_usage(
        state
            .config
            .database_path
            .parent()
            .unwrap_or_else(|| Path::new("/")),
    );

    let healthy = database_ok
        && rustxng_check
            .get("status")
            .and_then(|value| value.as_str())
            .map(|value| value == "ok")
            .unwrap_or(false)
        && obscura_check
            .get("status")
            .and_then(|value| value.as_str())
            .map(|value| matches!(value, "ok" | "disabled"))
            .unwrap_or(false)
        && obscura_check
            .get("resident")
            .and_then(|value| value.get("status"))
            .and_then(|value| value.as_str())
            .map(|value| matches!(value, "ok" | "not_configured" | "disabled"))
            .unwrap_or(true)
        && disk_check
            .get("status")
            .and_then(|value| value.as_str())
            .map(|value| value == "ok")
            .unwrap_or(false);

    let payload = json!({
        "status": if healthy { "ok" } else if database_ok { "degraded" } else { "unhealthy" },
        "service": "WebSearch",
        "timestamp": Utc::now().to_rfc3339(),
        "checks": {
            "database": {
                "status": if database_ok { "ok" } else { "unavailable" },
                "backend": state.db.backend_name(),
            },
            "rustxng": {
                "status": rustxng_check.get("status").cloned().unwrap_or(json!("unavailable")),
                "latency_ms": rustxng_latency,
                "error_type": rustxng_check.get("error_type").cloned(),
            },
            "obscura": obscura_check,
            "disk": disk_check,
        }
    });
    let status = if database_ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(payload)).into_response()
}

pub async fn cache_health(State(state): State<Arc<AppState>>) -> Response {
    json_no_store(json!({
        "engines": state.db.engine_health().await,
        "proxies": state.db.proxy_health().await,
    }))
}

async fn check_rustxng(client: &RustXngClient) -> serde_json::Value {
    match client.healthz().await {
        Ok(()) => json!({"status": "ok"}),
        Err(error) => {
            json!({"status": "unavailable", "error_type": error.split(':').next().unwrap_or("Error")})
        }
    }
}

async fn check_obscura(state: &Arc<AppState>) -> serde_json::Value {
    if !state.config.render_enabled {
        return json!({"status": "disabled"});
    }
    let started = Instant::now();
    let binary = state.config.obscura_bin.clone();
    let version = tokio::task::spawn_blocking(move || {
        std::process::Command::new(binary).arg("--version").output()
    })
    .await
    .ok()
    .and_then(Result::ok)
    .filter(|output| output.status.success())
    .map(|output| {
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .chars()
            .take(120)
            .collect::<String>()
    });
    let binary_ok = version.is_some();
    let mut result = json!({
        "status": if binary_ok { "ok" } else { "unavailable" },
        "latency_ms": started.elapsed().as_millis() as u64,
    });
    if let Some(version) = &version {
        result["version"] = json!(version);
    } else {
        result["error_type"] = json!("BinaryNotFound");
    }

    let mut services: Vec<(String, String)> = Vec::new();
    if !state.config.obscura_mcp_url.is_empty() {
        services.push((
            "browser_mcp".to_string(),
            state.config.obscura_mcp_url.clone(),
        ));
    }
    for (index, endpoint) in state.config.obscura_render_urls.iter().enumerate() {
        services.push((format!("renderer_{index}"), endpoint.clone()));
    }
    if services.is_empty() {
        result["resident"] = json!({"status": "not_configured"});
        return result;
    }
    let names: Vec<String> = services.iter().map(|(name, _)| name.clone()).collect();
    let checks = join_all(services.iter().map(|(_, endpoint)| async move {
        let endpoint = endpoint.clone();
        tokio::spawn(
            async move { probe_obscura_endpoint(&endpoint, Duration::from_millis(800)).await },
        )
        .await
        .unwrap_or((false, 0))
    }))
    .await;
    let mut service_map = serde_json::Map::new();
    let mut all_ok = true;
    for (name, (ok, latency)) in names.into_iter().zip(checks.into_iter()) {
        if !ok {
            all_ok = false;
        }
        service_map.insert(
            name,
            json!({"status": if ok { "ok" } else { "unavailable" }, "latency_ms": latency}),
        );
    }
    result["resident"] = json!({
        "status": if all_ok { "ok" } else { "degraded" },
        "services": service_map,
    });
    result
}

fn disk_usage(path: &Path) -> serde_json::Value {
    let Ok(path_c) = CString::new(path.to_string_lossy().as_bytes()) else {
        return json!({"status": "unavailable", "error_type": "InvalidPath"});
    };
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let code = unsafe { libc::statvfs(path_c.as_ptr(), &mut stat) };
    if code != 0 {
        return json!({"status": "unavailable", "error_type": "StatvfsFailed"});
    }
    let total = stat.f_blocks as u64 * stat.f_frsize as u64;
    let free = stat.f_bavail as u64 * stat.f_frsize as u64;
    let used = total.saturating_sub(free);
    let used_percent = if total > 0 {
        (100.0 * used as f64 / total as f64 * 10.0).round() / 10.0
    } else {
        0.0
    };
    json!({
        "status": if used_percent < 92.0 { "ok" } else { "degraded" },
        "total_bytes": total,
        "free_bytes": free,
        "used_percent": used_percent,
    })
}
