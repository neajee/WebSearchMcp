use crate::state::AppState;
use crate::util::{json_error, json_no_store, same_origin};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use websearch_core::engine_catalog::bundled_engines;
use websearch_core::models::{ApplyState, EngineInfo};

fn read_overrides(path: &Path) -> BTreeMap<String, bool> {
    let mut result = BTreeMap::new();
    let Ok(text) = fs::read_to_string(path) else {
        return result;
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return result;
    };
    if let Some(engines) = value.get("engines").and_then(Value::as_object) {
        for (name, enabled) in engines {
            if let Some(enabled) = enabled.as_bool() {
                result.insert(name.clone(), enabled);
            }
        }
    }
    result
}

fn write_overrides(path: &Path, overrides: &BTreeMap<String, bool>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let value = json!({"engines": overrides});
    let temporary = path.with_extension("tmp");
    fs::write(
        &temporary,
        serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    fs::rename(&temporary, path).map_err(|e| e.to_string())
}

fn read_apply(path: &Path) -> ApplyState {
    let Ok(text) = fs::read_to_string(path) else {
        return ApplyState {
            status: "applied".to_string(),
            updated_at: None,
            error: None,
        };
    };
    serde_json::from_str::<ApplyState>(&text).unwrap_or(ApplyState {
        status: "applied".to_string(),
        updated_at: None,
        error: None,
    })
}

fn extract_categories(item: &Value) -> Vec<String> {
    item.get("categories")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(|value| match value {
                    Value::String(text) => Some(text.clone()),
                    Value::Object(map) => {
                        map.get("name").and_then(Value::as_str).map(str::to_string)
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

pub async fn list_engines(State(state): State<Arc<AppState>>) -> Response {
    let config = match state.search.rustxng.config().await {
        Ok(config) => config,
        Err(error) => {
            return json_error(
                &format!("RustXNG config is temporarily unavailable ({error})"),
                StatusCode::SERVICE_UNAVAILABLE,
            )
        }
    };
    let overrides = read_overrides(&state.config.overrides_path);
    let mut live: BTreeMap<String, (bool, Vec<String>, String)> = BTreeMap::new();
    let mut categories: BTreeSet<String> = BTreeSet::new();
    if let Some(values) = config.get("categories").and_then(Value::as_array) {
        for value in values {
            if let Some(text) = value.as_str() {
                categories.insert(text.to_string());
            }
        }
    }
    if let Some(items) = config.get("engines").and_then(Value::as_array) {
        for item in items {
            let Some(name) = item.get("name").and_then(Value::as_str) else {
                continue;
            };
            let engine_categories = extract_categories(item);
            categories.extend(engine_categories.iter().cloned());
            let shortcut = item
                .get("shortcut")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let enabled = item.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            live.insert(name.to_string(), (enabled, engine_categories, shortcut));
        }
    }
    let catalog = bundled_engines();
    let mut entries: BTreeMap<String, EngineInfo> = BTreeMap::new();
    for engine in catalog {
        categories.extend(engine.categories.iter().cloned());
        let name = engine.name.clone();
        let overridden = overrides.contains_key(&name);
        let (enabled, engine_categories, shortcut) = match live.get(&name) {
            Some((enabled, live_categories, live_shortcut)) => (
                *enabled,
                if live_categories.is_empty() {
                    engine.categories.clone()
                } else {
                    live_categories.clone()
                },
                if live_shortcut.is_empty() {
                    engine.shortcut.clone()
                } else {
                    live_shortcut.clone()
                },
            ),
            // RustXNG /config only lists enabled engines, so an engine absent
            // from the live map is disabled unless the override file enabled it.
            None => (
                overrides.get(&name).copied().unwrap_or(false),
                engine.categories.clone(),
                engine.shortcut.clone(),
            ),
        };
        entries.insert(
            name.clone(),
            EngineInfo {
                name,
                enabled,
                categories: engine_categories,
                shortcut,
                overridden,
            },
        );
    }
    for (name, (enabled, engine_categories, shortcut)) in live {
        entries.entry(name.clone()).or_insert(EngineInfo {
            name,
            enabled,
            categories: engine_categories,
            shortcut,
            overridden: false,
        });
    }
    // Fix overridden flags for live-only entries and keep deterministic ordering.
    let engines: Vec<EngineInfo> = entries
        .into_values()
        .map(|mut item| {
            item.overridden = overrides.contains_key(&item.name);
            item
        })
        .collect();
    let instance_name = config
        .get("instance_name")
        .and_then(Value::as_str)
        .unwrap_or("RustXNG")
        .to_string();
    let mut overrides_object = Map::new();
    for (name, enabled) in overrides {
        overrides_object.insert(name, Value::Bool(enabled));
    }
    json_no_store(json!({
        "instance_name": instance_name,
        "categories": categories.into_iter().collect::<Vec<_>>(),
        "engines": engines,
        "overrides": Value::Object(overrides_object),
        "apply": read_apply(&state.config.engine_status_path),
        "stale": false,
    }))
}

pub async fn save_engines(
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
    let Some(changes) = value.get("engines").and_then(Value::as_array) else {
        return json_error(
            "engines must be a list of 1 to 250 changes",
            StatusCode::BAD_REQUEST,
        );
    };
    if changes.is_empty() || changes.len() > 250 {
        return json_error(
            "engines must be a list of 1 to 250 changes",
            StatusCode::BAD_REQUEST,
        );
    }
    let mut updates = BTreeMap::new();
    for item in changes {
        let Some(name) = item.get("name").and_then(Value::as_str).map(str::trim) else {
            return json_error(
                "Each engine change needs a name and enabled boolean",
                StatusCode::BAD_REQUEST,
            );
        };
        let Some(enabled) = item.get("enabled").and_then(Value::as_bool) else {
            return json_error(
                "Each engine change needs a name and enabled boolean",
                StatusCode::BAD_REQUEST,
            );
        };
        if name.is_empty() || name.len() > 120 {
            return json_error(
                "Engine names must be unique and non-empty",
                StatusCode::BAD_REQUEST,
            );
        }
        if updates.insert(name.to_string(), enabled).is_some() {
            return json_error(
                "Engine names must be unique and non-empty",
                StatusCode::BAD_REQUEST,
            );
        }
    }
    let config = match state.search.rustxng.config().await {
        Ok(config) => config,
        Err(_) => {
            return json_error(
                "RustXNG config is temporarily unavailable",
                StatusCode::SERVICE_UNAVAILABLE,
            )
        }
    };
    let mut available: HashSet<String> = config
        .get("engines")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("name").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    available.extend(bundled_engines().iter().map(|engine| engine.name.clone()));
    available.extend(read_overrides(&state.config.overrides_path).keys().cloned());
    let unknown: Vec<String> = updates
        .keys()
        .filter(|name| !available.contains(*name))
        .cloned()
        .collect();
    if !unknown.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({"error": "Unknown engine names", "engines": unknown})),
        )
            .into_response();
    }
    let mut overrides = read_overrides(&state.config.overrides_path);
    overrides.extend(updates.clone());
    if let Err(error) = write_overrides(&state.config.overrides_path, &overrides) {
        return json_error(&error, StatusCode::INTERNAL_SERVER_ERROR);
    }
    let _ = fs::write(&state.config.restart_request_path, b"restart");
    let updated = updates.len();
    (
        StatusCode::ACCEPTED,
        axum::Json(json!({"status": "pending", "updated": updated})),
    )
        .into_response()
}

pub async fn reset_engines(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if !same_origin(&headers) {
        return json_error("Same-origin request required", StatusCode::FORBIDDEN);
    }
    let _ = write_overrides(&state.config.overrides_path, &BTreeMap::new());
    let _ = fs::write(&state.config.restart_request_path, b"restart");
    (
        StatusCode::ACCEPTED,
        axum::Json(json!({"status": "pending", "reset": true})),
    )
        .into_response()
}
