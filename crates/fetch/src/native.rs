//! Client for the direct (non-proxied) RustXNG instances used by native
//! `read_page`, `scrape_page`, and `research`.
//!
//! RustXNG 1.4.1 refuses page reads when an outbound proxy is configured,
//! because its SSRF destination validation requires direct connections. The
//! supervisor therefore runs dedicated direct instances for these tools.

use crate::content::markdown_to_text;
use crate::method::FetchMethod;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, Notify};
use websearch_core::config::Config;

/// RustXNG keeps four page permits per process (`PageReader::MAX_CONCURRENT`
/// and `/scrape`'s request semaphore). Five instances give 20 concurrent
/// native page reads.
pub const RUSTXNG_PAGE_CONCURRENCY_PER_INSTANCE: usize = 4;
const MAX_SCRAPE_CHARS: usize = 50_000;

#[derive(Clone, Debug)]
pub struct NativeFetchResult {
    pub url: String,
    pub title: String,
    pub markdown: String,
    pub content_type: String,
    pub truncated: bool,
}

#[derive(Clone, Debug, Default)]
pub struct NativeResearchOptions {
    pub depth: Option<u8>,
    pub max_queries: Option<usize>,
    pub max_sources: Option<usize>,
}

pub struct RustXngNativeClient {
    page_endpoints: Vec<String>,
    page_slots: Mutex<VecDeque<usize>>,
    notify: Notify,
    research_url: String,
    page_client: reqwest::Client,
    research_client: reqwest::Client,
}

impl RustXngNativeClient {
    pub fn from_config(config: &Config) -> Arc<Self> {
        let endpoints: Vec<String> = config
            .rustxng_fetch_urls
            .iter()
            .map(|value| value.trim().trim_end_matches('/').to_string())
            .filter(|value| !value.is_empty())
            .collect();
        let mut slots = VecDeque::with_capacity(
            endpoints.len() * RUSTXNG_PAGE_CONCURRENCY_PER_INSTANCE,
        );
        for index in 0..endpoints.len() {
            for _ in 0..RUSTXNG_PAGE_CONCURRENCY_PER_INSTANCE {
                slots.push_back(index);
            }
        }
        let page_client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let research_client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Arc::new(Self {
            page_endpoints: endpoints,
            page_slots: Mutex::new(slots),
            notify: Notify::new(),
            research_url: config.rustxng_research_url.trim().trim_end_matches('/').to_string(),
            page_client,
            research_client,
        })
    }

    async fn acquire_endpoint(&self) -> Result<usize, String> {
        if self.page_endpoints.is_empty() {
            return Err("RustXNG fetch instances are not configured".to_string());
        }
        loop {
            let notified = self.notify.notified();
            if let Some(index) = self.page_slots.lock().await.pop_front() {
                return Ok(index);
            }
            notified.await;
        }
    }

    async fn release_endpoint(&self, index: usize) {
        self.page_slots.lock().await.push_back(index);
        self.notify.notify_one();
    }

    pub async fn fetch_page(
        &self,
        url: &str,
        method: FetchMethod,
        timeout: Duration,
    ) -> Result<NativeFetchResult, String> {
        let index = self.acquire_endpoint().await?;
        let result = self.fetch_page_on(index, url, method, timeout).await;
        self.release_endpoint(index).await;
        result
    }

    async fn fetch_page_on(
        &self,
        index: usize,
        url: &str,
        method: FetchMethod,
        timeout: Duration,
    ) -> Result<NativeFetchResult, String> {
        let endpoint = &self.page_endpoints[index];
        let label = method.as_str();
        let response = self
            .page_client
            .get(format!("{endpoint}/scrape"))
            .query(&[
                ("url", url),
                ("formats", "markdown"),
                ("max_chars", &MAX_SCRAPE_CHARS.to_string()),
            ])
            .timeout(timeout)
            .send()
            .await
            .map_err(|error| {
                if error.is_timeout() {
                    format!("RustXNG {label} timed out")
                } else {
                    format!("RustXNG {label} request failed: {error}")
                }
            })?;
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        let value: Value = serde_json::from_str(&body)
            .map_err(|_| format!("RustXNG {label} returned HTTP {status}: {}", body.chars().take(200).collect::<String>()))?;
        if !status.is_success() {
            let message = value
                .get("error")
                .or_else(|| value.get("message"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("HTTP {status}"));
            return Err(format!("RustXNG {label} failed: {message}"));
        }
        if let Some(error) = value.get("error").and_then(Value::as_str) {
            return Err(format!("RustXNG {label} failed: {error}"));
        }
        let upstream_status = value
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("ok");
        if upstream_status != "ok" {
            let message = value
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or(upstream_status);
            return Err(format!("RustXNG {label} failed: {message}"));
        }
        let final_url = value
            .get("url")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .unwrap_or(url)
            .to_string();
        let title = value
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let markdown = value
            .get("markdown")
            .and_then(Value::as_str)
            .unwrap_or("");
        let (output, content_type) = match method {
            FetchMethod::ReadPage => (markdown_to_text(markdown), "text/plain"),
            _ => (markdown.to_string(), "text/markdown"),
        };
        if output.trim().is_empty() {
            return Err(format!("RustXNG {label} returned empty content"));
        }
        Ok(NativeFetchResult {
            url: final_url,
            title,
            markdown: output,
            content_type: content_type.to_string(),
            truncated: value
                .get("truncated")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }

    pub async fn research(
        &self,
        question: &str,
        options: &NativeResearchOptions,
        timeout: Duration,
    ) -> Result<Value, String> {
        if self.research_url.is_empty() {
            return Err("RustXNG research instance is not configured".to_string());
        }
        let mut body = json!({ "question": question });
        if let Some(depth) = options.depth {
            body["depth"] = json!(depth);
        }
        if let Some(max_queries) = options.max_queries {
            body["max_queries"] = json!(max_queries);
        }
        if let Some(max_sources) = options.max_sources {
            body["max_sources"] = json!(max_sources);
        }
        let response = self
            .research_client
            .post(format!("{}/research", self.research_url))
            .header(reqwest::header::ACCEPT, "application/json")
            .json(&body)
            .timeout(timeout)
            .send()
            .await
            .map_err(|error| {
                if error.is_timeout() {
                    "RustXNG research timed out".to_string()
                } else {
                    format!("RustXNG research request failed: {error}")
                }
            })?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let value: Value = serde_json::from_str(&text).map_err(|_| {
            format!(
                "RustXNG research returned HTTP {status}: {}",
                text.chars().take(200).collect::<String>()
            )
        })?;
        if !status.is_success() {
            let message = value
                .get("error")
                .or_else(|| value.get("message"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("HTTP {status}"));
            return Err(format!("RustXNG research failed: {message}"));
        }
        Ok(value)
    }
}
