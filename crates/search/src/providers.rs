//! Downstream search MCP providers (Exa, Parallel, Firecrawl, Context.dev).

use crate::exa::ExaClient;
use websearch_core::models::SearchResult;
use websearch_fetch::McpProviderClient;

#[derive(Clone)]
pub enum SearchProvider {
    Exa(ExaClient),
    Mcp(McpProviderClient),
}

impl SearchProvider {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Exa(_) => "exa",
            Self::Mcp(client) => client.name(),
        }
    }

    pub fn enabled(&self) -> bool {
        match self {
            Self::Exa(client) => client.enabled(),
            Self::Mcp(client) => client.enabled(),
        }
    }

    pub async fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchResult>, String> {
        match self {
            Self::Exa(client) => client.search(query, limit).await,
            Self::Mcp(client) => client.search(query, limit).await,
        }
    }
}
