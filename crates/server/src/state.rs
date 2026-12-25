use std::sync::Arc;
use websearch_core::config::Config;
use websearch_core::logging::ServiceLogger;
use websearch_core::models::LogRecord;
use websearch_core::runtime_settings::SettingsStore;
use websearch_fetch::FetchService;
use websearch_search::SearchService;
use websearch_storage::{open_store, Store};

#[derive(Clone)]
pub struct AppState {
    pub config: Config,
    pub db: Arc<dyn Store>,
    pub settings: SettingsStore,
    pub logger: ServiceLogger,
    pub search: SearchService,
    pub fetch: FetchService,
}

impl AppState {
    pub async fn new(config: Config) -> (Self, tokio::sync::mpsc::UnboundedReceiver<LogRecord>) {
        let settings = SettingsStore::load(&config.database_path);
        let db = open_store(&config.database_url, &config.database_path)
            .await
            .expect("failed to open storage backend");
        let (log_tx, log_rx) = tokio::sync::mpsc::unbounded_channel();
        let logger = ServiceLogger::new(log_tx);
        let fetch = FetchService::new(config.clone(), db.clone(), settings.clone(), logger.clone());
        let mut providers = vec![websearch_search::providers::SearchProvider::Exa(
            websearch_search::exa::ExaClient::new(&config),
        )];
        providers.extend(
            fetch
                .mcp_providers()
                .into_iter()
                .map(websearch_search::providers::SearchProvider::Mcp),
        );
        let search = SearchService {
            db: db.clone(),
            rustxng: websearch_search::RustXngClient::new(config.rustxng_url.clone()),
            settings: Arc::new(settings.clone()),
            logger: logger.clone(),
            fetch: fetch.clone(),
            upstream_semaphore: Arc::new(tokio::sync::Semaphore::new(
                config.search_concurrency.max(1),
            )),
            upstream_spacing: Arc::new(tokio::sync::Mutex::new(tokio::time::Instant::now())),
            search_min_interval_ms: config.search_min_interval_ms,
            providers,
        };
        let state = Self {
            config,
            db,
            settings,
            logger,
            search,
            fetch,
        };
        (state, log_rx)
    }
}
