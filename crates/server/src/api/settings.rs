use crate::state::AppState;
use crate::util::{json_error, json_no_store, same_origin};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::Value;
use std::sync::Arc;

pub async fn get_settings(State(state): State<Arc<AppState>>) -> Response {
    json_no_store(serde_json::to_value(state.settings.snapshot()).unwrap_or(Value::Null))
}

pub async fn save_settings(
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
    if !value.is_object() {
        return json_error("Invalid request body", StatusCode::BAD_REQUEST);
    }
    match state.settings.update(&value) {
        Ok(updated) => json_no_store(serde_json::to_value(updated).unwrap_or(Value::Null)),
        Err(message) => json_error(&message, StatusCode::BAD_REQUEST),
    }
}
