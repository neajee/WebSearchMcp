use crate::state::AppState;
use crate::util::{json_error, same_origin};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use serde_json::Value;
use websearch_core::models::{ContentMode, ContentOptions};
use websearch_search::SearchModeOptions;
use std::convert::Infallible;
use std::sync::Arc;

fn string_value(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
}

fn string_list(value: &Value, key: &str) -> Option<Vec<String>> {
    value.get(key).and_then(Value::as_array).map(|items| {
        items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect()
    })
}

pub async fn test_search_stream(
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
    let query_value = value.get("query").cloned().unwrap_or(Value::Null);
    let queries: Vec<String> = match query_value {
        Value::String(text) => vec![text],
        Value::Array(items) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .take(50)
            .collect(),
        _ => Vec::new(),
    };
    if queries.is_empty() {
        return json_error("query is required", StatusCode::BAD_REQUEST);
    }
    let categories = string_list(&value, "categories");
    let engines = string_list(&value, "engines");
    let pageno = value.get("pageno").and_then(Value::as_i64).unwrap_or(1);
    let time_range = string_value(&value.get("time_range").cloned().unwrap_or(Value::Null));
    let language = string_value(&value.get("language").cloned().unwrap_or(Value::Null));
    let safesearch = value.get("safesearch").and_then(Value::as_i64).unwrap_or(2);
    let content_mode = match string_value(&value.get("content").cloned().unwrap_or(Value::Null)) {
        None => ContentMode::None,
        Some(text) => match ContentMode::parse(&text) {
            Some(mode) => mode,
            None => {
                return json_error(
                    "content must be one of none, highlight, full",
                    StatusCode::BAD_REQUEST,
                )
            }
        },
    };
    let content_chars = value
        .get("content_chars")
        .and_then(Value::as_u64)
        .map(|item| item as usize);
    let content_top_k = value
        .get("content_top_k")
        .and_then(Value::as_u64)
        .map(|item| item as usize);
    let content = ContentOptions::from_parts(content_mode, content_chars, content_top_k);
    let mode_options = match SearchModeOptions::parse(&value) {
        Ok(options) => options,
        Err(message) => return json_error(&message, StatusCode::BAD_REQUEST),
    };
    let max_tokens = value
        .get("max_tokens")
        .and_then(Value::as_u64)
        .map(|value| value as usize);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<(String, Value)>();
    let task_state = state.clone();
    tokio::spawn(async move {
        let data = if queries.len() > 1 {
            task_state
                .search
                .web_search_many_with_mode_events(
                    queries,
                    categories,
                    engines,
                    pageno,
                    time_range,
                    language,
                    safesearch,
                    mode_options.clone(),
                    content,
                    Some(tx.clone()),
                )
                .await
        } else {
            let query = queries.first().cloned().unwrap_or_default();
            task_state
                .search
                .web_search_with_mode_events(
                    &query,
                    categories,
                    engines,
                    pageno,
                    time_range,
                    language,
                    safesearch,
                    mode_options,
                    content,
                    0,
                    Some(tx.clone()),
                    true,
                )
                .await
        };
        let mut data = data;
        crate::budget::apply_search_budget(&mut data, max_tokens);
        let _ = tx.send(("done".to_string(), data));
    });
    let stream = futures::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|(event, data)| {
            let item = Event::default().event(event).data(data.to_string());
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
