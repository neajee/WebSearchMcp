use crate::api;
use crate::mcp;
use crate::state::AppState;
use axum::http::{header, HeaderValue, Method};
use axum::routing::any;
use axum::Router;
use std::sync::Arc;
use tower_http::cors::{AllowOrigin, CorsLayer};

pub fn build_router(state: AppState) -> Router {
    let origins: Vec<HeaderValue> = state
        .config
        .cors_origins
        .iter()
        .filter_map(|origin| HeaderValue::from_str(origin).ok())
        .collect();
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers(tower_http::cors::Any)
        .allow_private_network(true)
        .expose_headers([header::HeaderName::from_static("mcp-session-id")]);
    Router::new()
        .merge(api::router())
        .route("/mcp", any(mcp::handle))
        .layer(cors)
        .with_state(Arc::new(state))
}
