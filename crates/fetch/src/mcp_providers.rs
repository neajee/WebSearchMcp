//! Keyless hosted MCP clients for Parallel, Firecrawl and Context.dev.
//!
//! All three expose anonymous HTTP MCP endpoints used both as downstream
//! search engines and as explicit `fetch_page` methods.

use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use websearch_core::config::{Config, McpProviderConfig};
use websearch_core::models::SearchResult;
use wreq::header::{ACCEPT, CONTENT_TYPE};
use wreq_util::Emulation;

const MCP_PROTOCOL: &str = "2025-03-26";
const MAX_SNIPPET_CHARS: usize = 1200;
const RATE_LIMIT_COOLDOWN_SECS: u64 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderKind {
    Parallel,
    Firecrawl,
    Context,
}

impl ProviderKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Parallel => "parallel",
            Self::Firecrawl => "firecrawl",
            Self::Context => "context",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Parallel => "Parallel",
            Self::Firecrawl => "Firecrawl",
            Self::Context => "Context.dev",
        }
    }
}

#[derive(Debug)]
enum ProviderError {
    SessionExpired,
    RateLimited(String),
    Other(String),
}

impl ProviderError {
    fn message(&self) -> String {
        match self {
            Self::SessionExpired => "MCP session expired".to_string(),
            Self::RateLimited(message) => format!("rate limited: {message}"),
            Self::Other(message) => message.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProviderFetchResult {
    pub url: String,
    pub title: String,
    pub markdown: String,
    pub content_type: String,
    pub truncated: bool,
}

struct ProviderState {
    initialized: bool,
    session: Option<String>,
    next_request_id: u64,
    next_allowed: Instant,
    cooldown_until: Option<Instant>,
}

#[derive(Clone)]
pub struct McpProviderClient {
    kind: ProviderKind,
    enabled: bool,
    endpoint: String,
    num_results: usize,
    min_interval: Duration,
    timeout: Duration,
    client: wreq::Client,
    state: Arc<Mutex<ProviderState>>,
}

impl McpProviderClient {
    pub fn new(kind: ProviderKind, config: &McpProviderConfig) -> Self {
        let mut builder = wreq::Client::builder().emulation(Emulation::Chrome136);
        if !config.proxy.trim().is_empty() {
            if let Ok(proxy) = wreq::Proxy::all(config.proxy.trim()) {
                builder = builder.proxy(proxy);
            }
        }
        let client = builder.build().unwrap_or_else(|_| wreq::Client::new());
        Self {
            kind,
            enabled: config.enabled && !config.url.trim().is_empty(),
            endpoint: config.url.trim().to_string(),
            num_results: config.num_results.clamp(1, 20),
            min_interval: Duration::from_millis(config.min_interval_ms),
            timeout: Duration::from_millis(config.timeout_ms.max(1_000)),
            client,
            state: Arc::new(Mutex::new(ProviderState {
                initialized: false,
                session: None,
                next_request_id: 0,
                next_allowed: Instant::now(),
                cooldown_until: None,
            })),
        }
    }

    pub fn kind(&self) -> ProviderKind {
        self.kind
    }

    pub fn name(&self) -> &'static str {
        self.kind.name()
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    fn next_id(state: &mut ProviderState) -> u64 {
        state.next_request_id = state.next_request_id.saturating_add(1);
        state.next_request_id
    }

    async fn post(
        &self,
        payload: &Value,
        session: Option<&str>,
        timeout: Duration,
    ) -> Result<(Option<String>, String), ProviderError> {
        let mut request = self
            .client
            .post(&self.endpoint)
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json, text/event-stream")
            .header("MCP-Protocol-Version", MCP_PROTOCOL)
            .body(serde_json::to_string(payload).unwrap_or_default());
        if let Some(session) = session {
            request = request.header("Mcp-Session-Id", session);
        }
        let response = request.timeout(timeout).send().await.map_err(|error| {
            ProviderError::Other(format!(
                "{} MCP request failed: {error:?}",
                self.kind.display_name()
            ))
        })?;
        let status = response.status();
        let session = response
            .headers()
            .get("mcp-session-id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let body = response.text().await.map_err(|error| {
            ProviderError::Other(format!(
                "{} MCP body failed: {error}",
                self.kind.display_name()
            ))
        })?;
        if status.as_u16() == 429 {
            return Err(ProviderError::RateLimited(format!("HTTP {}", status.as_u16())));
        }
        if matches!(status.as_u16(), 400 | 404) {
            let lower = body.to_lowercase();
            if lower.contains("session") || lower.contains("mcp-session") {
                return Err(ProviderError::SessionExpired);
            }
        }
        if !status.is_success() {
            return Err(ProviderError::Other(format!(
                "{} MCP HTTP {}: {}",
                self.kind.display_name(),
                status.as_u16(),
                body.chars().take(250).collect::<String>()
            )));
        }
        Ok((session, body))
    }

    fn parse_rpc_response(body: &str, id: u64) -> Result<Value, ProviderError> {
        let trimmed = body.trim();
        if trimmed.is_empty() {
            return Err(ProviderError::Other(
                "MCP returned an empty response".to_string(),
            ));
        }
        let mut parsed_values = Vec::new();
        for line in trimmed.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with("event:") || line.starts_with(':') {
                continue;
            }
            let payload = line.strip_prefix("data:").map(str::trim).unwrap_or(line);
            if let Ok(value) = serde_json::from_str::<Value>(payload) {
                parsed_values.push(value);
            }
        }
        for block in trimmed.split("\n\n") {
            let data: Vec<&str> = block
                .lines()
                .filter_map(|line| line.strip_prefix("data:"))
                .map(str::trim)
                .collect();
            if data.is_empty() {
                continue;
            }
            if let Ok(value) = serde_json::from_str::<Value>(&data.join("\n")) {
                parsed_values.push(value);
            }
        }
        if parsed_values.is_empty() {
            if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
                parsed_values.push(value);
            }
        }
        for value in parsed_values {
            let matches = value
                .get("id")
                .and_then(Value::as_u64)
                .map(|value_id| value_id == id)
                .unwrap_or(false);
            if !matches {
                continue;
            }
            if let Some(error) = value.get("error") {
                let message = error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown MCP error");
                return Err(classify_error_text(message));
            }
            if let Some(result) = value.get("result") {
                return Ok(result.clone());
            }
        }
        Err(ProviderError::Other(
            "MCP response did not contain a matching result".to_string(),
        ))
    }

    async fn initialize(
        &self,
        state: &mut ProviderState,
        timeout: Duration,
    ) -> Result<(), ProviderError> {
        let id = Self::next_id(state);
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "initialize",
            "params": {
                "protocolVersion": MCP_PROTOCOL,
                "capabilities": {},
                "clientInfo": {"name": "websearch-mcp", "version": "0.2.0"}
            }
        });
        let (session, body) = self.post(&payload, None, timeout).await?;
        let _ = Self::parse_rpc_response(&body, id)?;
        if self.kind == ProviderKind::Parallel && session.is_none() {
            return Err(ProviderError::Other(
                "Parallel MCP did not return an Mcp-Session-Id header".to_string(),
            ));
        }
        let notification = json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        });
        let _ = self
            .post(&notification, session.as_deref(), timeout)
            .await;
        state.session = session;
        state.initialized = true;
        Ok(())
    }

    async fn call_tool_value(
        &self,
        tool: &str,
        arguments: Value,
        timeout: Duration,
    ) -> Result<Value, ProviderError> {
        let mut state = self.state.lock().await;
        let now = Instant::now();
        if let Some(until) = state.cooldown_until {
            if until > now {
                let remaining = until.duration_since(now).as_secs();
                return Err(ProviderError::RateLimited(format!(
                    "cooling down for {remaining}s"
                )));
            }
        }
        if state.next_allowed > now {
            tokio::time::sleep(state.next_allowed - now).await;
        }
        state.next_allowed = Instant::now() + self.min_interval;
        let mut retried = false;
        loop {
            if !state.initialized {
                if let Err(error) = self.initialize(&mut state, timeout).await {
                    self.record_failure(&mut state, &error);
                    return Err(error);
                }
            }
            let id = Self::next_id(&mut state);
            let payload = json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": {
                    "name": tool,
                    "arguments": arguments.clone()
                }
            });
            match self.post(&payload, state.session.as_deref(), timeout).await {
                Ok((_, body)) => match Self::parse_rpc_response(&body, id) {
                    Ok(result) => {
                        if result.get("isError").and_then(Value::as_bool) == Some(true) {
                            let message = tool_error_message(&result);
                            let error = classify_error_text(&message);
                            self.record_failure(&mut state, &error);
                            return Err(error);
                        }
                        if let Some(structured) = result.get("structuredContent") {
                            if structured.is_object() || structured.is_array() {
                                return Ok(structured.clone());
                            }
                        }
                        let text = result_content_text(&result);
                        if let Ok(parsed) = serde_json::from_str::<Value>(text.trim()) {
                            return Ok(parsed);
                        }
                        return Err(ProviderError::Other(format!(
                            "{} MCP returned a non-JSON tool result",
                            self.kind.display_name()
                        )));
                    }
                    Err(ProviderError::SessionExpired) if !retried => {
                        retried = true;
                        state.initialized = false;
                        state.session = None;
                    }
                    Err(error) => {
                        self.record_failure(&mut state, &error);
                        return Err(error);
                    }
                },
                Err(ProviderError::SessionExpired) if !retried => {
                    retried = true;
                    state.initialized = false;
                    state.session = None;
                }
                Err(error) => {
                    self.record_failure(&mut state, &error);
                    return Err(error);
                }
            }
        }
    }

    fn record_failure(&self, state: &mut ProviderState, error: &ProviderError) {
        if matches!(error, ProviderError::RateLimited(_)) {
            state.cooldown_until =
                Some(Instant::now() + Duration::from_secs(RATE_LIMIT_COOLDOWN_SECS));
            state.next_allowed = Instant::now() + Duration::from_secs(RATE_LIMIT_COOLDOWN_SECS);
        }
    }

    pub async fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchResult>, String> {
        if !self.enabled() {
            return Ok(Vec::new());
        }
        let limit = limit.clamp(1, self.num_results);
        let (tool, arguments) = match self.kind {
            ProviderKind::Parallel => (
                "web_search",
                json!({
                    "objective": query,
                    "search_queries": [query]
                }),
            ),
            ProviderKind::Firecrawl => (
                "firecrawl_search",
                json!({
                    "query": query,
                    "objective": query,
                    "limit": limit
                }),
            ),
            ProviderKind::Context => (
                "search",
                json!({
                    "query": query,
                    "limit": limit
                }),
            ),
        };
        let value = self
            .call_tool_value(tool, arguments, self.timeout)
            .await
            .map_err(|error| format!("{} MCP: {}", self.kind.display_name(), error.message()))?;
        Ok(parse_search_results(self.kind, &value, limit))
    }

    pub async fn fetch(
        &self,
        url: &str,
        timeout: Duration,
    ) -> Result<ProviderFetchResult, String> {
        if !self.enabled() {
            return Err(format!("{} MCP is disabled", self.kind.display_name()));
        }
        let (tool, arguments) = match self.kind {
            ProviderKind::Parallel => (
                "web_fetch",
                json!({
                    "urls": [url],
                    "objective": "Extract the full readable content of this page as Markdown.",
                    "full_content": true,
                    "allow_live_fetch": true
                }),
            ),
            ProviderKind::Firecrawl => (
                "firecrawl_scrape",
                json!({
                    "url": url,
                    "objective": "Extract the page content as Markdown.",
                    "formats": ["markdown"]
                }),
            ),
            ProviderKind::Context => ("scrape", json!({ "url": url })),
        };
        let value = self
            .call_tool_value(tool, arguments, timeout)
            .await
            .map_err(|error| format!("{} MCP: {}", self.kind.display_name(), error.message()))?;
        parse_fetch_result(self.kind, url, &value)
    }
}

pub fn providers_from_config(config: &Config) -> Vec<McpProviderClient> {
    vec![
        McpProviderClient::new(ProviderKind::Parallel, &config.parallel),
        McpProviderClient::new(ProviderKind::Firecrawl, &config.firecrawl),
        McpProviderClient::new(ProviderKind::Context, &config.context),
    ]
}

fn classify_error_text(message: &str) -> ProviderError {
    let lower = message.to_lowercase();
    if lower.contains("rate limit")
        || lower.contains("rate-limit")
        || lower.contains("too many requests")
        || lower.contains("429")
        || lower.contains("daily limit")
        || lower.contains("quota")
        || lower.contains("credits ran out")
        || lower.contains("maxcreditsreached")
    {
        ProviderError::RateLimited(message.chars().take(300).collect())
    } else if lower.contains("session") && (lower.contains("expired") || lower.contains("not found")) {
        ProviderError::SessionExpired
    } else {
        ProviderError::Other(message.chars().take(400).collect())
    }
}

fn tool_error_message(result: &Value) -> String {
    if let Some(message) = result
        .get("structuredContent")
        .and_then(|value| value.get("message"))
        .and_then(Value::as_str)
    {
        if !message.trim().is_empty() {
            return message.to_string();
        }
    }
    let text = result_content_text(result);
    if text.trim().is_empty() {
        "MCP tool error".to_string()
    } else {
        text
    }
}

fn result_content_text(result: &Value) -> String {
    result
        .get("content")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn clean_text(value: &str, max_chars: usize) -> String {
    let collapsed = value.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(max_chars).collect()
}

fn clean_block(value: &str) -> String {
    value.trim().chars().take(100_000).collect()
}

fn parse_search_results(
    kind: ProviderKind,
    value: &Value,
    limit: usize,
) -> Vec<SearchResult> {
    let engine = kind.name().to_string();
    let mut output = Vec::new();
    let mut push_result = |url: &str, title: &str, snippet: &str, published: Option<&str>| {
        let url = url.trim();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return;
        }
        output.push(SearchResult {
            title: if title.trim().is_empty() {
                url.to_string()
            } else {
                title.trim().to_string()
            },
            url: url.to_string(),
            snippet: clean_text(snippet, MAX_SNIPPET_CHARS),
            engine: Some(engine.clone()),
            engines: vec![engine.clone()],
            score: Some(1.0),
            published_date: published
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            query_index: 0,
            rank: 0,
            content: None,
        });
    };
    match kind {
        ProviderKind::Parallel => {
            if let Some(items) = value.get("results").and_then(Value::as_array) {
                for item in items {
                    let url = item.get("url").and_then(Value::as_str).unwrap_or("");
                    let title = item.get("title").and_then(Value::as_str).unwrap_or("");
                    let snippet = item
                        .get("excerpts")
                        .and_then(Value::as_array)
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join("\n\n")
                        })
                        .unwrap_or_default();
                    let published = item
                        .get("publish_date")
                        .and_then(Value::as_str);
                    push_result(url, title, &snippet, published);
                }
            }
        }
        ProviderKind::Firecrawl => {
            let data = value.get("data").unwrap_or(value);
            for key in ["web", "news"] {
                if let Some(items) = data.get(key).and_then(Value::as_array) {
                    for item in items {
                        let url = item.get("url").and_then(Value::as_str).unwrap_or("");
                        let title = item.get("title").and_then(Value::as_str).unwrap_or("");
                        let snippet = item
                            .get("description")
                            .or_else(|| item.get("snippet"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let published = item
                            .get("publishedDate")
                            .or_else(|| item.get("date"))
                            .and_then(Value::as_str);
                        push_result(url, title, snippet, published);
                    }
                }
            }
        }
        ProviderKind::Context => {
            if let Some(items) = value.get("results").and_then(Value::as_array) {
                for item in items {
                    let url = item.get("url").and_then(Value::as_str).unwrap_or("");
                    let title = item.get("title").and_then(Value::as_str).unwrap_or("");
                    let snippet = item
                        .get("excerpt")
                        .or_else(|| item.get("snippet"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let published = item.get("published_at").and_then(Value::as_str);
                    push_result(url, title, snippet, published);
                }
            }
        }
    }
    output.truncate(limit.max(1));
    output
}

fn parse_fetch_result(
    kind: ProviderKind,
    requested_url: &str,
    value: &Value,
) -> Result<ProviderFetchResult, String> {
    match kind {
        ProviderKind::Parallel => {
            if let Some(errors) = value.get("errors").and_then(Value::as_array) {
                if !errors.is_empty() {
                    if let Some(first) = errors.first() {
                        let message = first
                            .get("message")
                            .or_else(|| first.as_str().map(|_| first))
                            .and_then(Value::as_str)
                            .unwrap_or("Parallel fetch failed");
                        return Err(format!("Parallel MCP: {message}"));
                    }
                }
            }
            let item = value
                .get("results")
                .and_then(Value::as_array)
                .and_then(|items| items.first())
                .ok_or_else(|| "Parallel MCP returned no page results".to_string())?;
            let markdown = item
                .get("full_content")
                .and_then(Value::as_str)
                .filter(|text| !text.trim().is_empty())
                .map(str::to_string)
                .or_else(|| {
                    item.get("excerpts").and_then(Value::as_array).map(|items| {
                        items
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("\n\n")
                    })
                })
                .unwrap_or_default();
            if markdown.trim().is_empty() {
                return Err("Parallel MCP returned empty content".to_string());
            }
            Ok(ProviderFetchResult {
                url: item
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or(requested_url)
                    .to_string(),
                title: item
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string(),
                markdown: clean_block(&markdown),
                content_type: "text/markdown".to_string(),
                truncated: false,
            })
        }
        ProviderKind::Firecrawl => {
            let markdown = value
                .get("markdown")
                .or_else(|| value.get("content"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if markdown.trim().is_empty() {
                return Err("Firecrawl MCP returned empty content".to_string());
            }
            let metadata = value.get("metadata").cloned().unwrap_or(Value::Null);
            Ok(ProviderFetchResult {
                url: metadata
                    .get("url")
                    .or_else(|| metadata.get("sourceURL"))
                    .and_then(Value::as_str)
                    .unwrap_or(requested_url)
                    .to_string(),
                title: metadata
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string(),
                markdown: clean_block(markdown),
                content_type: "text/markdown".to_string(),
                truncated: false,
            })
        }
        ProviderKind::Context => {
            let markdown = value
                .get("markdown")
                .or_else(|| value.get("content"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if markdown.trim().is_empty() {
                return Err("Context.dev MCP returned empty content".to_string());
            }
            Ok(ProviderFetchResult {
                url: value
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or(requested_url)
                    .to_string(),
                title: value
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string(),
                markdown: clean_block(markdown),
                content_type: "text/markdown".to_string(),
                truncated: false,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_parallel_search_results() {
        let value = json!({
            "results": [
                {"url": "https://example.com/a", "title": "A", "excerpts": ["first", "second"], "publish_date": "2026-01-02"}
            ]
        });
        let items = parse_search_results(ProviderKind::Parallel, &value, 5);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].engine.as_deref(), Some("parallel"));
        assert!(items[0].snippet.contains("first"));
        assert_eq!(items[0].published_date.as_deref(), Some("2026-01-02"));
    }

    #[test]
    fn parses_firecrawl_and_context_search_results() {
        let firecrawl = json!({"data": {"web": [{"url": "https://example.com/f", "title": "F", "description": "desc"}]}});
        let items = parse_search_results(ProviderKind::Firecrawl, &firecrawl, 5);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].snippet, "desc");

        let context = json!({"results": [{"url": "https://example.com/c", "title": "C", "excerpt": "ctx", "published_at": "2025-06-18T00:00:00Z"}]});
        let items = parse_search_results(ProviderKind::Context, &context, 5);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].snippet, "ctx");
        assert_eq!(items[0].published_date.as_deref(), Some("2025-06-18T00:00:00Z"));
    }

    #[test]
    fn parses_provider_fetch_results() {
        let parallel = json!({"results": [{"url": "https://example.com", "title": "Example", "full_content": "# Hello"}]});
        let result = parse_fetch_result(ProviderKind::Parallel, "https://example.com", &parallel).unwrap();
        assert_eq!(result.title, "Example");
        assert_eq!(result.markdown, "# Hello");

        let firecrawl = json!({"markdown": "body", "metadata": {"title": "F", "url": "https://example.com/f"}});
        let result = parse_fetch_result(ProviderKind::Firecrawl, "https://example.com", &firecrawl).unwrap();
        assert_eq!(result.url, "https://example.com/f");
        assert_eq!(result.markdown, "body");

        let context = json!({"markdown": "ctx", "title": "C", "url": "https://example.com/c"});
        let result = parse_fetch_result(ProviderKind::Context, "https://example.com", &context).unwrap();
        assert_eq!(result.url, "https://example.com/c");
        assert_eq!(result.markdown, "ctx");
    }
}
