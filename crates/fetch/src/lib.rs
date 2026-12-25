pub mod content;
pub mod http_fetch;
pub mod mcp_providers;
pub mod method;
pub mod native;
pub mod obscura;
pub mod render_pool;
pub mod service;

pub use mcp_providers::{
    providers_from_config, McpProviderClient, ProviderFetchResult, ProviderKind,
};
pub use method::FetchMethod;
pub use native::{NativeFetchResult, NativeResearchOptions, RustXngNativeClient};
pub use obscura::{call_obscura_tool, probe_obscura_endpoint};
pub use render_pool::ObscuraRenderPool;
pub use service::{FetchOutcome, FetchService};
