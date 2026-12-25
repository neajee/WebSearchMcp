use futures::future::join_all;
use std::time::Instant;
use websearch_core::models::{ContentMode, ContentOptions, SearchResult};
use websearch_fetch::content::JS_SHELL_NOTE;
use websearch_fetch::FetchService;

#[derive(Clone, Debug, Default)]
pub struct ContentEnrichmentReport {
    pub attempted: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub ms: u64,
}

pub fn truncate_content(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let head: String = trimmed.chars().take(max_chars).collect();
    let head = head.trim_end();
    if head.ends_with('…') {
        head.to_string()
    } else {
        format!("{head}…")
    }
}

/// Second-stage content enrichment for the top search results.
///
/// `highlight` uses static HTTP fetch + readability cleaning only and truncates
/// each result to `content_chars`. `full` fetches the cleaned Markdown up to
/// `content_chars` and allows the existing Obscura fallback only when the
/// static HTTP result is missing or looks like a JavaScript shell.
pub async fn enrich_results(
    fetch: &FetchService,
    results: &mut [SearchResult],
    options: ContentOptions,
) -> ContentEnrichmentReport {
    if options.mode == ContentMode::None || options.top_k == 0 {
        return ContentEnrichmentReport::default();
    }
    let targets: Vec<usize> = results
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            item.content.is_none()
                && (item.url.starts_with("http://") || item.url.starts_with("https://"))
        })
        .map(|(index, _)| index)
        .take(options.top_k)
        .collect();
    if targets.is_empty() {
        return ContentEnrichmentReport::default();
    }
    let started = Instant::now();
    let render = options.mode == ContentMode::Full;
    let fetch_limit = match options.mode {
        ContentMode::Highlight => options
            .content_chars
            .saturating_mul(2)
            .clamp(1_000, 20_000),
        ContentMode::Full => options.content_chars,
        ContentMode::None => return ContentEnrichmentReport::default(),
    };
    let futures = targets.iter().map(|&index| {
        let url = results[index].url.clone();
        async move {
            let outcome = fetch.fetch(&url, Some(fetch_limit), render, None).await;
            (index, outcome)
        }
    });
    let outcomes = join_all(futures).await;
    let attempted = outcomes.len();
    let mut succeeded = 0usize;
    let mut failed = 0usize;
    for (index, outcome) in outcomes {
        match outcome {
            Ok(outcome) => {
                let markdown = outcome.markdown.trim();
                let js_shell = markdown.is_empty()
                    || markdown == JS_SHELL_NOTE
                    || markdown.starts_with(JS_SHELL_NOTE);
                if js_shell {
                    failed += 1;
                    continue;
                }
                let content = match options.mode {
                    ContentMode::Highlight => truncate_content(markdown, options.content_chars),
                    ContentMode::Full => markdown.to_string(),
                    ContentMode::None => String::new(),
                };
                results[index].content = Some(content);
                succeeded += 1;
            }
            Err(_) => failed += 1,
        }
    }
    ContentEnrichmentReport {
        attempted,
        succeeded,
        failed,
        ms: started.elapsed().as_millis() as u64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_highlight_content_by_chars() {
        assert_eq!(truncate_content("abcdef", 10), "abcdef");
        assert_eq!(truncate_content("abcdef", 3), "abc…");
        assert_eq!(truncate_content("一二三四五", 3), "一二三…");
        assert_eq!(truncate_content("  abcdef  ", 3), "abc…");
    }
}
