pub mod browser;
pub mod schema;
pub mod tools;

use crate::state::AppState;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};
use std::convert::Infallible;
use std::sync::Arc;

pub async fn handle(
    State(state): State<Arc<AppState>>,
    method: axum::http::Method,
    _headers: HeaderMap,
    body: Bytes,
) -> Response {
    if method != axum::http::Method::POST {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            Json(json!({"error": "POST /mcp is required"})),
        )
            .into_response();
    }
    let value: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => {
            return Json(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": {"code": -32700, "message": "Parse error"}
            }))
            .into_response();
        }
    };
    if let Some(batch) = value.as_array() {
        let mut responses = Vec::new();
        for item in batch.iter().take(64) {
            if let Some(response) = process_message(&state, item).await {
                responses.push(response);
            }
        }
        return Json(Value::Array(responses)).into_response();
    }
    if is_web_search_call(&value) {
        return handle_web_search_sse(state, &value).await;
    }
    match process_message(&state, &value).await {
        Some(response) => Json(response).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

fn is_web_search_call(value: &Value) -> bool {
    value.get("method").and_then(Value::as_str) == Some("tools/call")
        && value
            .get("params")
            .and_then(|params| params.get("name"))
            .and_then(Value::as_str)
            == Some("web_search")
}

async fn handle_web_search_sse(state: Arc<AppState>, message: &Value) -> Response {
    let id = message.get("id").cloned().unwrap_or(Value::Null);
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let progress_token = params
        .get("_meta")
        .and_then(|meta| meta.get("progressToken"))
        .cloned();
    let (sse_tx, sse_rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
    let (preview_tx, mut preview_rx) = tokio::sync::mpsc::unbounded_channel::<(String, Value)>();
    let forward_tx = sse_tx.clone();
    let token = progress_token.clone();
    tokio::spawn(async move {
        while let Some((_name, response)) = preview_rx.recv().await {
            let notification = match &token {
                Some(progress_token) => json!({
                    "jsonrpc": "2.0",
                    "method": "notifications/progress",
                    "params": {
                        "progressToken": progress_token,
                        "progress": 0,
                        "event": response,
                    }
                }),
                None => json!({
                    "jsonrpc": "2.0",
                    "method": "notifications/web_search",
                    "params": {
                        "event": response,
                    }
                }),
            };
            if forward_tx.send(notification).is_err() {
                break;
            }
        }
    });
    let task_state = state.clone();
    tokio::spawn(async move {
        let result = crate::mcp::tools::tool_web_search_with_preview(
            &task_state,
            &arguments,
            Some(preview_tx),
        )
        .await;
        let response = match result {
            Ok(text) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{"type": "text", "text": text}],
                    "isError": false
                }
            }),
            Err(error) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{"type": "text", "text": format!("Error: {error}")}],
                    "isError": true
                }
            }),
        };
        let _ = sse_tx.send(response);
    });
    let stream = futures::stream::unfold(sse_rx, |mut rx| async move {
        rx.recv().await.map(|message| {
            let item = Event::default().event("message").data(message.to_string());
            (Ok::<Event, Infallible>(item), rx)
        })
    });
    Sse::new(stream)
        .keep_alive(
            KeepAlive::new()
                .interval(std::time::Duration::from_secs(15))
                .text("ping"),
        )
        .into_response()
}

async fn process_message(state: &Arc<AppState>, message: &Value) -> Option<Value> {
    let id = message.get("id").cloned();
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    // Notifications (no id) do not receive a response.
    let id = id?;
    let result: Result<Value, (i64, String)> = match method {
        "initialize" => {
            let requested = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("2025-03-26");
            Ok(json!({
                "protocolVersion": requested,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "WebSearch", "version": env!("CARGO_PKG_VERSION")},
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": schema::tool_definitions()})),
        "resources/list" => Ok(json!({"resources": []})),
        "prompts/list" => Ok(json!({"prompts": []})),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match tools::call_tool(state, name, arguments).await {
                Ok(text) => Ok(json!({
                    "content": [{"type": "text", "text": text}],
                    "isError": false
                })),
                Err(error) => Ok(json!({
                    "content": [{"type": "text", "text": format!("Error: {error}")}],
                    "isError": true
                })),
            }
        }
        other => Err((-32601, format!("Unknown method: {other}"))),
    };
    Some(match result {
        Ok(value) => json!({"jsonrpc": "2.0", "id": id, "result": value}),
        Err((code, message)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": code, "message": message}
        }),
    })
}
