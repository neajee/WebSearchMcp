//! Pool of resident Obscura renderer sessions.

use crate::content::clean_markdown;
use crate::obscura::ObscuraClient;
use serde_json::json;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, Notify};
use websearch_core::config::Config;
use websearch_core::logging::ServiceLogger;

#[derive(Clone, Debug)]
pub struct RenderSlot {
    pub endpoint: String,
    pub proxy: String,
}

impl RenderSlot {
    pub fn proxy_port(&self) -> Option<String> {
        crate::http_fetch::HttpFetcher::proxy_port(Some(&self.proxy))
    }
}

pub struct ObscuraRenderPool {
    slots: Mutex<VecDeque<RenderSlot>>,
    notify: Notify,
    pub client_endpoint: String,
}

impl ObscuraRenderPool {
    pub fn from_config(config: &Config) -> Arc<Self> {
        let mut queue = VecDeque::new();
        let proxies = if config.obscura_render_proxies.is_empty() {
            &config.obscura_proxies
        } else {
            &config.obscura_render_proxies
        };
        for (index, endpoint) in config.obscura_render_urls.iter().enumerate() {
            let proxy = proxies
                .get(index)
                .or_else(|| proxies.get(index % proxies.len().max(1)))
                .cloned()
                .unwrap_or_else(|| "http://host.docker.internal:7890".to_string());
            queue.push_back(RenderSlot {
                endpoint: endpoint.clone(),
                proxy,
            });
        }
        Arc::new(Self {
            slots: Mutex::new(queue),
            notify: Notify::new(),
            client_endpoint: config.obscura_mcp_url.clone(),
        })
    }

    async fn acquire(&self) -> RenderSlot {
        loop {
            if let Some(slot) = self.slots.lock().await.pop_front() {
                return slot;
            }
            self.notify.notified().await;
        }
    }

    async fn release(&self, slot: RenderSlot) {
        self.slots.lock().await.push_back(slot);
        self.notify.notify_one();
    }

    pub async fn render_markdown(
        &self,
        url: &str,
        timeout_ms: u64,
        max_chars: usize,
        logger: &ServiceLogger,
    ) -> Result<(String, RenderSlot), String> {
        let slot = self.acquire().await;
        let started = Instant::now();
        let client = ObscuraClient::new(&slot.endpoint);
        let result = self
            .render_with_slot(&client, url, timeout_ms, max_chars)
            .await;
        let elapsed = started.elapsed().as_millis() as i64;
        self.release(slot.clone()).await;
        match result {
            Ok(markdown) => {
                logger.log(
                    "INFO",
                    "websearch_fetch.render",
                    "Obscura resident render completed",
                    Some("fetch.rendered"),
                    json!({
                        "proxy_port": slot.proxy_port(),
                        "chars": markdown.chars().count(),
                        "elapsed_ms": elapsed,
                    }),
                );
                Ok((markdown, slot))
            }
            Err(error) => {
                logger.log(
                    "WARNING",
                    "websearch_fetch.render",
                    "Obscura resident render failed",
                    Some("fetch.render_failed"),
                    json!({
                        "proxy_port": slot.proxy_port(),
                        "elapsed_ms": elapsed,
                        "error_type": "ObscuraToolError",
                    }),
                );
                Err(error)
            }
        }
    }

    async fn render_with_slot(
        &self,
        client: &ObscuraClient,
        url: &str,
        timeout_ms: u64,
        max_chars: usize,
    ) -> Result<String, String> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(500));
        let remaining = || {
            deadline
                .saturating_duration_since(Instant::now())
                .max(Duration::from_millis(300))
        };
        client
            .call_tool(
                "browser_navigate",
                json!({"url": url, "waitUntil": "load"}),
                remaining(),
            )
            .await?;
        let mut markdown = client
            .call_tool(
                "browser_markdown",
                json!({"max_chars": max_chars}),
                remaining(),
            )
            .await?;
        if markdown.trim().chars().count() < 80 && Instant::now() < deadline {
            if client
                .call_tool(
                    "browser_evaluate",
                    json!({
                        "expression": "new Promise(resolve => setTimeout(resolve, 400))",
                        "timeoutMs": 1000
                    }),
                    remaining().min(Duration::from_millis(1200)),
                )
                .await
                .is_ok()
                && Instant::now() < deadline
            {
                if let Ok(retry) = client
                    .call_tool(
                        "browser_markdown",
                        json!({"max_chars": max_chars}),
                        remaining(),
                    )
                    .await
                {
                    if retry.chars().count() > markdown.chars().count() {
                        markdown = retry;
                    }
                }
            }
        }
        let markdown = clean_markdown(&markdown);
        if markdown.is_empty() {
            return Err("Obscura returned empty Markdown".to_string());
        }
        Ok(markdown)
    }
}
