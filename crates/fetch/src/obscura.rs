//! Client for the resident `obscura mcp --http` JSON-RPC service.

use serde_json::{json, Value};
use std::time::{Duration, Instant};
use url::Url;

#[derive(Clone, Debug)]
pub struct ObscuraClient {
    endpoint: String,
}

impl ObscuraClient {
    pub fn new(endpoint: impl Into<String>) -> Self {
        Self {
            endpoint: endpoint.into().trim().to_string(),
        }
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    async fn rpc(
        &self,
        method: &str,
        params: Option<Value>,
        timeout: Duration,
    ) -> Result<Value, String> {
        if self.endpoint.is_empty() {
            return Err("Obscura MCP service is not configured".to_string());
        }
        let mut payload = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
        });
        if let Some(params) = params {
            payload["params"] = params;
        }
        let client = reqwest::Client::builder()
            .timeout(timeout)
            .build()
            .map_err(|e| e.to_string())?;
        let response = client
            .post(&self.endpoint)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("Obscura MCP unavailable ({})", error_kind(&e)))?;
        if !response.status().is_success() {
            return Err(format!("Obscura MCP HTTP {}", response.status()));
        }
        let data: Value = response.json().await.map_err(|e| e.to_string())?;
        if let Some(error) = data.get("error") {
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("unknown error");
            return Err(format!("Obscura MCP error: {message}"));
        }
        Ok(data)
    }

    pub async fn call_tool(
        &self,
        name: &str,
        arguments: Value,
        timeout: Duration,
    ) -> Result<String, String> {
        let data = self
            .rpc(
                "tools/call",
                Some(json!({"name": name, "arguments": arguments})),
                timeout,
            )
            .await?;
        let result = data
            .get("result")
            .ok_or_else(|| "Obscura MCP returned no result".to_string())?;
        let text = result
            .get("content")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter(|item| item.get("type").and_then(Value::as_str) == Some("text"))
                    .filter_map(|item| item.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        if result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return Err(if text.is_empty() {
                format!("{name} failed")
            } else {
                text
            });
        }
        Ok(text)
    }

    pub async fn ping(&self, timeout: Duration) -> Result<(), String> {
        self.rpc("ping", Some(json!({})), timeout).await.map(|_| ())
    }
}

pub async fn call_obscura_tool(
    endpoint: &str,
    name: &str,
    arguments: Value,
    timeout: Duration,
) -> Result<String, String> {
    ObscuraClient::new(endpoint)
        .call_tool(name, arguments, timeout)
        .await
}

pub async fn probe_obscura_endpoint(endpoint: &str, timeout: Duration) -> (bool, i64) {
    let started = Instant::now();
    let parsed = Url::parse(endpoint).ok();
    let host = parsed
        .as_ref()
        .and_then(Url::host_str)
        .unwrap_or("127.0.0.1")
        .to_string();
    let port = parsed
        .as_ref()
        .and_then(Url::port_or_known_default)
        .unwrap_or(80);
    let address = format!("{host}:{port}");
    let ok = matches!(
        tokio::time::timeout(timeout, tokio::net::TcpStream::connect(address)).await,
        Ok(Ok(_))
    );
    (ok, started.elapsed().as_millis() as i64)
}

fn error_kind(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "Timeout"
    } else if error.is_connect() {
        "ConnectError"
    } else {
        "RequestError"
    }
}
