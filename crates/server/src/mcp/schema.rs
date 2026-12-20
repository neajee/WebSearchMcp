use serde_json::{json, Value};

pub fn tool_definitions() -> Vec<Value> {
    vec![web_search_tool(), fetch_page_tool(), browser_tool()]
}

fn web_search_tool() -> Value {
    json!({
        "name": "web_search",
        "description": "Search one query or a list of up to five independent queries concurrently (MAX_CONCURRENT_QUERIES=5). Batches are truncated to five with a warning. Results are always sorted by (query_index, rank) with rank starting at 1 per query; scores are comparable only within the same query. Responses include unified diagnostics, engine stats, duplicates, and timings.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "query": {
                    "anyOf": [
                        {"type": "string"},
                        {"type": "array", "items": {"type": "string"}, "maxItems": 5}
                    ]
                },
                "categories": {"anyOf": [{"type": "array", "items": {"type": "string"}}, {"type": "null"}]},
                "engines": {"anyOf": [{"type": "array", "items": {"type": "string"}}, {"type": "null"}]},
                "pageno": {"type": "integer", "default": 1},
                "time_range": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                "language": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                "safesearch": {"type": "integer", "default": 0},
                "max_tokens": {"anyOf": [{"type": "integer", "minimum": 1}, {"type": "null"}], "description": "Optional approximate token budget; excess results are trimmed from the end."}
            },
            "required": ["query"]
        }
    })
}

fn fetch_page_tool() -> Value {
    json!({
        "name": "fetch_page",
        "description": "Fetch one URL or up to 10 URLs concurrently (batch concurrency defaults to FETCH_CONCURRENCY=8) and return structured JSON {results:[{url,status,http_status,title,markdown,method,cache_status,requires_js,warning,cached_at,content_type,proxy_port,max_chars,truncated,ms,error_code,message}],batch_total_ms}. Fetch failures are isolated per URL. Each URL tries HTTP first and only renders through the resident Obscura browser when valid content is missing (render_timeout_ms default 8000). max_chars defaults to 12000 and may be a global integer, per-URL array, or per-URL object {url,max_chars,max_tokens,render}; max_tokens adds an approximate per-URL token budget.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "url": {
                    "anyOf": [
                        {"type": "string"},
                        {
                            "type": "array",
                            "maxItems": 10,
                            "items": {
                                "anyOf": [
                                    {"type": "string"},
                                    {
                                        "type": "object",
                                        "properties": {
                                            "url": {"type": "string"},
                                            "max_chars": {"type": "integer", "minimum": 500, "maximum": 50000},
                                            "render": {"type": "boolean"}
                                        },
                                        "required": ["url"]
                                    }
                                ]
                            }
                        }
                    ]
                },
                "max_chars": {
                    "anyOf": [
                        {"type": "integer", "default": 12000, "minimum": 500, "maximum": 50000},
                        {"type": "array", "items": {"type": "integer"}}
                    ],
                    "description": "Global character limit, or an array of per-URL limits. Defaults to 12000."
                },
                "render": {"type": "boolean", "default": false},
                "max_tokens": {"anyOf": [{"type": "integer", "minimum": 1}, {"type": "array", "items": {"type": "integer"}}], "description": "Optional approximate token budget per URL (global, per-URL array, or object item max_tokens)." }
            },
            "required": ["url"]
        }
    })
}

fn browser_tool() -> Value {
    json!({
        "name": "browser",
        "description": "Drive the resident Obscura headless browser session. Common actions: navigate(url), snapshot(max_chars), markdown(max_chars), click(ref|selector), fill(value, ref|selector), type(text, ref|selector), press_key(key), select_option(value, selector), evaluate(expression), wait_for(selector, timeout), wait_for_text(text, timeout), wait_for_function(expression, timeout), links, interactive_elements, detect_forms, fill_form(fields), scroll(direction, amount, selector), extract, back, forward, reload, close, tab_new, tab_list, tab_switch, tab_close, get_cookies, set_cookie, clear_cookies, network_requests, console_messages, get_attribute(name, selector|ref), count, search, storage_state, set_storage_state. Use arguments for extra tool-specific fields or overrides.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": {"type": "string"},
                "url": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                "ref": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                "selector": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                "value": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                "text": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                "expression": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                "key": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                "timeout": {"anyOf": [{"type": "number"}, {"type": "null"}]},
                "max_chars": {"anyOf": [{"type": "integer"}, {"type": "null"}]},
                "wait_until": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                "name": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                "direction": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                "amount": {"anyOf": [{"type": "number"}, {"type": "null"}]},
                "fields": {"anyOf": [{"type": "array", "items": {"type": "object"}}, {"type": "null"}]},
                "arguments": {"anyOf": [{"type": "object"}, {"type": "null"}]}
            },
            "required": ["action"]
        }
    })
}
