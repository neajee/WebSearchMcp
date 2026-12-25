//! Fetch orchestration: static HTTP fetch, resident Obscura fallback, caching and metadata.

use crate::content::{
    clean_markdown, looks_like_js_shell, to_markdown, JS_SHELL_NOTE, JS_SHELL_WARNING,
};
use crate::http_fetch::HttpFetcher;
use crate::mcp_providers::{providers_from_config, McpProviderClient};
use crate::method::FetchMethod;
use crate::native::{NativeResearchOptions, RustXngNativeClient};
use crate::render_pool::ObscuraRenderPool;
use chrono::{Duration, SecondsFormat, Utc};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration as StdDuration;
use tokio::sync::Semaphore;
use websearch_core::budget::truncate_to_token_budget;
use websearch_core::config::Config;
use websearch_core::logging::ServiceLogger;
use websearch_core::models::{FetchCacheEntry, FetchRecord, TestFetchResponse};
use websearch_core::runtime_settings::SettingsStore;
use websearch_core::security::validate_public_url;
use websearch_storage::Store;

const MAX_CACHED_MARKDOWN_CHARS: usize = 50_000;
const RENDER_FALLBACK_WARNING: &str = "Obscura 渲染失败，已回退到静态 HTTP 抓取结果。";

#[derive(Clone, Debug)]
pub struct FetchOutcome {
    pub url: String,
    pub status: Option<i64>,
    pub title: String,
    pub markdown: String,
    pub method: String,
    pub content_type: String,
    pub truncated: bool,
    pub max_chars: usize,
    pub max_tokens: Option<usize>,
    pub proxy: Option<String>,
    pub proxy_port: Option<String>,
    pub cache_status: String,
    pub requires_js: bool,
    pub warning: Option<String>,
    pub cached_at: Option<String>,
}

impl FetchOutcome {
    pub fn to_response(&self) -> TestFetchResponse {
        TestFetchResponse {
            url: self.url.clone(),
            status: self.status,
            title: self.title.clone(),
            markdown: self.markdown.clone(),
            method: self.method.clone(),
            proxy_port: self.proxy_port.clone(),
            elapsed_ms: 0,
            cache_status: self.cache_status.clone(),
            requires_js: self.requires_js,
            truncated: self.truncated,
            max_chars: self.max_chars,
            warning: self.warning.clone(),
            cached_at: self.cached_at.clone(),
            error: None,
            error_type: None,
        }
    }

    pub fn to_mcp_markdown(&self, elapsed_ms: i64) -> String {
        let title = if self.title.is_empty() {
            self.url.as_str()
        } else {
            self.title.as_str()
        };
        let mut metadata = format!(
            "> Source: {}\n> HTTP: {} · fetched by {} · {} ms",
            self.url,
            self.status.unwrap_or(200),
            self.method,
            elapsed_ms
        );
        if self.cache_status == "hit" {
            metadata.push_str(" · cached");
        }
        metadata.push_str(&format!(
            "\n> Content: {} chars · max_chars={}{}",
            self.markdown.chars().count(),
            self.max_chars,
            if self.truncated { " · truncated" } else { "" }
        ));
        if let Some(warning) = &self.warning {
            metadata.push_str(&format!("\n> Warning: {}", warning));
        }
        format!("# {}\n\n{}\n\n{}", title, metadata, self.markdown)
    }
}

#[derive(Clone)]
pub struct FetchService {
    config: Config,
    db: Arc<dyn Store>,
    settings: SettingsStore,
    http: Arc<HttpFetcher>,
    native: Arc<RustXngNativeClient>,
    mcp_providers: Arc<Vec<McpProviderClient>>,
    render_pool: Arc<ObscuraRenderPool>,
    logger: ServiceLogger,
    semaphore: Arc<Semaphore>,
}

impl FetchService {
    pub fn new(
        config: Config,
        db: Arc<dyn Store>,
        settings: SettingsStore,
        logger: ServiceLogger,
    ) -> Self {
        let http = Arc::new(HttpFetcher::new(config.clone(), settings.clone()));
        let native = RustXngNativeClient::from_config(&config);
        let mcp_providers = Arc::new(providers_from_config(&config));
        let render_pool = ObscuraRenderPool::from_config(&config);
        let semaphore = Arc::new(Semaphore::new(config.fetch_concurrency.max(1)));
        Self {
            config,
            db,
            settings,
            http,
            native,
            mcp_providers,
            render_pool,
            logger,
            semaphore,
        }
    }

    pub fn render_pool(&self) -> Arc<ObscuraRenderPool> {
        self.render_pool.clone()
    }

    pub fn mcp_providers(&self) -> Vec<McpProviderClient> {
        self.mcp_providers.as_ref().clone()
    }

    /// Best-effort proxy port label for errors raised after proxy selection but
    /// before a FetchOutcome exists (so failures are not mislabelled as direct).
    pub fn error_proxy_port_hint(&self) -> Option<String> {
        let runtime = self.settings.snapshot();
        runtime
            .fetch_proxies
            .first()
            .and_then(|proxy| HttpFetcher::proxy_port(Some(proxy)))
    }

    fn cache_seconds(&self) -> f64 {
        self.settings.snapshot().fetch_cache_hours as f64
    }

    async fn store_cache(&self, url: &str, outcome: &FetchOutcome, full_markdown: &str) {
        let hours = self.cache_seconds();
        if hours <= 0.0
            || full_markdown.trim().is_empty()
            || !(200..300).contains(&outcome.status.unwrap_or(0))
        {
            return;
        }
        let content_type = outcome.content_type.to_lowercase();
        if !(content_type.is_empty()
            || content_type.contains("html")
            || content_type.contains("text"))
        {
            return;
        }
        let entry = FetchCacheEntry {
            url: outcome.url.clone(),
            status: outcome.status.unwrap_or(200),
            content_type: outcome.content_type.clone(),
            title: outcome.title.clone(),
            markdown: full_markdown.to_string(),
            method: outcome.method.clone(),
            proxy: outcome.proxy.clone(),
            fetched_at: Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
            expires_at: (Utc::now() + Duration::seconds((hours * 3600.0) as i64))
                .to_rfc3339_opts(SecondsFormat::Millis, true),
        };
        self.db.store_fetch_cache(url, &entry, hours).await;
    }

    pub async fn fetch(
        &self,
        url: &str,
        max_chars: Option<usize>,
        render: bool,
        max_tokens: Option<usize>,
    ) -> Result<FetchOutcome, String> {
        self.fetch_internal(url, max_chars, FetchMethod::Auto, render, max_tokens)
            .await
    }

    pub async fn fetch_with_method(
        &self,
        url: &str,
        max_chars: Option<usize>,
        method: FetchMethod,
        max_tokens: Option<usize>,
    ) -> Result<FetchOutcome, String> {
        self.fetch_internal(url, max_chars, method, false, max_tokens)
            .await
    }

    pub async fn rustxng_research(
        &self,
        question: &str,
        options: &NativeResearchOptions,
    ) -> Result<Value, String> {
        let timeout = StdDuration::from_millis(self.config.research_timeout_ms.max(1_000));
        self.native.research(question, options, timeout).await
    }

    async fn fetch_internal(
        &self,
        url: &str,
        max_chars: Option<usize>,
        method: FetchMethod,
        legacy_render: bool,
        max_tokens: Option<usize>,
    ) -> Result<FetchOutcome, String> {
        let limit = max_chars
            .unwrap_or(self.config.max_text_chars)
            .max(500)
            .min(MAX_CACHED_MARKDOWN_CHARS);
        let _permit = self.semaphore.acquire().await.map_err(|e| e.to_string())?;

        if let Some(cached) = self.db.get_fetch_cache(url).await {
            let allow = match method {
                FetchMethod::Auto => !(legacy_render && cached.method != "obscura"),
                FetchMethod::Obscura => cached.method == "obscura",
                FetchMethod::Http => cached.method == "http",
                FetchMethod::ReadPage => cached.method == "read_page",
                FetchMethod::ScrapePage => cached.method == "scrape_page",
                FetchMethod::Parallel => cached.method == "parallel",
                FetchMethod::Firecrawl => cached.method == "firecrawl",
                FetchMethod::Context => cached.method == "context",
            };
            if allow {
                let full = cached.markdown.clone();
                let (markdown, truncated) = apply_output_limits(&full, limit, max_tokens);
                return Ok(FetchOutcome {
                    url: cached.url,
                    status: Some(cached.status),
                    title: cached.title,
                    markdown,
                    method: cached.method,
                    content_type: cached.content_type,
                    truncated,
                    max_chars: limit,
                    max_tokens,
                    proxy_port: HttpFetcher::proxy_port(cached.proxy.as_deref()),
                    proxy: cached.proxy,
                    cache_status: "hit".to_string(),
                    requires_js: false,
                    warning: None,
                    cached_at: Some(cached.fetched_at),
                });
            }
        }

        match method {
            FetchMethod::Obscura => {
                self.fetch_obscura_explicit(url, limit, max_tokens).await
            }
            FetchMethod::ReadPage | FetchMethod::ScrapePage => {
                self.fetch_native_page(url, method, limit, max_tokens).await
            }
            FetchMethod::Parallel | FetchMethod::Firecrawl | FetchMethod::Context => {
                self.fetch_mcp_provider(url, method, limit, max_tokens).await
            }
            FetchMethod::Http => {
                self.fetch_auto(url, limit, max_tokens, false, false).await
            }
            FetchMethod::Auto => {
                self.fetch_auto(url, limit, max_tokens, true, legacy_render)
                    .await
            }
        }
    }

    async fn fetch_obscura_explicit(
        &self,
        url: &str,
        limit: usize,
        max_tokens: Option<usize>,
    ) -> Result<FetchOutcome, String> {
        let (markdown, slot) = self
            .render_pool
            .render_markdown(
                url,
                self.config.render_timeout_ms,
                MAX_CACHED_MARKDOWN_CHARS,
                &self.logger,
            )
            .await
            .map_err(|error| format!("Obscura render failed: {error}"))?;
        let markdown = clean_markdown(&markdown);
        if markdown.is_empty() {
            return Err("Obscura returned empty Markdown".to_string());
        }
        let full_markdown: String = markdown.chars().take(MAX_CACHED_MARKDOWN_CHARS).collect();
        let (limited_markdown, limited_truncated) =
            apply_output_limits(&full_markdown, limit, max_tokens);
        let outcome = FetchOutcome {
            url: url.to_string(),
            status: Some(200),
            title: String::new(),
            markdown: limited_markdown,
            method: "obscura".to_string(),
            content_type: "text/html".to_string(),
            truncated: limited_truncated || markdown.chars().count() > limit,
            max_chars: limit,
            max_tokens,
            proxy: Some(slot.proxy.clone()),
            proxy_port: slot.proxy_port(),
            cache_status: "miss".to_string(),
            requires_js: false,
            warning: None,
            cached_at: None,
        };
        self.store_cache(url, &outcome, &full_markdown).await;
        Ok(outcome)
    }

    async fn fetch_native_page(
        &self,
        url: &str,
        method: FetchMethod,
        limit: usize,
        max_tokens: Option<usize>,
    ) -> Result<FetchOutcome, String> {
        let timeout = StdDuration::from_secs_f64(self.config.fetch_timeout.max(1.0));
        let page = self.native.fetch_page(url, method, timeout).await?;
        let full = page.markdown.trim().to_string();
        if full.is_empty() {
            return Err(format!("RustXNG {} returned empty content", method.as_str()));
        }
        let full_markdown: String = full.chars().take(MAX_CACHED_MARKDOWN_CHARS).collect();
        let (limited_markdown, limited_truncated) =
            apply_output_limits(&full_markdown, limit, max_tokens);
        let outcome = FetchOutcome {
            url: page.url,
            status: Some(200),
            title: page.title,
            markdown: limited_markdown,
            method: method.as_str().to_string(),
            content_type: page.content_type,
            truncated: page.truncated
                || full.chars().count() > MAX_CACHED_MARKDOWN_CHARS
                || limited_truncated
                || full.chars().count() > limit,
            max_chars: limit,
            max_tokens,
            proxy: None,
            proxy_port: None,
            cache_status: "miss".to_string(),
            requires_js: false,
            warning: None,
            cached_at: None,
        };
        self.store_cache(url, &outcome, &full_markdown).await;
        Ok(outcome)
    }

    async fn fetch_mcp_provider(
        &self,
        url: &str,
        method: FetchMethod,
        limit: usize,
        max_tokens: Option<usize>,
    ) -> Result<FetchOutcome, String> {
        let provider = self
            .mcp_providers
            .iter()
            .find(|provider| provider.name() == method.as_str())
            .ok_or_else(|| format!("{} MCP provider is not configured", method.as_str()))?;
        let timeout = StdDuration::from_secs_f64(self.config.fetch_timeout.max(1.0));
        let page = provider.fetch(url, timeout).await?;
        let full = page.markdown.trim().to_string();
        if full.is_empty() {
            return Err(format!("{} MCP returned empty content", method.as_str()));
        }
        let full_markdown: String = full.chars().take(MAX_CACHED_MARKDOWN_CHARS).collect();
        let (limited_markdown, limited_truncated) =
            apply_output_limits(&full_markdown, limit, max_tokens);
        let outcome = FetchOutcome {
            url: page.url,
            status: Some(200),
            title: page.title,
            markdown: limited_markdown,
            method: method.as_str().to_string(),
            content_type: page.content_type,
            truncated: page.truncated
                || full.chars().count() > MAX_CACHED_MARKDOWN_CHARS
                || limited_truncated
                || full.chars().count() > limit,
            max_chars: limit,
            max_tokens,
            proxy: None,
            proxy_port: None,
            cache_status: "miss".to_string(),
            requires_js: false,
            warning: None,
            cached_at: None,
        };
        self.store_cache(url, &outcome, &full_markdown).await;
        Ok(outcome)
    }

    async fn fetch_auto(
        &self,
        url: &str,
        limit: usize,
        max_tokens: Option<usize>,
        allow_render: bool,
        legacy_render: bool,
    ) -> Result<FetchOutcome, String> {
        let http_result = self.http.fetch(url).await;
        let response = match http_result {
            Ok(response) => response,
            Err(error) => {
                if !(allow_render && legacy_render && self.config.render_enabled) {
                    return Err(error);
                }
                let (markdown, slot) = match self
                    .render_pool
                    .render_markdown(
                        url,
                        self.config.render_timeout_ms,
                        MAX_CACHED_MARKDOWN_CHARS,
                        &self.logger,
                    )
                    .await
                {
                    Ok(value) => value,
                    Err(render_error) => {
                        return Err(format!("{error} (Obscura render failed: {render_error})"))
                    }
                };
                let markdown = clean_markdown(&markdown);
                if markdown.is_empty() {
                    return Err(error);
                }
                let full_markdown: String =
                    markdown.chars().take(MAX_CACHED_MARKDOWN_CHARS).collect();
                let (limited_markdown, limited_truncated) =
                    apply_output_limits(&full_markdown, limit, max_tokens);
                let outcome = FetchOutcome {
                    url: url.to_string(),
                    status: Some(200),
                    title: String::new(),
                    markdown: limited_markdown,
                    method: "obscura".to_string(),
                    content_type: "text/html".to_string(),
                    truncated: limited_truncated || markdown.chars().count() > limit,
                    max_chars: limit,
                    max_tokens,
                    proxy: Some(slot.proxy.clone()),
                    proxy_port: slot.proxy_port(),
                    cache_status: "miss".to_string(),
                    requires_js: false,
                    warning: None,
                    cached_at: None,
                };
                self.store_cache(url, &outcome, &full_markdown).await;
                return Ok(outcome);
            }
        };

        let (full_markdown, full_truncated) =
            to_markdown(&response.body, MAX_CACHED_MARKDOWN_CHARS);
        let requires_js = looks_like_js_shell(&response.body, &full_markdown);
        let mut render_failed = false;
        let mut render_error: Option<String> = None;

        let has_valid_http = !requires_js && !full_markdown.trim().is_empty();
        if allow_render
            && self.config.render_enabled
            && !has_valid_http
            && (requires_js || legacy_render)
        {
            match self
                .render_pool
                .render_markdown(
                    url,
                    self.config.render_timeout_ms,
                    MAX_CACHED_MARKDOWN_CHARS,
                    &self.logger,
                )
                .await
            {
                Ok((rendered_raw, slot)) => {
                    let rendered = clean_markdown(&rendered_raw);
                    let acceptable = !rendered.is_empty()
                        && (!requires_js
                            || rendered.chars().count() > full_markdown.chars().count());
                    if acceptable {
                        let full_rendered: String =
                            rendered.chars().take(MAX_CACHED_MARKDOWN_CHARS).collect();
                        let (limited_markdown, limited_truncated) =
                            apply_output_limits(&full_rendered, limit, max_tokens);
                        let outcome = FetchOutcome {
                            url: response.url.clone(),
                            status: Some(response.status as i64),
                            title: response.title.clone(),
                            markdown: limited_markdown,
                            method: "obscura".to_string(),
                            content_type: if response.content_type.is_empty() {
                                "text/html".to_string()
                            } else {
                                response.content_type.clone()
                            },
                            truncated: limited_truncated || rendered.chars().count() > limit,
                            max_chars: limit,
                            max_tokens,
                            proxy: Some(slot.proxy.clone()),
                            proxy_port: slot.proxy_port(),
                            cache_status: "miss".to_string(),
                            requires_js: false,
                            warning: None,
                            cached_at: None,
                        };
                        self.store_cache(url, &outcome, &full_rendered).await;
                        return Ok(outcome);
                    }
                    render_failed = true;
                    render_error =
                        Some("rendered content was not longer than static content".to_string());
                }
                Err(error) => {
                    render_failed = true;
                    render_error = Some(error);
                }
            }
        }

        let mut final_markdown = full_markdown.clone();
        let mut warning = None;
        if requires_js {
            let mut note = JS_SHELL_WARNING.to_string();
            if let Some(error) = &render_error {
                note = format!("{note} ({})", short_error(error));
            }
            warning = Some(note);
            if final_markdown.is_empty() {
                final_markdown = JS_SHELL_NOTE.to_string();
            } else if final_markdown.chars().count() < 300 {
                final_markdown = format!("{}\n\n{}", JS_SHELL_NOTE, final_markdown);
            }
        } else if allow_render && legacy_render && render_failed {
            warning = Some(match render_error {
                Some(error) => format!("{RENDER_FALLBACK_WARNING} ({})", short_error(&error)),
                None => RENDER_FALLBACK_WARNING.to_string(),
            });
        }
        let (markdown, limited_truncated) = apply_output_limits(&final_markdown, limit, max_tokens);
        let truncated =
            full_truncated || limited_truncated || final_markdown.chars().count() > limit;
        let outcome = FetchOutcome {
            url: response.url.clone(),
            status: Some(response.status as i64),
            title: response.title.clone(),
            markdown,
            method: "http".to_string(),
            content_type: response.content_type.clone(),
            truncated,
            max_chars: limit,
            max_tokens,
            proxy: response.proxy.clone(),
            proxy_port: HttpFetcher::proxy_port(response.proxy.as_deref()),
            cache_status: "miss".to_string(),
            requires_js,
            warning,
            cached_at: None,
        };
        if !requires_js && !final_markdown.is_empty() {
            self.store_cache(url, &outcome, &final_markdown).await;
        }
        Ok(outcome)
    }

    pub async fn record_fetch(
        &self,
        url: &str,
        status: Option<i64>,
        elapsed_ms: i64,
        proxy_port: Option<&str>,
        proxy_route: Option<&str>,
        error_type: Option<&str>,
    ) {
        self.db
            .record_fetch(url, status, elapsed_ms, proxy_port, proxy_route, error_type)
            .await;
    }

    pub async fn recent_fetches(
        &self,
        query: &str,
        status: &str,
        limit: i64,
        offset: i64,
    ) -> (i64, Vec<FetchRecord>) {
        self.db.list_fetches(query, status, limit, offset).await
    }

    pub async fn validate(&self, url: &str) -> Result<(), String> {
        validate_public_url(url, &self.settings).await
    }
}

fn truncate_chars(value: &str, limit: usize) -> (String, bool) {
    let truncated = value.chars().count() > limit;
    (value.chars().take(limit).collect(), truncated)
}

fn apply_output_limits(value: &str, max_chars: usize, max_tokens: Option<usize>) -> (String, bool) {
    let (mut output, mut truncated) = truncate_chars(value, max_chars);
    if let Some(limit) = max_tokens.filter(|limit| *limit > 0) {
        let (trimmed, token_truncated) = truncate_to_token_budget(&output, limit);
        if token_truncated {
            truncated = true;
        }
        output = trimmed;
    }
    (output, truncated)
}

fn short_error(value: &str) -> String {
    value.chars().take(200).collect()
}
