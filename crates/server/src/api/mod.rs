pub mod cache;
pub mod engines;
pub mod health;
pub mod playground;
pub mod proxy_core;
pub mod settings;

use axum::routing::{get, post};
use axum::Router;
use std::sync::Arc;

use crate::state::AppState;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/healthz", get(health::healthz))
        .route("/", get(health::console_page))
        .route("/cache", get(health::console_page))
        .route("/cache/health", get(health::cache_health))
        .route("/cache/data", get(cache::list_cache))
        .route(
            "/cache/data/{cache_key}",
            get(cache::cache_detail)
                .patch(cache::mutate_cache)
                .delete(cache::mutate_cache),
        )
        .route(
            "/cache/data/{cache_key}/refresh",
            post(cache::refresh_cache),
        )
        .route("/cache/actions", post(cache::cache_actions))
        .route("/cache/export", get(cache::export_cache))
        .route("/cache/fetches", get(cache::fetch_records))
        .route("/cache/logs", get(cache::service_logs))
        .route(
            "/cache/settings",
            get(settings::get_settings).put(settings::save_settings),
        )
        .route(
            "/cache/searxng/engines",
            get(engines::list_engines)
                .put(engines::save_engines)
                .delete(engines::reset_engines),
        )
        .route(
            "/cache/proxy/subscriptions",
            get(proxy_core::list_subscriptions).put(proxy_core::save_subscriptions),
        )
        .route(
            "/cache/proxy/subscriptions/refresh",
            post(proxy_core::refresh_subscriptions),
        )
        .route("/cache/proxy/groups", get(proxy_core::list_groups))
        .route("/search", post(playground::test_search_stream))
        .route("/fetch", post(crate::fetch_api::fetch_batch_handler))
}
