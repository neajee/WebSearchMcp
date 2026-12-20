//! Static HTTP fetching with proxy rotation and browser-like request handling.

use crate::content::title_from_html;
use futures::StreamExt;
use std::sync::Mutex;
use std::time::Duration;
use url::Url;
use websearch_core::config::Config;
use websearch_core::runtime_settings::SettingsStore;
use websearch_core::security::validate_public_url;
use wreq::redirect::Policy;
use wreq::Client;
use wreq_util::Emulation;

const MAX_REDIRECTS: usize = 6;
const REDIRECT_STATUSES: &[u16] = &[301, 302, 303, 307, 308];

#[derive(Clone, Debug)]
pub struct HttpFetchResponse {
    pub url: String,
    pub status: u16,
    pub content_type: String,
    pub title: String,
    pub body: String,
    pub proxy: Option<String>,
}

pub struct HttpFetcher {
    config: Config,
    settings: SettingsStore,
    preferred_proxy: Mutex<Option<String>>,
}

impl HttpFetcher {
    pub fn new(config: Config, settings: SettingsStore) -> Self {
        Self {
            config,
            settings,
            preferred_proxy: Mutex::new(None),
        }
    }

    pub fn proxy_port(proxy: Option<&str>) -> Option<String> {
        proxy.and_then(|value| {
            Url::parse(value)
                .ok()
                .and_then(|url| url.port().map(|port| port.to_string()))
        })
    }

    fn proxy_order(&self) -> Vec<Option<String>> {
        let runtime = self.settings.snapshot();
        let proxies = runtime.fetch_proxies;
        if proxies.is_empty() {
            return vec![None];
        }
        let preferred = self
            .preferred_proxy
            .lock()
            .ok()
            .and_then(|guard| guard.clone());
        let mut ordered = Vec::with_capacity(proxies.len());
        if let Some(preferred) = preferred {
            if proxies.contains(&preferred) {
                ordered.push(Some(preferred));
            }
        }
        for proxy in proxies {
            let candidate = Some(proxy);
            if !ordered.contains(&candidate) {
                ordered.push(candidate);
            }
        }
        ordered
    }

    fn remember_proxy(&self, proxy: &Option<String>) {
        if proxy.is_some() {
            if let Ok(mut guard) = self.preferred_proxy.lock() {
                *guard = proxy.clone();
            }
        }
    }

    pub async fn fetch(&self, initial_url: &str) -> Result<HttpFetchResponse, String> {
        validate_public_url(initial_url, &self.settings).await?;
        let mut last_error = "request failed".to_string();
        for proxy in &self.proxy_order() {
            match self
                .fetch_with_redirects(initial_url, proxy.as_deref())
                .await
            {
                Ok(response) => {
                    self.remember_proxy(proxy);
                    return Ok(response);
                }
                Err(error) => last_error = error,
            }
        }
        Err(format!(
            "Fetch failed via all configured proxies ({last_error})"
        ))
    }

    async fn fetch_with_redirects(
        &self,
        initial_url: &str,
        proxy: Option<&str>,
    ) -> Result<HttpFetchResponse, String> {
        let mut current = initial_url.to_string();
        for _ in 0..MAX_REDIRECTS {
            let response = self.request_once(&current, proxy).await?;
            if REDIRECT_STATUSES.contains(&response.status) {
                let next = Url::parse(&current)
                    .and_then(|base| base.join(&response.body))
                    .map_err(|_| "Invalid redirect location".to_string())?;
                validate_public_url(next.as_str(), &self.settings).await?;
                current = next.to_string();
                continue;
            }
            return Ok(response);
        }
        Err("Too many redirects".to_string())
    }

    async fn request_once(
        &self,
        url: &str,
        proxy: Option<&str>,
    ) -> Result<HttpFetchResponse, String> {
        let runtime = self.settings.snapshot();
        let timeout = if runtime.fetch_proxies.is_empty() {
            self.config.fetch_timeout
        } else {
            self.config
                .fetch_timeout
                .min(self.config.fetch_proxy_timeout)
        };
        let mut builder = Client::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs_f64(timeout.max(0.5)))
            .emulation(Emulation::Chrome136);
        if let Some(proxy) = proxy {
            builder = builder.proxy(wreq::Proxy::all(proxy).map_err(|e| e.to_string())?);
        }
        let client = builder.build().map_err(|e| e.to_string())?;
        let response = client.get(url).send().await.map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let content_type = header(&response, wreq::header::CONTENT_TYPE).unwrap_or_default();
        let location = header(&response, wreq::header::LOCATION);
        if REDIRECT_STATUSES.contains(&status) {
            return Ok(HttpFetchResponse {
                url: url.to_string(),
                status,
                content_type,
                title: String::new(),
                body: location.unwrap_or_default(),
                proxy: proxy.map(str::to_string),
            });
        }
        let max_bytes = self.config.max_fetch_bytes;
        if let Some(length) = header(&response, wreq::header::CONTENT_LENGTH) {
            if let Ok(parsed) = length.parse::<usize>() {
                if parsed > max_bytes {
                    return Err("Page exceeds MAX_FETCH_BYTES".to_string());
                }
            }
        }
        let mut stream = response.bytes_stream();
        let mut bytes = Vec::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| e.to_string())?;
            if bytes.len() + chunk.len() > max_bytes {
                return Err("Page exceeds MAX_FETCH_BYTES".to_string());
            }
            bytes.extend_from_slice(&chunk);
        }
        let body = String::from_utf8_lossy(&bytes).into_owned();
        let title = title_from_html(&body);
        Ok(HttpFetchResponse {
            url: url.to_string(),
            status,
            content_type,
            title,
            body,
            proxy: proxy.map(str::to_string),
        })
    }
}

fn header(response: &wreq::Response, name: wreq::header::HeaderName) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
}

/// Compatibility shim for BoringSSL objects built against newer glibc
/// headers that redirect strtoull to __isoc23_strtoull. Keeping this symbol
/// local avoids a GLIBC_2.38 runtime requirement on Debian bookworm.
#[no_mangle]
pub unsafe extern "C" fn __isoc23_strtoull(
    nptr: *const std::ffi::c_char,
    endptr: *mut *mut std::ffi::c_char,
    base: std::ffi::c_int,
) -> u64 {
    unsafe extern "C" {
        fn strtoull(
            nptr: *const std::ffi::c_char,
            endptr: *mut *mut std::ffi::c_char,
            base: std::ffi::c_int,
        ) -> u64;
    }
    unsafe { strtoull(nptr, endptr, base) }
}
