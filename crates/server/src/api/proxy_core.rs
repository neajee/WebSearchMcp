use crate::state::AppState;
use crate::util::{json_error, json_no_store, same_origin};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::sync::Arc;
use std::time::Duration;
use url::Url;
use websearch_core::proxy::{
    load_subscriptions, provider_keys, reload_request_path, save_subscriptions as save_subscriptions_file, status_path,
    ProxySubscription, PROXY_CORE_API_SECRET,
};

fn core_client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(4))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

async fn core_get(port: u16, path: &str) -> Result<Value, String> {
    let response = core_client()
        .get(format!("http://127.0.0.1:{port}{path}"))
        .header(header::AUTHORIZATION, format!("Bearer {PROXY_CORE_API_SECRET}"))
        .send()
        .await
        .map_err(|error| format!("proxy core API unavailable: {error}"))?;
    if !response.status().is_success() {
        return Err(format!("proxy core API returned HTTP {}", response.status()));
    }
    response.json::<Value>().await.map_err(|error| error.to_string())
}

fn read_apply_status(data_dir: &std::path::Path) -> Value {
    let path = status_path(data_dir);
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or_else(|| json!({"status": "unknown", "updated_at": null, "error": null}))
}

async fn provider_summaries(port: u16) -> HashMap<String, Value> {
    let mut result = HashMap::new();
    let Ok(value) = core_get(port, "/providers/proxies").await else {
        return result;
    };
    let Some(providers) = value.get("providers").and_then(Value::as_object) else {
        return result;
    };
    for (key, item) in providers {
        let node_count = item
            .get("proxies")
            .and_then(Value::as_array)
            .map(Vec::len)
            .unwrap_or(0);
        result.insert(
            key.clone(),
            json!({
                "node_count": node_count,
                "updated_at": item.get("updatedAt").and_then(Value::as_str),
                "vehicle_type": item.get("vehicleType").and_then(Value::as_str).unwrap_or(""),
                "subscription_info": item.get("subscriptionInfo").cloned().unwrap_or(Value::Null),
            }),
        );
    }
    result
}

pub async fn list_subscriptions(State(state): State<Arc<AppState>>) -> Response {
    let data_dir = state.config.proxy_core_data_dir.clone();
    let subscriptions = load_subscriptions(&data_dir);
    let keys = provider_keys(&subscriptions);
    let providers = provider_summaries(state.config.proxy_core_api_port).await;
    let core_reachable = core_get(state.config.proxy_core_api_port, "/proxies")
        .await
        .is_ok();
    let items: Vec<Value> = subscriptions
        .iter()
        .zip(keys.iter())
        .map(|(item, key)| {
            let provider = providers.get(key);
            json!({
                "name": item.name,
                "url": item.url,
                "enabled": item.enabled,
                "provider_key": key,
                "node_count": provider.and_then(|value| value.get("node_count")).and_then(Value::as_u64).unwrap_or(0),
                "updated_at": provider.and_then(|value| value.get("updated_at")).cloned().unwrap_or(Value::Null),
            })
        })
        .collect();
    json_no_store(json!({
        "subscriptions": items,
        "core": {
            "active": core_reachable,
            "reachable": core_reachable,
            "port": state.config.proxy_core_port,
            "api_port": state.config.proxy_core_api_port,
            "data_dir": data_dir.to_string_lossy(),
            "config_path": websearch_core::proxy::core_config_path(&data_dir).to_string_lossy(),
            "reload_pending": reload_request_path(&data_dir).exists(),
            "apply": read_apply_status(&data_dir),
        }
    }))
}

fn validate_subscriptions(value: &Value) -> Result<Vec<ProxySubscription>, String> {
    let items = value
        .get("subscriptions")
        .and_then(Value::as_array)
        .ok_or_else(|| "subscriptions must be a list".to_string())?;
    if items.is_empty() {
        return Err("至少保留一个代理订阅".to_string());
    }
    if items.len() > 30 {
        return Err("代理订阅最多 30 个".to_string());
    }
    let mut output = Vec::new();
    let mut names = BTreeSet::new();
    let mut enabled_count = 0usize;
    for (index, item) in items.iter().enumerate() {
        let raw_name = item.get("name").and_then(Value::as_str).unwrap_or("").trim();
        let name = if raw_name.is_empty() {
            format!("sub{}", index + 1)
        } else {
            raw_name.chars().take(80).collect::<String>()
        };
        if !names.insert(name.clone()) {
            return Err(format!("订阅名称重复：{name}"));
        }
        let raw_url = item.get("url").and_then(Value::as_str).unwrap_or("").trim();
        if raw_url.is_empty() {
            return Err(format!("订阅「{name}」缺少 URL"));
        }
        if raw_url.len() > 4096 {
            return Err(format!("订阅「{name}」URL 过长"));
        }
        let parsed = Url::parse(raw_url).map_err(|_| format!("订阅「{name}」URL 无效"))?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return Err(format!("订阅「{name}」必须是 http/https URL"));
        }
        let enabled = item.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        if enabled {
            enabled_count += 1;
        }
        output.push(ProxySubscription {
            name,
            url: raw_url.to_string(),
            enabled,
        });
    }
    if enabled_count == 0 {
        return Err("至少启用一个代理订阅".to_string());
    }
    Ok(output)
}

pub async fn save_subscriptions(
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
    let subscriptions = match validate_subscriptions(&value) {
        Ok(items) => items,
        Err(message) => return json_error(&message, StatusCode::BAD_REQUEST),
    };
    let data_dir = state.config.proxy_core_data_dir.clone();
    if let Err(error) = save_subscriptions_file(&data_dir, &subscriptions) {
        return json_error(&format!("保存订阅失败：{error}"), StatusCode::INTERNAL_SERVER_ERROR);
    }
    if let Err(error) = fs::write(reload_request_path(&data_dir), b"reload") {
        return json_error(&format!("触发代理核心重载失败：{error}"), StatusCode::INTERNAL_SERVER_ERROR);
    }
    (
        StatusCode::ACCEPTED,
        Json(json!({"status": "pending", "count": subscriptions.len()})),
    )
        .into_response()
}

pub async fn refresh_subscriptions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    if !same_origin(&headers) {
        return json_error("Same-origin request required", StatusCode::FORBIDDEN);
    }
    let data_dir = state.config.proxy_core_data_dir.clone();
    let subscriptions = load_subscriptions(&data_dir);
    if !subscriptions.iter().any(|item| item.enabled) {
        return json_error("至少启用一个代理订阅", StatusCode::BAD_REQUEST);
    }
    if let Err(error) = fs::write(reload_request_path(&data_dir), b"reload") {
        return json_error(&format!("触发代理核心重载失败：{error}"), StatusCode::INTERNAL_SERVER_ERROR);
    }
    (StatusCode::ACCEPTED, Json(json!({"status": "pending"}))).into_response()
}

fn group_label(name: &str) -> &'static str {
    match name {
        "search-sg" => "狮城 IP 组",
        "search-jp" => "日本 IP 组",
        "search-eu" => "欧盟 IP 组",
        "search-us" => "美国 IP 组",
        "search-hk" => "香港 IP 组",
        "search-default" => "通用抓取组",
        _ => "其他分组",
    }
}

fn group_rank(name: &str) -> usize {
    match name {
        "search-sg" => 0,
        "search-jp" => 1,
        "search-eu" => 2,
        "search-us" => 3,
        "search-hk" => 4,
        "search-default" => 5,
        _ => 9,
    }
}

pub async fn list_groups(State(state): State<Arc<AppState>>) -> Response {
    let port = state.config.proxy_core_api_port;
    let proxies_value = match core_get(port, "/proxies").await {
        Ok(value) => value,
        Err(error) => {
            return json_error(
                &format!("代理核心不可用：{error}"),
                StatusCode::SERVICE_UNAVAILABLE,
            )
        }
    };
    let Some(proxies) = proxies_value.get("proxies").and_then(Value::as_object) else {
        return json_error("代理核心返回了无效的 proxies 数据", StatusCode::BAD_GATEWAY);
    };
    let providers_value = core_get(port, "/providers/proxies")
        .await
        .unwrap_or(Value::Null);
    let providers_obj = providers_value.get("providers").and_then(Value::as_object);
    let mut node_provider: HashMap<String, String> = HashMap::new();
    let mut providers = Vec::new();
    if let Some(providers_map) = providers_obj {
        for (key, item) in providers_map {
            let nodes = item
                .get("proxies")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            for node in &nodes {
                if let Some(name) = node
                    .get("name")
                    .and_then(Value::as_str)
                    .or_else(|| node.as_str())
                {
                    node_provider.insert(name.to_string(), key.clone());
                }
            }
            providers.push(json!({
                "name": key,
                "vehicle_type": item.get("vehicleType").and_then(Value::as_str).unwrap_or(""),
                "node_count": nodes.len(),
                "updated_at": item.get("updatedAt").and_then(Value::as_str),
                "subscription_info": item.get("subscriptionInfo").cloned().unwrap_or(Value::Null),
            }));
        }
    }
    providers.sort_by(|a, b| {
        a.get("name")
            .and_then(Value::as_str)
            .cmp(&b.get("name").and_then(Value::as_str))
    });

    let mut groups: Vec<(usize, Value)> = Vec::new();
    for (name, value) in proxies {
        if !name.starts_with("search-") {
            continue;
        }
        let Some(members) = value.get("all").and_then(Value::as_array) else {
            continue;
        };
        let mut nodes = Vec::new();
        for member in members {
            let Some(node_name) = member.as_str() else {
                continue;
            };
            let info = proxies.get(node_name);
            let alive = info
                .and_then(|node| node.get("alive"))
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let delay_ms = info
                .and_then(|node| node.get("history"))
                .and_then(Value::as_array)
                .and_then(|history| history.last())
                .and_then(|item| item.get("delay"))
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let node_type = info
                .and_then(|node| node.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("");
            nodes.push(json!({
                "name": node_name,
                "type": node_type,
                "alive": alive,
                "delay_ms": delay_ms,
                "provider": node_provider.get(node_name).cloned(),
            }));
        }
        let group_type = value
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("LoadBalance");
        let strategy = if group_type.eq_ignore_ascii_case("LoadBalance") {
            "consistent-hashing"
        } else {
            ""
        };
        groups.push((
            group_rank(name),
            json!({
                "name": name,
                "label": group_label(name),
                "type": group_type,
                "strategy": strategy,
                "now": value.get("now").and_then(Value::as_str),
                "member_count": nodes.len(),
                "nodes": nodes,
            }),
        ));
    }
    groups.sort_by_key(|(rank, _)| *rank);
    let groups: Vec<Value> = groups.into_iter().map(|(_, value)| value).collect();
    json_no_store(json!({
        "groups": groups,
        "providers": providers,
        "core": {
            "api_port": port,
            "reachable": true,
            "apply": read_apply_status(&state.config.proxy_core_data_dir),
        }
    }))
}
