use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use std::collections::{HashMap, HashSet};
use url::Url;
use websearch_core::models::SearchResult;
use websearch_core::ranking::tokens;
use websearch_core::url_utils::normalize_url;

const MAX_SNIPPET_CHARS: usize = 320;
const GITHUB_BOILERPLATE: &[&str] = &[
    "you signed in with another tab or window",
    "you switched accounts on another tab or window",
    "reload to refresh your session",
    "sign in to github",
    "skip to content",
];

fn trim_at_word_boundary(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let head: String = text.chars().take(max_chars).collect();
    let trimmed = match head.rfind(char::is_whitespace) {
        Some(index) if index > max_chars / 2 => &head[..index],
        _ => head.as_str(),
    };
    format!(
        "{}…",
        trimmed.trim_end_matches(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == '-')
    )
}

pub fn clean_snippet(input: &str) -> String {
    let mut text = input.replace('\n', " ").replace('\t', " ");
    text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = text.to_lowercase();
    if let Some(index) = GITHUB_BOILERPLATE
        .iter()
        .filter_map(|phrase| lower.find(phrase))
        .min()
    {
        text = text[..index].trim().to_string();
    }
    text = text
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, '·' | '-' | '|'))
        .to_string();
    let ends_ellipsis = text.ends_with("…") || text.ends_with("...");
    if ends_ellipsis {
        let stripped = text
            .trim_end_matches('…')
            .trim_end_matches('.')
            .trim_end()
            .to_string();
        let mut base = stripped;
        if let Some((prefix, last)) = base.rsplit_once(' ') {
            if !last.is_empty()
                && !last.ends_with(['.', '!', '?', '。', '！', '？'])
                && last.chars().count() <= 24
            {
                base = prefix.trim_end().to_string();
            }
        }
        text = format!(
            "{}…",
            base.trim_end_matches(|c: char| c.is_whitespace() || c == ',' || c == ';')
        );
    }
    trim_at_word_boundary(text.trim(), MAX_SNIPPET_CHARS)
}

fn clean_title(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn canonical_arxiv_id(id: &str) -> String {
    let trimmed = id.trim_end_matches('/');
    let without_pdf = trimmed.strip_suffix(".pdf").unwrap_or(trimmed);
    if let Some(position) = without_pdf.rfind('v') {
        let suffix = &without_pdf[position + 1..];
        if !suffix.is_empty() && suffix.chars().all(|ch| ch.is_ascii_digit()) {
            return without_pdf[..position].to_string();
        }
    }
    without_pdf.to_string()
}

pub fn dedupe_url_key(url: &str) -> String {
    let normalized = normalize_url(url);
    if let Some(rest) = normalized
        .strip_prefix("arxiv.org/")
        .or_else(|| normalized.strip_prefix("www.arxiv.org/"))
    {
        for prefix in ["abs/", "pdf/"] {
            if let Some(id) = rest.strip_prefix(prefix) {
                return format!("arxiv.org/abs/{}", canonical_arxiv_id(id));
            }
        }
    }
    normalized
}

fn github_repo_key(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_lowercase();
    if host != "github.com" && host != "www.github.com" {
        return None;
    }
    let segments: Vec<&str> = parsed
        .path_segments()?
        .filter(|segment| !segment.is_empty())
        .take(2)
        .collect();
    if segments.len() == 2 {
        Some(segments[1].to_lowercase())
    } else {
        None
    }
}

pub fn clean_and_rank(
    results: Vec<SearchResult>,
    query_index: usize,
) -> (Vec<SearchResult>, usize) {
    let mut cleaned: Vec<SearchResult> = results
        .into_iter()
        .map(|mut item| {
            item.title = clean_title(&item.title);
            item.snippet = clean_snippet(&item.snippet);
            item.query_index = query_index;
            item
        })
        .filter(|item| !item.url.trim().is_empty() || !item.title.is_empty())
        .collect();
    cleaned.sort_by(|a, b| {
        b.score
            .unwrap_or(f64::NEG_INFINITY)
            .partial_cmp(&a.score.unwrap_or(f64::NEG_INFINITY))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut seen_urls: HashSet<String> = HashSet::new();
    let mut seen_title_tokens: HashMap<String, Vec<String>> = HashMap::new();
    let mut seen_github_repos: HashSet<String> = HashSet::new();
    let mut output = Vec::new();
    let mut duplicates = 0usize;
    for item in cleaned {
        let canonical = dedupe_url_key(&item.url);
        let url_key = if canonical.is_empty() {
            item.url.to_lowercase()
        } else {
            canonical
        };
        if !seen_urls.insert(url_key) {
            duplicates += 1;
            continue;
        }
        let title_tokens = tokens(&item.title.to_lowercase());
        // Drop exact-title duplicates coming from different mirrors.
        let title_key = item.title.to_lowercase();
        if !title_key.is_empty() && seen_title_tokens.contains_key(&title_key) {
            duplicates += 1;
            continue;
        }
        if let Some(repo) = github_repo_key(&item.url) {
            if seen_github_repos.contains(&repo) {
                let duplicate_fork = seen_title_tokens.values().any(|existing| {
                    existing.iter().any(|token| token == &repo)
                        && websearch_core::ranking::jaccard(existing, &title_tokens) >= 0.30
                });
                if duplicate_fork || item.title.to_lowercase().contains(&repo) {
                    duplicates += 1;
                    continue;
                }
            }
            seen_github_repos.insert(repo);
        }
        seen_title_tokens.insert(title_key, title_tokens);
        output.push(item);
    }
    (output, duplicates)
}

pub fn sort_by_score(results: &mut [SearchResult]) {
    results.sort_by(|a, b| {
        b.score
            .unwrap_or(f64::NEG_INFINITY)
            .partial_cmp(&a.score.unwrap_or(f64::NEG_INFINITY))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
}

fn is_stopword(word: &str) -> bool {
    matches!(
        word,
        "the"
            | "a"
            | "an"
            | "of"
            | "in"
            | "for"
            | "to"
            | "and"
            | "or"
            | "is"
            | "are"
            | "with"
            | "on"
            | "by"
            | "from"
            | "at"
            | "as"
            | "how"
            | "what"
            | "why"
    )
}

pub fn rerank_by_query_relevance(results: &mut [SearchResult], query: &str) {
    let query_tokens: Vec<String> = tokens(query)
        .into_iter()
        .filter(|token| !is_stopword(token))
        .collect();
    if query_tokens.is_empty() {
        sort_by_score(results);
        return;
    }
    let query_set: HashSet<&String> = query_tokens.iter().collect();
    for item in results.iter_mut() {
        let title_tokens = tokens(&item.title.to_lowercase());
        let snippet_tokens = tokens(&item.snippet.to_lowercase());
        let title_set: HashSet<&String> = title_tokens.iter().collect();
        let snippet_set: HashSet<&String> = snippet_tokens.iter().collect();
        let title_matches = query_set
            .iter()
            .filter(|token| title_set.contains(**token))
            .count();
        let snippet_matches = query_set
            .iter()
            .filter(|token| snippet_set.contains(**token))
            .count();
        let title_coverage = title_matches as f64 / query_set.len() as f64;
        let snippet_coverage = snippet_matches as f64 / query_set.len() as f64;
        let base = item.score.unwrap_or(1.0).max(0.01);
        let adjusted = base * (0.35 + 1.30 * title_coverage + 0.35 * snippet_coverage);
        item.score = Some(adjusted);
    }
    sort_by_score(results);
}

fn parse_relative_age(text: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let lower = text.trim().to_lowercase();
    if lower == "just now" || lower == "now" {
        return Some(now);
    }
    if lower == "today" {
        return Some(now);
    }
    if lower == "yesterday" {
        return Some(now - Duration::days(1));
    }
    let head = lower.split('·').next().unwrap_or(&lower).trim();
    let parts: Vec<&str> = head.split_whitespace().collect();
    if parts.len() < 3 || parts.last() != Some(&"ago") {
        return None;
    }
    let amount = match parts[0] {
        "a" | "an" | "one" => 1_i64,
        value => value.parse::<i64>().ok()?,
    };
    let unit = parts[1].trim_end_matches('s');
    let duration = match unit {
        "second" => Duration::seconds(amount),
        "minute" => Duration::minutes(amount),
        "hour" => Duration::hours(amount),
        "day" => Duration::days(amount),
        "week" => Duration::weeks(amount),
        "month" => Duration::days(amount.saturating_mul(30)),
        "year" => Duration::days(amount.saturating_mul(365)),
        _ => return None,
    };
    Some(now - duration)
}

fn parse_absolute_date(text: &str) -> Option<DateTime<Utc>> {
    let trimmed = text.trim().split('·').next().unwrap_or(text).trim();
    if let Ok(parsed) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(parsed.with_timezone(&Utc));
    }
    const DATE_FORMATS: &[&str] = &[
        "%b %d, %Y",
        "%B %d, %Y",
        "%b %d %Y",
        "%B %d %Y",
        "%d %b %Y",
        "%d %B %Y",
        "%Y-%m-%d",
        "%Y/%m/%d",
        "%m/%d/%Y",
    ];
    for format in DATE_FORMATS {
        if let Ok(date) = NaiveDate::parse_from_str(trimmed, format) {
            if let Some(datetime) = date.and_hms_opt(0, 0, 0) {
                return Some(Utc.from_utc_datetime(&datetime));
            }
        }
    }
    None
}

pub fn parse_published_date(input: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    parse_relative_age(input, now).or_else(|| parse_absolute_date(input))
}

pub fn normalize_published_dates(results: &mut [SearchResult], now: DateTime<Utc>) {
    for item in results.iter_mut() {
        item.published_date = item
            .published_date
            .as_deref()
            .and_then(|value| parse_published_date(value, now))
            .map(|published| published.format("%Y-%m-%d").to_string());
    }
}

pub struct TimeRangeFilterOutcome {
    pub results: Vec<SearchResult>,
    pub dropped_out_of_range: usize,
    pub dropped_unknown_date: usize,
    pub dropped_by_engine: HashMap<String, usize>,
}

pub fn filter_by_time_range(
    results: Vec<SearchResult>,
    time_range: &str,
    now: DateTime<Utc>,
) -> TimeRangeFilterOutcome {
    let max_age = match time_range.trim().to_lowercase().as_str() {
        "day" => Duration::days(1),
        "week" => Duration::days(7),
        "month" => Duration::days(30),
        "year" => Duration::days(365),
        _ => {
            return TimeRangeFilterOutcome {
                results,
                dropped_out_of_range: 0,
                dropped_unknown_date: 0,
                dropped_by_engine: HashMap::new(),
            }
        }
    };
    let cutoff = now - max_age;
    let mut kept = Vec::new();
    let mut dropped_out_of_range = 0;
    let mut dropped_unknown_date = 0;
    let mut dropped_by_engine: HashMap<String, usize> = HashMap::new();
    let mut record_drop = |item: &SearchResult| {
        let engine = item
            .engine
            .clone()
            .or_else(|| item.engines.first().cloned())
            .unwrap_or_else(|| "unknown".to_string());
        *dropped_by_engine.entry(engine).or_default() += 1;
    };
    for item in results {
        let Some(raw_date) = item.published_date.as_deref() else {
            dropped_unknown_date += 1;
            record_drop(&item);
            continue;
        };
        match parse_published_date(raw_date, now) {
            Some(published) if published >= cutoff => kept.push(item),
            Some(_) => {
                dropped_out_of_range += 1;
                record_drop(&item);
            }
            None => {
                dropped_unknown_date += 1;
                record_drop(&item);
            }
        }
    }
    TimeRangeFilterOutcome {
        results: kept,
        dropped_out_of_range,
        dropped_unknown_date,
        dropped_by_engine,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(title: &str, url: &str, snippet: &str, score: f64) -> SearchResult {
        SearchResult {
            title: title.to_string(),
            url: url.to_string(),
            snippet: snippet.to_string(),
            engine: Some("test".to_string()),
            engines: vec!["test".to_string()],
            score: Some(score),
            published_date: None,
            query_index: 0,
            rank: 0,
        }
    }

    #[test]
    fn cleans_github_boilerplate_and_ellipsis() {
        let cleaned = clean_snippet("Useful content here. You signed in with another tab or window. Reload to refresh your session.");
        assert_eq!(cleaned, "Useful content here.");
        let cleaned = clean_snippet("A long snippet that is cut in the mid transfor…");
        assert_eq!(cleaned, "A long snippet that is cut in the mid…");
    }

    #[test]
    fn deduplicates_github_forks_and_sorts_scores() {
        let items = vec![
            result(
                "bytedance/monoio: async runtime",
                "https://github.com/bytedance/monoio",
                "",
                2.5,
            ),
            result(
                "bytedance/monoio: async runtime",
                "https://github.com/TheWaWaR/monoio",
                "",
                2.0,
            ),
            result("Other project", "https://example.com/other", "", 3.5),
        ];
        let (ranked, duplicates) = clean_and_rank(items, 0);
        assert_eq!(ranked.len(), 2);
        assert_eq!(duplicates, 1);
        assert!(ranked[0].score.unwrap() >= ranked[1].score.unwrap());
        assert!(ranked.iter().all(|item| item.query_index == 0));
    }

    #[test]
    fn relevance_rerank_penalizes_generic_word_matches() {
        let mut items = vec![
            result(
                "External spell checker - MDN",
                "https://example.com/spell",
                "checker",
                8.0,
            ),
            result(
                "Rust ownership and borrow checker guide",
                "https://example.com/rust",
                "Rust ownership borrow checker",
                5.0,
            ),
        ];
        rerank_by_query_relevance(&mut items, "Rust ownership borrow checker");
        assert!(items[0].title.contains("Rust ownership"));
        assert!(items[0].score.unwrap() > items[1].score.unwrap());
    }

    #[test]
    fn parses_relative_and_absolute_dates_and_filters_old_results() {
        let now = Utc.with_ymd_and_hms(2026, 12, 19, 12, 0, 0).unwrap();
        assert!(parse_published_date("2 days ago", now).is_some());
        assert!(parse_published_date("Aug 5, 2026", now).is_some());
        let mut items = vec![
            result("Recent", "https://example.com/recent", "", 2.0),
            result("Old", "https://example.com/old", "", 1.0),
            result("Undated", "https://example.com/undated", "", 1.0),
        ];
        items[0].published_date = Some("2 days ago".to_string());
        items[1].published_date = Some("Nov 20, 2017".to_string());
        normalize_published_dates(&mut items, now);
        assert_eq!(items[0].published_date.as_deref(), Some("2026-12-17"));
        assert_eq!(items[1].published_date.as_deref(), Some("2017-11-20"));
        assert!(items[2].published_date.is_none());
        let outcome = filter_by_time_range(items, "month", now);
        assert_eq!(outcome.results.len(), 1);
        assert_eq!(outcome.results[0].title, "Recent");
        assert_eq!(outcome.dropped_out_of_range, 1);
        assert_eq!(outcome.dropped_unknown_date, 1);
    }

    #[test]
    fn deduplicates_arxiv_versions() {
        let items = vec![
            result(
                "Attention Is All You Need",
                "https://arxiv.org/abs/1706.03762v1",
                "",
                2.0,
            ),
            result(
                "Attention Is All You Need",
                "https://arxiv.org/abs/1706.03762",
                "",
                1.0,
            ),
            result(
                "Paper PDF",
                "https://arxiv.org/pdf/1707.01378v2.pdf",
                "",
                1.0,
            ),
            result("Paper PDF", "https://arxiv.org/abs/1707.01378", "", 1.0),
        ];
        assert_eq!(
            dedupe_url_key("https://arxiv.org/abs/1707.01378v1"),
            "arxiv.org/abs/1707.01378"
        );
        let (ranked, duplicates) = clean_and_rank(items, 0);
        assert_eq!(ranked.len(), 2);
        assert_eq!(duplicates, 2);
    }
}
