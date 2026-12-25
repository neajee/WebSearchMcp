use crate::breaker::EngineBreaker;
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;
use websearch_core::models::SearchResult;

#[derive(Clone, Debug, Default)]
pub struct RustXngSearch {
    pub results: Vec<SearchResult>,
    pub unresponsive_engines: Vec<(String, String)>,
    pub suspended_engines: Vec<(String, String, u64)>,
}

#[derive(Clone)]
pub struct RustXngClient {
    base_url: String,
    client: reqwest::Client,
    breaker: Arc<EngineBreaker>,
}

impl RustXngClient {
    pub fn new(base_url: String) -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            base_url,
            client,
            breaker: Arc::new(EngineBreaker::new()),
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn filter_engines(&self, engines: &[String]) -> (Vec<String>, Vec<String>) {
        self.breaker.filter_allowed(engines)
    }

    pub fn record_engine_outcomes(
        &self,
        unresponsive: &[(String, String)],
        suspended: &[(String, String, u64)],
        successful: &[String],
    ) {
        for (name, reason) in unresponsive {
            if !name.eq_ignore_ascii_case("unknown") {
                self.breaker.record_unresponsive(name, reason);
            }
        }
        for (name, reason, seconds) in suspended {
            self.breaker.record_suspended(name, reason, *seconds);
        }
        self.breaker.record_success(successful);
    }

    pub fn open_engines(&self) -> Vec<String> {
        self.breaker.open_engines()
    }

    pub async fn healthz(&self) -> Result<(), String> {
        let response = self
            .client
            .get(format!("{}/healthz", self.base_url))
            .send()
            .await
            .map_err(|e| format!("request failed: {e}"))?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(format!("HTTP {}", response.status()))
        }
    }

    pub async fn config(&self) -> Result<Value, String> {
        let response = self
            .client
            .get(format!("{}/config", self.base_url))
            .send()
            .await
            .map_err(|e| format!("request failed: {e}"))?;
        if !response.status().is_success() {
            return Err(format!("HTTP {}", response.status()));
        }
        response.json::<Value>().await.map_err(|e| e.to_string())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn search(
        &self,
        query: &str,
        categories: Option<Vec<String>>,
        engines: Option<Vec<String>>,
        pageno: i64,
        time_range: Option<&str>,
        language: Option<&str>,
        safesearch: i64,
        max_results: usize,
    ) -> Result<RustXngSearch, String> {
        let mut params: Vec<(String, String)> = vec![
            ("q".to_string(), query.to_string()),
            ("format".to_string(), "json".to_string()),
            (
                "max_results".to_string(),
                max_results.clamp(1, 200).to_string(),
            ),
            ("pageno".to_string(), pageno.max(1).to_string()),
            ("safesearch".to_string(), safesearch.clamp(0, 2).to_string()),
        ];
        if let Some(list) = categories {
            let filtered: Vec<String> = list
                .into_iter()
                .map(|item| item.trim().to_string())
                .filter(|item| !item.is_empty())
                .collect();
            if !filtered.is_empty() {
                params.push(("categories".to_string(), filtered.join(",")));
            }
        }
        if let Some(list) = engines {
            let filtered: Vec<String> = list
                .into_iter()
                .map(|item| item.trim().to_string())
                .filter(|item| !item.is_empty())
                .collect();
            if !filtered.is_empty() {
                params.push(("engines".to_string(), filtered.join(",")));
                params.push(("strict_engines".to_string(), "1".to_string()));
            }
        }
        if let Some(value) = time_range.filter(|value| !value.trim().is_empty()) {
            params.push(("time_range".to_string(), value.to_string()));
        }
        if let Some(value) = language.filter(|value| !value.trim().is_empty()) {
            params.push(("language".to_string(), value.to_string()));
        }
        let url = format!("{}/search", self.base_url);
        let mut last_error = String::new();
        let mut data: Option<Value> = None;
        for attempt in 0..2 {
            let response = match self.client.get(&url).query(&params).send().await {
                Ok(response) => response,
                Err(error) => {
                    last_error = format!("request failed: {error}");
                    if attempt == 0 {
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        continue;
                    }
                    return Err(last_error);
                }
            };
            let status = response.status();
            if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                let text = response.text().await.unwrap_or_default();
                let detail: String = text.chars().take(300).collect();
                last_error = format!("HTTP {}: {}", status, detail);
                if attempt == 0 {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    continue;
                }
                return Err(last_error);
            }
            if !status.is_success() {
                let text = response.text().await.unwrap_or_default();
                let detail: String = text.chars().take(300).collect();
                return Err(format!("HTTP {}: {}", status, detail));
            }
            match response.json::<Value>().await {
                Ok(value) => {
                    data = Some(value);
                    break;
                }
                Err(error) => {
                    last_error = error.to_string();
                    if attempt == 0 {
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        continue;
                    }
                    return Err(last_error);
                }
            }
        }
        let data = data.ok_or(last_error)?;
        let items = data
            .get("results")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut results = Vec::new();
        for item in items {
            let title = item
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let url = item
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if title.is_empty() && url.is_empty() {
                continue;
            }
            let snippet = item
                .get("content")
                .or_else(|| item.get("snippet"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let engine = item
                .get("engine")
                .and_then(Value::as_str)
                .map(str::to_string);
            let engines = item
                .get("engines")
                .and_then(Value::as_array)
                .map(|values| {
                    values
                        .iter()
                        .filter_map(|value| value.as_str().map(str::to_string))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let score = item.get("score").and_then(Value::as_f64);
            let published_date = item
                .get("publishedDate")
                .or_else(|| item.get("published_date"))
                .and_then(Value::as_str)
                .map(str::to_string);
            results.push(SearchResult {
                title,
                url,
                snippet,
                engine,
                engines,
                score,
                published_date,
                query_index: 0,
                rank: 0,
                content: None,
            });
        }
        let mut unresponsive_engines = Vec::new();
        if let Some(items) = data.get("unresponsive_engines").and_then(Value::as_array) {
            for item in items {
                if let Some(values) = item.as_array() {
                    let name = values
                        .first()
                        .and_then(Value::as_str)
                        .unwrap_or("unknown")
                        .to_string();
                    let reason = values
                        .get(1)
                        .and_then(Value::as_str)
                        .unwrap_or("unavailable")
                        .to_string();
                    unresponsive_engines.push((name, reason));
                } else if let Some(text) = item.as_str() {
                    unresponsive_engines.push(("unknown".to_string(), text.to_string()));
                }
            }
        }
        let mut suspended_engines = Vec::new();
        if let Some(items) = data.get("suspended_engines").and_then(Value::as_array) {
            for item in items {
                let Some(name) = item.get("engine").and_then(Value::as_str) else {
                    continue;
                };
                let reason = item
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("suspended");
                let seconds_remaining = item
                    .get("seconds_remaining")
                    .and_then(Value::as_u64)
                    .unwrap_or(60);
                suspended_engines.push((name.to_string(), reason.to_string(), seconds_remaining));
            }
        }
        Ok(RustXngSearch {
            results,
            unresponsive_engines,
            suspended_engines,
        })
    }
}
