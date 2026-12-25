use serde_json::{json, Value};

pub fn tool_definitions() -> Vec<Value> {
    vec![web_search_tool(), fetch_page_tool(), browser_tool()]
}

fn web_search_tool() -> Value {
    json!({
        "name": "web_search",
        "description": "Search one query or a list of up to five independent queries concurrently (MAX_CONCURRENT_QUERIES=5). mode=\"search\" (default) uses the enhanced engine + Exa/Parallel/Firecrawl/Context MCP pipeline; mode=\"research\" runs native RustXNG research (multi-query search + page reads) and returns mapped sources plus a top-level `research` report (depth, report, evidence, budgets). Batches are truncated to five with a warning. Results are always sorted by (query_index, rank) with rank starting at 1 per query; scores are comparable only within the same query. Responses include unified diagnostics, engine stats, duplicates, and timings. Optional content mode enriches top results with cleaned page content (none | highlight | full). Query tips: for hardware/technical topics prefer concise English keywords (e.g. \"MI50 amber LED Instinct\", \"X99 Q-code b4\") and narrow engines with categories such as [\"it\"] or [\"general\",\"it\"]; Chinese community queries can stay in Chinese.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "query": {
                    "anyOf": [
                        {"type": "string"},
                        {"type": "array", "items": {"type": "string"}, "maxItems": 5}
                    ]
                },
                "categories": {"anyOf": [{"type": "array", "items": {"type": "string"}}, {"type": "null"}], "description": "Engine categories to narrow selection, e.g. [\"it\"] for technical/software/hardware topics or [\"general\"] for web. For mixed hardware queries try [\"general\",\"it\"]."},
                "engines": {"anyOf": [{"type": "array", "items": {"type": "string"}}, {"type": "null"}]},
                "pageno": {"type": "integer", "default": 1},
                "time_range": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                "language": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                "safesearch": {"type": "integer", "default": 2},
                "content": {"type": "string", "enum": ["none", "highlight", "full"], "default": "none", "description": "Optional second-stage content enrichment for top results: none (default JSON only), highlight (static HTTP + readability cleaning, truncated to content_chars), full (cleaned Markdown, with Obscura fallback only when HTTP content is missing/JS-only)."},
                "content_chars": {"type": "integer", "minimum": 100, "maximum": 50000, "description": "Maximum characters per enriched result (default 800 for highlight, 12000 for full)."},
                "content_top_k": {"type": "integer", "minimum": 1, "maximum": 10, "description": "Number of top results to enrich (default 5 for highlight, 3 for full)."},
                "mode": {"type": "string", "enum": ["search", "research"], "default": "search", "description": "search: enhanced pipeline (RustXNG engines + Exa + relevance filtering). research: native RustXNG research with page reads; ignores categories/engines/time_range/language and returns a `research` report."},
                "research_depth": {"type": "integer", "minimum": 1, "maximum": 3, "description": "Research mode depth (1 searches and reads pages, 2 adds structured records and follow-ups, 3 adds site maps)."},
                "research_max_queries": {"type": "integer", "minimum": 1, "maximum": 10, "description": "Research mode initial sub-query limit."},
                "research_max_sources": {"type": "integer", "minimum": 1, "maximum": 50, "description": "Research mode maximum deduplicated sources."},
                "max_tokens": {"anyOf": [{"type": "integer", "minimum": 1}, {"type": "null"}], "description": "Optional approximate token budget; excess results are trimmed from the end."}
            },
            "required": ["query"]
        }
    })
}

fn fetch_page_tool() -> Value {
    json!({
        "name": "fetch_page",
        "description": "Fetch one URL or up to 20 URLs concurrently (default FETCH_CONCURRENCY=20) and return structured JSON {results:[{url,status,http_status,title,markdown,method,cache_status,requires_js,warning,cached_at,content_type,proxy_port,proxy_route,max_chars,truncated,ms,error_code,message}],batch_total_ms}. Fetch failures are isolated per URL. method: auto (default) tries static HTTP then Obscura when valid content is missing/JS-only; http stays static; obscura forces the resident Obscura browser; read_page uses native RustXNG readable-text extraction; scrape_page uses native RustXNG structure-preserving Markdown; parallel/firecrawl/context use the keyless Parallel, Firecrawl and Context.dev MCP page readers. render=true is kept as an alias for method=obscura. max_chars defaults to 12000 (500-50000); max_tokens adds an approximate per-URL token budget. Per-URL objects accept {url,max_chars,max_tokens,method,render}.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "url": {
                    "anyOf": [
                        {"type": "string"},
                        {
                            "type": "array",
                            "maxItems": 20,
                            "items": {
                                "anyOf": [
                                    {"type": "string"},
                                    {
                                        "type": "object",
                                        "properties": {
                                            "url": {"type": "string"},
                                            "max_chars": {"type": "integer", "minimum": 500, "maximum": 50000},
                                            "max_tokens": {"type": "integer", "minimum": 1},
                                            "method": {"type": "string", "enum": ["auto", "http", "obscura", "read_page", "scrape_page", "parallel", "firecrawl", "context"]},
                                            "mode": {"type": "string", "enum": ["auto", "http", "obscura", "read_page", "scrape_page", "parallel", "firecrawl", "context"]},
                                            "render": {"type": "boolean"}
                                        },
                                        "required": ["url"]
                                    }
                                ]
                            }
                        }
                    ]
                },
                "method": {"type": "string", "enum": ["auto", "http", "obscura", "read_page", "scrape_page", "parallel", "firecrawl", "context"], "default": "auto", "description": "Fetch method: auto (HTTP then Obscura fallback), http, obscura, read_page (native RustXNG text), scrape_page (native RustXNG Markdown), parallel/firecrawl/context (keyless MCP page readers)."},
                "mode": {"type": "string", "enum": ["auto", "http", "obscura", "read_page", "scrape_page", "parallel", "firecrawl", "context"], "description": "Alias for method."},
                "max_chars": {
                    "anyOf": [
                        {"type": "integer", "default": 12000, "minimum": 500, "maximum": 50000},
                        {"type": "array", "items": {"type": "integer"}}
                    ],
                    "description": "Global character limit, or an array of per-URL limits. Defaults to 12000."
                },
                "render": {"type": "boolean", "default": false, "description": "Deprecated alias for method=obscura (forces Obscura rendering)."},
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
