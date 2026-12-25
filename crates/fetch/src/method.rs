//! Fetch modes exposed by `fetch_page` / `POST /fetch`.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FetchMethod {
    /// Static HTTP first, resident Obscura renderer when content is missing or JS-only.
    #[default]
    Auto,
    /// Static HTTP fetch only.
    Http,
    /// Force the resident Obscura renderer.
    Obscura,
    /// Native RustXNG readable-text extraction (`read_page` pipeline).
    ReadPage,
    /// Native RustXNG structure-preserving Markdown scrape (`scrape_page` pipeline).
    ScrapePage,
    /// Keyless Parallel MCP `web_fetch`.
    Parallel,
    /// Keyless Firecrawl MCP `firecrawl_scrape`.
    Firecrawl,
    /// Keyless Context.dev MCP `scrape`.
    Context,
}

impl FetchMethod {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "auto" | "default" => Some(Self::Auto),
            "http" | "static" => Some(Self::Http),
            "obscura" | "ob" | "browser" | "render" => Some(Self::Obscura),
            "read" | "read_page" | "readpage" => Some(Self::ReadPage),
            "scrape" | "scrape_page" | "scrapepage" | "markdown" => Some(Self::ScrapePage),
            "parallel" | "parallel_mcp" => Some(Self::Parallel),
            "firecrawl" | "firecrawl_scrape" => Some(Self::Firecrawl),
            "context" | "contextdev" | "context_dev" => Some(Self::Context),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Http => "http",
            Self::Obscura => "obscura",
            Self::ReadPage => "read_page",
            Self::ScrapePage => "scrape_page",
            Self::Parallel => "parallel",
            Self::Firecrawl => "firecrawl",
            Self::Context => "context",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_method_aliases() {
        assert_eq!(FetchMethod::parse("auto"), Some(FetchMethod::Auto));
        assert_eq!(FetchMethod::parse("ob"), Some(FetchMethod::Obscura));
        assert_eq!(FetchMethod::parse("read"), Some(FetchMethod::ReadPage));
        assert_eq!(FetchMethod::parse("scrape_page"), Some(FetchMethod::ScrapePage));
        assert_eq!(FetchMethod::parse("parallel"), Some(FetchMethod::Parallel));
        assert_eq!(FetchMethod::parse("firecrawl"), Some(FetchMethod::Firecrawl));
        assert_eq!(FetchMethod::parse("context_dev"), Some(FetchMethod::Context));
        assert_eq!(FetchMethod::parse("bogus"), None);
    }
}
