use crate::mcp::browser::handle_browser_use;
use crate::state::AppState;
use serde_json::Value;
use websearch_core::models::{ContentMode, ContentOptions};
use websearch_search::SearchModeOptions;
use std::sync::Arc;

fn parse_string_list(value: Option<&Value>) -> Option<Vec<String>> {
    value.and_then(Value::as_array).map(|items| {
        items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect()
    })
}

fn parse_optional_string(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
}

pub async fn call_tool(
    state: &Arc<AppState>,
    name: &str,
    arguments: Value,
) -> Result<String, String> {
    match name {
        "web_search" => tool_web_search(state, &arguments).await,
        "fetch_page" => tool_fetch_page(state, &arguments).await,
        "browser" => handle_browser_use(state, &arguments).await,
        other => Err(format!("Unknown tool: {other}")),
    }
}

async fn tool_web_search(state: &Arc<AppState>, arguments: &Value) -> Result<String, String> {
    tool_web_search_with_preview(state, arguments, None).await
}

pub async fn tool_web_search_with_preview(
    state: &Arc<AppState>,
    arguments: &Value,
    events: Option<tokio::sync::mpsc::UnboundedSender<(String, Value)>>,
) -> Result<String, String> {
    let query_value = arguments.get("query").cloned().unwrap_or(Value::Null);
    let mut queries: Vec<String> = match query_value {
        Value::String(text) => vec![text.trim().chars().take(500).collect()],
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(|item| item.trim().chars().take(500).collect::<String>())
            .filter(|item| !item.is_empty())
            .take(50)
            .collect(),
        _ => Vec::new(),
    };
    queries.dedup();
    let categories = parse_string_list(arguments.get("categories"));
    let engines = parse_string_list(arguments.get("engines"));
    let pageno = arguments.get("pageno").and_then(Value::as_i64).unwrap_or(1);
    let time_range = parse_optional_string(arguments.get("time_range"));
    let language = parse_optional_string(arguments.get("language"));
    let safesearch = arguments
        .get("safesearch")
        .and_then(Value::as_i64)
        .unwrap_or(2);
    let content_mode = match parse_optional_string(arguments.get("content")) {
        None => ContentMode::None,
        Some(text) => ContentMode::parse(&text)
            .ok_or_else(|| "content must be one of none, highlight, full".to_string())?,
    };
    let content_chars = arguments
        .get("content_chars")
        .and_then(Value::as_u64)
        .map(|item| item as usize);
    let content_top_k = arguments
        .get("content_top_k")
        .and_then(Value::as_u64)
        .map(|item| item as usize);
    let content = ContentOptions::from_parts(content_mode, content_chars, content_top_k);
    let mode_options = SearchModeOptions::parse(arguments)?;
    let max_tokens = arguments
        .get("max_tokens")
        .and_then(Value::as_u64)
        .map(|value| value as usize);
    let mut data = if queries.is_empty() {
        state
            .search
            .web_search_many_with_mode_events(
                Vec::new(),
                categories,
                engines,
                pageno,
                time_range,
                language,
                safesearch,
                mode_options.clone(),
                content,
                events,
            )
            .await
    } else if queries.len() > 1 {
        state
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
                events,
            )
            .await
    } else {
        state
            .search
            .web_search_with_mode_events(
                &queries[0],
                categories,
                engines,
                pageno,
                time_range,
                language,
                safesearch,
                mode_options,
                content,
                0,
                events,
                true,
            )
            .await
    };
    crate::budget::apply_search_budget(&mut data, max_tokens);
    Ok(serde_json::to_string_pretty(&data).map_err(|e| e.to_string())?)
}

async fn tool_fetch_page(state: &Arc<AppState>, arguments: &Value) -> Result<String, String> {
    let response = crate::fetch_api::run_fetch_batch(state, arguments).await?;
    serde_json::to_string_pretty(&response).map_err(|e| e.to_string())
}
