use crate::state::AppState;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use websearch_fetch::call_obscura_tool;

const ACTIONS: &[(&str, &str)] = &[
    ("navigate", "browser_navigate"),
    ("open", "browser_navigate"),
    ("goto", "browser_navigate"),
    ("snapshot", "browser_snapshot"),
    ("markdown", "browser_markdown"),
    ("read", "browser_markdown"),
    ("page", "browser_markdown"),
    ("click", "browser_click"),
    ("fill", "browser_fill"),
    ("type", "browser_type"),
    ("press_key", "browser_press_key"),
    ("key", "browser_press_key"),
    ("select_option", "browser_select_option"),
    ("evaluate", "browser_evaluate"),
    ("eval", "browser_evaluate"),
    ("js", "browser_evaluate"),
    ("wait_for", "browser_wait_for"),
    ("wait_for_text", "browser_wait_for_text"),
    ("wait_for_function", "browser_wait_for_function"),
    ("links", "browser_links"),
    ("interactive_elements", "browser_interactive_elements"),
    ("detect_forms", "browser_detect_forms"),
    ("fill_form", "browser_fill_form"),
    ("scroll", "browser_scroll"),
    ("extract", "browser_extract"),
    ("back", "browser_back"),
    ("forward", "browser_forward"),
    ("reload", "browser_reload"),
    ("close", "browser_close"),
    ("tab_new", "browser_tab_new"),
    ("tabs_new", "browser_tab_new"),
    ("tab_list", "browser_tab_list"),
    ("tabs", "browser_tab_list"),
    ("tab_switch", "browser_tab_switch"),
    ("tab_close", "browser_tab_close"),
    ("get_cookies", "browser_get_cookies"),
    ("cookies", "browser_get_cookies"),
    ("set_cookie", "browser_set_cookie"),
    ("clear_cookies", "browser_clear_cookies"),
    ("network_requests", "browser_network_requests"),
    ("console_messages", "browser_console_messages"),
    ("get_attribute", "browser_get_attribute"),
    ("count", "browser_count"),
    ("search", "browser_search"),
    ("storage_state", "browser_storage_state"),
    ("set_storage_state", "browser_set_storage_state"),
];

const TEXT_TOOLS: &[&str] = &[
    "browser_navigate",
    "browser_snapshot",
    "browser_markdown",
    "browser_click",
    "browser_fill",
    "browser_type",
    "browser_press_key",
    "browser_select_option",
    "browser_evaluate",
    "browser_wait_for",
    "browser_wait_for_text",
    "browser_wait_for_function",
    "browser_links",
    "browser_interactive_elements",
    "browser_detect_forms",
    "browser_fill_form",
    "browser_scroll",
    "browser_extract",
    "browser_back",
    "browser_forward",
    "browser_reload",
    "browser_close",
    "browser_tab_new",
    "browser_tab_list",
    "browser_tab_switch",
    "browser_tab_close",
    "browser_get_cookies",
    "browser_set_cookie",
    "browser_clear_cookies",
    "browser_network_requests",
    "browser_console_messages",
    "browser_get_attribute",
    "browser_count",
    "browser_search",
    "browser_storage_state",
    "browser_set_storage_state",
];

fn resolve_action(action: &str) -> Option<&'static str> {
    let normalized = action.trim().to_lowercase().replace('-', "_");
    if normalized.starts_with("browser_") {
        return TEXT_TOOLS.iter().find(|tool| **tool == normalized).copied();
    }
    ACTIONS
        .iter()
        .find(|(alias, _)| *alias == normalized)
        .map(|(_, tool)| *tool)
}

fn string_arg(args: &Value, key: &str) -> Option<String> {
    args.get(key).and_then(Value::as_str).map(str::to_string)
}

fn number_arg(args: &Value, key: &str) -> Option<Value> {
    args.get(key)
        .and_then(Value::as_f64)
        .map(|value| json!(value))
}

fn put(params: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    if let Some(value) = value {
        if !value.is_null() {
            params.insert(key.to_string(), value);
        }
    }
}

fn build_arguments(tool: &str, args: &Value) -> Map<String, Value> {
    let mut params = Map::new();
    let url = string_arg(args, "url");
    let reference = string_arg(args, "ref");
    let selector = string_arg(args, "selector");
    let value = string_arg(args, "value");
    let text = string_arg(args, "text");
    let expression = string_arg(args, "expression");
    let key = string_arg(args, "key");
    let wait_until = string_arg(args, "wait_until");
    let name = string_arg(args, "name");
    let direction = string_arg(args, "direction");
    let timeout = number_arg(args, "timeout");
    let max_chars = args
        .get("max_chars")
        .and_then(Value::as_u64)
        .map(|value| json!(value));
    let amount = number_arg(args, "amount");
    let fields = args.get("fields").filter(|value| value.is_array()).cloned();
    match tool {
        "browser_navigate" => {
            put(&mut params, "url", url.map(Value::String));
            put(&mut params, "waitUntil", wait_until.map(Value::String));
        }
        "browser_snapshot" | "browser_markdown" => put(&mut params, "max_chars", max_chars),
        "browser_click" => {
            put(&mut params, "ref", reference.map(Value::String));
            put(&mut params, "selector", selector.map(Value::String));
        }
        "browser_fill" => {
            put(&mut params, "ref", reference.map(Value::String));
            put(&mut params, "selector", selector.map(Value::String));
            put(&mut params, "value", value.map(Value::String));
        }
        "browser_type" => {
            put(&mut params, "ref", reference.map(Value::String));
            put(&mut params, "selector", selector.map(Value::String));
            put(&mut params, "text", text.map(Value::String));
        }
        "browser_press_key" => {
            put(&mut params, "key", key.map(Value::String));
            put(&mut params, "selector", selector.map(Value::String));
        }
        "browser_select_option" => {
            put(&mut params, "selector", selector.map(Value::String));
            put(&mut params, "value", value.map(Value::String));
        }
        "browser_evaluate" => put(&mut params, "expression", expression.map(Value::String)),
        "browser_wait_for" => {
            put(&mut params, "selector", selector.map(Value::String));
            put(&mut params, "timeout", timeout);
        }
        "browser_wait_for_text" => {
            put(&mut params, "text", text.map(Value::String));
            put(&mut params, "timeout", timeout);
        }
        "browser_wait_for_function" => {
            put(&mut params, "function", expression.map(Value::String));
            put(&mut params, "timeout", timeout);
        }
        "browser_get_attribute" => {
            put(&mut params, "ref", reference.map(Value::String));
            put(&mut params, "selector", selector.map(Value::String));
            put(&mut params, "name", name.map(Value::String));
        }
        "browser_scroll" => {
            put(&mut params, "ref", reference.map(Value::String));
            put(&mut params, "selector", selector.map(Value::String));
            put(&mut params, "direction", direction.map(Value::String));
            put(&mut params, "amount", amount);
        }
        "browser_fill_form" => {
            put(&mut params, "fields", fields);
            put(&mut params, "submit_ref", reference.map(Value::String));
            put(&mut params, "submit_selector", selector.map(Value::String));
        }
        "browser_count" => {
            put(&mut params, "ref", reference.map(Value::String));
            put(&mut params, "selector", selector.map(Value::String));
        }
        "browser_interactive_elements" | "browser_extract" => {
            put(&mut params, "selector", selector.map(Value::String));
        }
        _ => {}
    }
    if let Some(extra) = args.get("arguments").and_then(Value::as_object) {
        for (key, value) in extra {
            params.insert(key.clone(), value.clone());
        }
    }
    params
}

pub async fn handle_browser_use(state: &Arc<AppState>, args: &Value) -> Result<String, String> {
    let started = Instant::now();
    let action = args.get("action").and_then(Value::as_str).unwrap_or("");
    let Some(tool) = resolve_action(action) else {
        return Ok(format!(
            "Unsupported browser action: {action}. Common actions: navigate, snapshot, markdown, click, fill, type, press_key, evaluate, wait_for, links, close"
        ));
    };
    let parameters = Value::Object(build_arguments(tool, args));
    match call_obscura_tool(
        &state.config.obscura_mcp_url,
        tool,
        parameters,
        Duration::from_secs(40),
    )
    .await
    {
        Ok(result) => {
            state.logger.log(
                "INFO",
                "websearch_mcp.mcp",
                "browser completed",
                Some("tool.completed"),
                json!({
                    "tool": "browser",
                    "action": action,
                    "elapsed_ms": started.elapsed().as_millis() as u64,
                }),
            );
            Ok(result)
        }
        Err(error) => {
            state.logger.log(
                "WARNING",
                "websearch_mcp.mcp",
                "browser failed",
                Some("tool.failed"),
                json!({
                    "tool": "browser",
                    "action": action,
                    "elapsed_ms": started.elapsed().as_millis() as u64,
                    "error_type": "ObscuraToolError",
                }),
            );
            Ok(format!("Error: {error}"))
        }
    }
}
