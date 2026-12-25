//! Keyless Exa MCP downstream client (https://mcp.exa.ai/mcp).
//!
//! Uses Exa's free hosted MCP web search tool without requiring an API key;
//! if EXA_API_KEY is configured it is forwarded as `x-api-key` for higher
//! limits/per-account billing.

use wreq::header::{ACCEPT, CONTENT_TYPE};
use wreq_util::Emulation;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use websearch_core::config::Config;
use websearch_core::models::SearchResult;

const MCP_PROTOCOL: &str = "2025-03-26";

#[derive(Clone)]
pub struct ExaClient {
    enabled: bool,
    endpoint: String,
    api_key: String,
    num_results: usize,
    min_interval: Duration,
    client: wreq::Client,
    state: Arc<Mutex<ExaState>>,
}

struct ExaState {
    session: Option<String>,
    next_request_id: u64,
    next_allowed: Instant,
    cooldown_until: Option<Instant>,
}

#[derive(Debug)]
enum ExaError {
    SessionExpired,
    RateLimited(String),
    Other(String),
}

impl ExaError {
    fn message(&self) -> String {
        match self {
            Self::SessionExpired => "Exa MCP session expired".to_string(),
            Self::RateLimited(message) => format!("Exa rate limited: {message}"),
            Self::Other(message) => message.clone(),
        }
    }
}

impl ExaClient {
    pub fn new(config: &Config) -> Self {
        let mut builder = wreq::Client::builder()
            .timeout(Duration::from_millis(config.exa_timeout_ms.max(1_000)))
            .emulation(Emulation::Chrome136);
        if !config.exa_proxy.trim().is_empty() {
            if let Ok(proxy) = wreq::Proxy::all(config.exa_proxy.trim()) {
                builder = builder.proxy(proxy);
            }
        }
        let client = builder.build().unwrap_or_else(|_| wreq::Client::new());
        Self {
            enabled: config.exa_enabled,
            endpoint: config.exa_mcp_url.trim().to_string(),
            api_key: config.exa_api_key.trim().to_string(),
            num_results: config.exa_num_results.clamp(1, 20),
            min_interval: Duration::from_millis(config.exa_min_interval_ms),
            client,
            state: Arc::new(Mutex::new(ExaState {
                session: None,
                next_request_id: 0,
                next_allowed: Instant::now(),
                cooldown_until: None,
            })),
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled && !self.endpoint.is_empty()
    }

    fn next_id(state: &mut ExaState) -> u64 {
        state.next_request_id = state.next_request_id.saturating_add(1);
        state.next_request_id
    }

    async fn post(
        &self,
        payload: &Value,
        session: Option<&str>,
    ) -> Result<(Option<String>, String), ExaError> {
        let mut request = self
            .client
            .post(&self.endpoint)
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json, text/event-stream")
            .body(serde_json::to_string(payload).unwrap_or_default());
        if let Some(session) = session {
            request = request.header("Mcp-Session-Id", session);
        }
        if !self.api_key.is_empty() {
            request = request.header("x-api-key", self.api_key.as_str());
        }
        let response = request
            .send()
            .await
            .map_err(|error| ExaError::Other(format!("Exa MCP request failed: {error:?}")))?;
        let status = response.status();
        let session = response
            .headers()
            .get("mcp-session-id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let body = response
            .text()
            .await
            .map_err(|error| ExaError::Other(format!("Exa MCP body failed: {error}")))?;
        if status.as_u16() == 429 {
            return Err(ExaError::RateLimited(format!("HTTP {}", status.as_u16())));
        }
        if matches!(status.as_u16(), 400 | 404) {
            let lower = body.to_lowercase();
            if lower.contains("session") || lower.contains("mcp-session") {
                return Err(ExaError::SessionExpired);
            }
        }
        if !status.is_success() {
            return Err(ExaError::Other(format!(
                "Exa MCP HTTP {}: {}",
                status.as_u16(),
                body.chars().take(200).collect::<String>()
            )));
        }
        Ok((session, body))
    }

    fn parse_rpc_response(body: &str, id: u64) -> Result<Value, ExaError> {
        let trimmed = body.trim();
        if trimmed.is_empty() {
            return Err(ExaError::Other("Exa MCP returned an empty response".to_string()));
        }
        let mut parsed_values = Vec::new();
        for block in trimmed.split("\n\n") {
            let data: Vec<&str> = block
                .lines()
                .filter_map(|line| line.strip_prefix("data:"))
                .map(str::trim_start)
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
                let lower = message.to_lowercase();
                if lower.contains("rate") || lower.contains("limit") || lower.contains("429") {
                    return Err(ExaError::RateLimited(message.to_string()));
                }
                if lower.contains("session") {
                    return Err(ExaError::SessionExpired);
                }
                return Err(ExaError::Other(format!("Exa MCP error: {message}")));
            }
            if let Some(result) = value.get("result") {
                return Ok(result.clone());
            }
        }
        Err(ExaError::Other(
            "Exa MCP response did not contain a matching result".to_string(),
        ))
    }

    async fn initialize(&self, state: &mut ExaState) -> Result<(), ExaError> {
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
        let (session, body) = self.post(&payload, None).await?;
        let _ = Self::parse_rpc_response(&body, id)?;
        let session = session.ok_or_else(|| {
            ExaError::Other("Exa MCP did not return an Mcp-Session-Id header".to_string())
        })?;
        let notification = json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        });
        let _ = self.post(&notification, Some(&session)).await;
        state.session = Some(session);
        Ok(())
    }

    async fn call_search(
        &self,
        state: &mut ExaState,
        query: &str,
        num_results: usize,
    ) -> Result<String, ExaError> {
        let id = Self::next_id(state);
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": "web_search_exa",
                "arguments": {
                    "query": query,
                    "numResults": num_results
                }
            }
        });
        let session = state.session.clone().ok_or(ExaError::SessionExpired)?;
        let (_, body) = self.post(&payload, Some(&session)).await?;
        let result = Self::parse_rpc_response(&body, id)?;
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            let message = result
                .get("content")
                .and_then(Value::as_array)
                .and_then(|items| items.first())
                .and_then(|item| item.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("Exa tool error");
            let lower = message.to_lowercase();
            if lower.contains("rate") || lower.contains("limit") {
                return Err(ExaError::RateLimited(message.to_string()));
            }
            return Err(ExaError::Other(format!("Exa MCP tool error: {message}")));
        }
        let text = result
            .get("content")
            .and_then(Value::as_array)
            .and_then(|items| {
                items.iter().find_map(|item| {
                    if item.get("type").and_then(Value::as_str) == Some("text") {
                        item.get("text").and_then(Value::as_str)
                    } else {
                        None
                    }
                })
            })
            .unwrap_or("");
        Ok(text.to_string())
    }

    pub async fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchResult>, String> {
        if !self.enabled() {
            return Ok(Vec::new());
        }
        let mut state = self.state.lock().await;
        let now = Instant::now();
        if let Some(until) = state.cooldown_until {
            if until > now {
                let remaining = until.duration_since(now).as_secs();
                return Err(format!("Exa rate limited: cooling down for {remaining}s"));
            }
        }
        if state.next_allowed > now {
            tokio::time::sleep(state.next_allowed - now).await;
        }
        state.next_allowed = Instant::now() + self.min_interval;
        let num_results = limit.max(1).min(self.num_results);
        let mut retried = false;
        loop {
            if state.session.is_none() {
                if let Err(error) = self.initialize(&mut state).await {
                    self.record_failure(&mut state, &error);
                    return Err(error.message());
                }
            }
            match self.call_search(&mut state, query, num_results).await {
                Ok(text) => return Ok(parse_exa_results(&text)),
                Err(ExaError::SessionExpired) if !retried => {
                    retried = true;
                    state.session = None;
                }
                Err(error) => {
                    self.record_failure(&mut state, &error);
                    return Err(error.message());
                }
            }
        }
    }

    fn record_failure(&self, state: &mut ExaState, error: &ExaError) {
        if matches!(error, ExaError::RateLimited(_)) {
            state.cooldown_until =
                Some(Instant::now() + Duration::from_secs(60));
            state.next_allowed = Instant::now() + Duration::from_secs(60);
        }
    }
}

/// Parse Exa MCP's plain-text result blocks:
/// `Title: ...\nURL: ...\nPublished: ...\nAuthor: ...\nHighlights:\n...`
pub fn parse_exa_results(text: &str) -> Vec<SearchResult> {
    let mut output = Vec::new();
    for raw_part in text.split("\n---") {
        let part = raw_part.trim();
        if part.is_empty() {
            continue;
        }
        let mut title: Option<String> = None;
        let mut url: Option<String> = None;
        let mut published: Option<String> = None;
        let mut in_highlights = false;
        let mut snippet_lines: Vec<&str> = Vec::new();
        for line in part.lines() {
            if !in_highlights {
                if let Some(value) = line.strip_prefix("Title: ") {
                    if title.is_none() {
                        title = Some(value.trim().to_string());
                        continue;
                    }
                }
                if let Some(value) = line.strip_prefix("URL: ") {
                    if url.is_none() {
                        url = Some(value.trim().to_string());
                        continue;
                    }
                }
                if let Some(value) = line.strip_prefix("Published: ") {
                    if published.is_none() {
                        let value = value.trim();
                        if !value.is_empty() && value != "N/A" {
                            published = Some(value.to_string());
                        }
                    }
                    continue;
                }
                if line.starts_with("Author: ") {
                    continue;
                }
                if let Some(rest) = line.strip_prefix("Highlights:") {
                    in_highlights = true;
                    if !rest.trim().is_empty() {
                        snippet_lines.push(rest.trim());
                    }
                    continue;
                }
            } else {
                snippet_lines.push(line);
            }
        }
        let Some(url) = url else {
            continue;
        };
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            continue;
        }
        let title = title
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| url.clone());
        let snippet = snippet_lines.join(" ").trim().to_string();
        output.push(SearchResult {
            title,
            url,
            snippet,
            engine: Some("exa".to_string()),
            engines: vec!["exa".to_string()],
            score: Some(1.0),
            published_date: published,
            query_index: 0,
            rank: 0,
            content: None,
        });
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_exa_text_blocks() {
        let text = "Title: First result\nURL: https://example.com/a\nPublished: 2026-02-07T16:07:42.000Z\nAuthor: N/A\nHighlights:\nUseful line one\nline two\n---\n\nTitle: Second\nURL: https://example.com/b\nPublished: N/A\nHighlights:\nSecond excerpt";
        let items = parse_exa_results(text);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "First result");
        assert_eq!(items[0].url, "https://example.com/a");
        assert_eq!(items[0].published_date.as_deref(), Some("2026-02-07T16:07:42.000Z"));
        assert!(items[0].snippet.contains("line two"));
        assert_eq!(items[1].published_date, None);
    }
}
