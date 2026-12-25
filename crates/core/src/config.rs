use std::env;
use std::path::PathBuf;

fn env_flag(name: &str, default: bool) -> bool {
    match env::var(name) {
        Ok(value) if !value.trim().is_empty() => matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        _ => default,
    }
}

fn env_list(name: &str) -> Vec<String> {
    env::var(name)
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect()
}

fn env_float(name: &str, default: f64) -> f64 {
    env::var(name)
        .ok()
        .and_then(|value| value.trim().parse::<f64>().ok())
        .unwrap_or(default)
}

fn env_u64(name: &str, default: u64) -> u64 {
    env::var(name)
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(default)
}

fn database_url_from_env() -> String {
    if let Ok(value) = env::var("DATABASE_URL") {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    let Ok(host) = env::var("PGHOST") else {
        return String::new();
    };
    let host = host.trim();
    if host.is_empty() {
        return String::new();
    }
    let port = env::var("PGPORT").unwrap_or_else(|_| "5432".to_string());
    let user = env::var("PGUSER").unwrap_or_else(|_| "root".to_string());
    let password = env::var("PGPASSWORD").unwrap_or_default();
    let database = env::var("PGDATABASE").unwrap_or_else(|_| "websearch".to_string());
    let credentials = if password.is_empty() {
        user
    } else {
        format!("{user}:{password}")
    };
    format!("postgres://{credentials}@{host}:{port}/{database}")
}

#[derive(Clone, Debug)]
pub struct McpProviderConfig {
    pub enabled: bool,
    pub url: String,
    pub proxy: String,
    pub num_results: usize,
    pub timeout_ms: u64,
    pub min_interval_ms: u64,
}

fn mcp_provider_config(
    prefix: &str,
    default_url: &str,
    default_timeout_ms: u64,
) -> McpProviderConfig {
    let key = |suffix: &str| format!("{prefix}_{suffix}");
    McpProviderConfig {
        enabled: env_flag(&key("ENABLED"), true),
        url: env::var(key("MCP_URL"))
            .unwrap_or_else(|_| default_url.to_string())
            .trim()
            .to_string(),
        proxy: env::var(key("PROXY"))
            .unwrap_or_default()
            .trim()
            .to_string(),
        num_results: env_u64(&key("NUM_RESULTS"), 8).clamp(1, 20) as usize,
        timeout_ms: env_u64(&key("TIMEOUT_MS"), default_timeout_ms).max(1_000),
        min_interval_ms: env_u64(&key("MIN_INTERVAL_MS"), 2_000),
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub port: u16,
    pub database_path: PathBuf,
    pub database_url: String,
    pub console_html: PathBuf,
    pub rustxng_url: String,
    pub rustxng_fetch_urls: Vec<String>,
    pub rustxng_research_url: String,
    pub obscura_bin: String,
    pub obscura_mcp_url: String,
    pub obscura_render_urls: Vec<String>,
    pub obscura_render_proxies: Vec<String>,
    pub render_enabled: bool,
    pub render_timeout_ms: u64,
    pub render_concurrency: usize,
    pub search_concurrency: usize,
    pub search_min_interval_ms: u64,
    pub proxy_core_port: u16,
    pub proxy_core_api_port: u16,
    pub proxy_core_data_dir: PathBuf,
    pub exa_enabled: bool,
    pub exa_mcp_url: String,
    pub exa_proxy: String,
    pub exa_api_key: String,
    pub exa_num_results: usize,
    pub exa_timeout_ms: u64,
    pub exa_min_interval_ms: u64,
    pub parallel: McpProviderConfig,
    pub firecrawl: McpProviderConfig,
    pub context: McpProviderConfig,
    pub fetch_timeout: f64,
    pub fetch_proxy_timeout: f64,
    pub research_timeout_ms: u64,
    pub fetch_concurrency: usize,
    pub max_fetch_bytes: usize,
    pub max_text_chars: usize,
    pub fetch_proxies: Vec<String>,
    pub obscura_proxies: Vec<String>,
    pub outbound_proxy: String,
    pub cors_origins: Vec<String>,
    pub log_level: String,
    pub log_retention_days: u64,
    pub log_max_rows: u64,
    pub backup_hours: u64,
    pub backup_keep: usize,
    pub overrides_path: PathBuf,
    pub restart_request_path: PathBuf,
    pub engine_status_path: PathBuf,
    pub engine_snapshot_path: PathBuf,
}

fn default_database_path() -> PathBuf {
    env::var("SEARCH_CACHE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/var/lib/web-search-mcp/search.sqlite3"))
}

fn resolve_data_path(file_name: &str) -> PathBuf {
    let database = default_database_path();
    database
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join(file_name)
}

impl Config {
    pub fn from_env() -> Self {
        let database_path = default_database_path();
        let outbound_proxy = env::var("OUTBOUND_PROXY")
            .unwrap_or_default()
            .trim()
            .to_string();
        let fetch_proxies = {
            let configured = env_list("FETCH_PROXIES");
            if configured.is_empty() {
                if outbound_proxy.is_empty() {
                    Vec::new()
                } else {
                    vec![outbound_proxy.clone()]
                }
            } else {
                configured
            }
        };
        let obscura_proxies = {
            let configured = env_list("OBSCURA_PROXY");
            if !configured.is_empty() {
                configured
            } else if !outbound_proxy.is_empty() {
                vec![outbound_proxy.clone()]
            } else if let Some(first) = fetch_proxies.first() {
                if let Some(host) = url::Url::parse(first)
                    .ok()
                    .and_then(|url| url.host_str().map(str::to_string))
                {
                    let host_part = if host.contains(':') && !host.starts_with('[') {
                        format!("[{}]", host)
                    } else {
                        host
                    };
                    vec![format!("http://{}:7890", host_part)]
                } else {
                    vec![first.clone()]
                }
            } else {
                vec!["http://host.docker.internal:7890".to_string()]
            }
        };
        let console_html = env::var("MCP_CONSOLE_HTML")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("/opt/websearch/index.html"));
        Self {
            port: env_u64("PORT", 8000) as u16,
            database_path,
            database_url: database_url_from_env(),
            console_html,
            rustxng_url: env::var("RUSTXNG_URL")
                .unwrap_or_else(|_| "http://127.0.0.1:29483".to_string())
                .trim_end_matches('/')
                .to_string(),
            rustxng_fetch_urls: {
                let configured = env_list("RUSTXNG_FETCH_URLS");
                if configured.is_empty() {
                    (0..5)
                        .map(|index| format!("http://127.0.0.1:{}", 29486 + index))
                        .collect()
                } else {
                    configured
                }
            },
            rustxng_research_url: env::var("RUSTXNG_RESEARCH_URL")
                .unwrap_or_else(|_| "http://127.0.0.1:29491".to_string())
                .trim_end_matches('/')
                .to_string(),
            obscura_bin: env::var("OBSCURA_BIN").unwrap_or_else(|_| "obscura".to_string()),
            obscura_mcp_url: env::var("OBSCURA_MCP_URL")
                .unwrap_or_default()
                .trim()
                .to_string(),
            obscura_render_urls: env_list("OBSCURA_RENDER_URLS"),
            obscura_render_proxies: env_list("OBSCURA_RENDER_PROXIES"),
            render_enabled: env_flag("RENDER_ENABLED", true),
            render_timeout_ms: env_u64("RENDER_TIMEOUT_MS", 8_000).max(500),
            render_concurrency: env_u64("RENDER_CONCURRENCY", 20).clamp(1, 20) as usize,
            search_concurrency: env_u64("SEARCH_CONCURRENCY", 2).clamp(1, 5) as usize,
            search_min_interval_ms: env_u64("SEARCH_MIN_INTERVAL_MS", 1000),
            proxy_core_port: env_u64(
                "PROXY_CORE_PORT",
                crate::proxy::DEFAULT_PROXY_CORE_PORT as u64,
            )
            .clamp(1, 65535) as u16,
            proxy_core_api_port: env_u64(
                "PROXY_CORE_API_PORT",
                crate::proxy::DEFAULT_PROXY_CORE_API_PORT as u64,
            )
            .clamp(1, 65535) as u16,
            proxy_core_data_dir: crate::proxy::data_dir_from_env(),
            exa_enabled: env_flag("EXA_ENABLED", true),
            exa_mcp_url: env::var("EXA_MCP_URL")
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "https://mcp.exa.ai/mcp".to_string()),
            exa_proxy: env::var("EXA_PROXY").unwrap_or_default(),
            exa_api_key: env::var("EXA_API_KEY").unwrap_or_default(),
            exa_num_results: env_u64("EXA_NUM_RESULTS", 8).clamp(1, 20) as usize,
            exa_timeout_ms: env_u64("EXA_TIMEOUT_MS", 8_000).max(1_000),
            exa_min_interval_ms: env_u64("EXA_MIN_INTERVAL_MS", 2_000),
            parallel: mcp_provider_config(
                "PARALLEL",
                "https://mcp.parallel.ai/mcp",
                8_000,
            ),
            firecrawl: mcp_provider_config(
                "FIRECRAWL",
                "https://mcp.firecrawl.dev/v2/mcp",
                10_000,
            ),
            context: mcp_provider_config(
                "CONTEXT",
                "https://mcp.context.dev/mcp",
                10_000,
            ),
            fetch_timeout: env_float("FETCH_TIMEOUT", 20.0),
            fetch_proxy_timeout: env_float("FETCH_PROXY_TIMEOUT", 2.0),
            research_timeout_ms: env_u64("RESEARCH_TIMEOUT_MS", 135_000).max(1_000),
            fetch_concurrency: env_u64("FETCH_CONCURRENCY", 20).max(1) as usize,
            max_fetch_bytes: env_u64("MAX_FETCH_BYTES", 5_000_000) as usize,
            max_text_chars: env_u64("MAX_TEXT_CHARS", 20_000) as usize,
            fetch_proxies,
            obscura_proxies,
            outbound_proxy,
            cors_origins: {
                let configured = env_list("MCP_CORS_ORIGINS");
                if configured.is_empty() {
                    vec![
                        "http://localhost:8090".to_string(),
                        "http://127.0.0.1:8090".to_string(),
                        "null".to_string(),
                    ]
                } else {
                    configured
                }
            },
            log_level: env::var("MCP_LOG_LEVEL").unwrap_or_else(|_| "INFO".to_string()),
            log_retention_days: env_u64("MCP_LOG_RETENTION_DAYS", 30),
            log_max_rows: env_u64("MCP_LOG_MAX_ROWS", 100_000),
            backup_hours: env_u64("SEARCH_CACHE_BACKUP_HOURS", 24),
            backup_keep: env_u64("SEARCH_CACHE_BACKUP_KEEP", 7) as usize,
            overrides_path: env::var("SEARXNG_ENGINE_OVERRIDES")
                .map(PathBuf::from)
                .unwrap_or_else(|_| resolve_data_path("searxng-engine-overrides.json")),
            restart_request_path: env::var("SEARXNG_RESTART_REQUEST")
                .map(PathBuf::from)
                .unwrap_or_else(|_| resolve_data_path("searxng-restart.request")),
            engine_status_path: env::var("SEARXNG_ENGINE_STATUS")
                .map(PathBuf::from)
                .unwrap_or_else(|_| resolve_data_path("searxng-engine-status.json")),
            engine_snapshot_path: env::var("SEARXNG_ENGINE_SNAPSHOT")
                .map(PathBuf::from)
                .unwrap_or_else(|_| resolve_data_path("searxng-engine-snapshot.json")),
        }
    }
}
