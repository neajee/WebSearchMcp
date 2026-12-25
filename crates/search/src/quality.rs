use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use std::collections::{HashMap, HashSet};
use url::Url;
use websearch_core::models::SearchResult;
use websearch_core::ranking::{bm25_scores, tokens};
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

fn meaningful_query_tokens(query: &str) -> Vec<String> {
    tokens(query)
        .into_iter()
        .filter(|token| !is_stopword(token))
        .collect()
}

fn token_weight(token: &str) -> f64 {
    let ascii_alnum = token
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
    if ascii_alnum && token.chars().any(|ch| ch.is_ascii_alphabetic()) {
        2.5
    } else {
        1.0
    }
}

fn is_distinctive_token(token: &str) -> bool {
    token.chars().count() >= 2
        && token
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        && token.chars().any(|ch| ch.is_ascii_alphabetic())
}

fn is_model_token(token: &str) -> bool {
    is_distinctive_token(token) && token.chars().any(|ch| ch.is_ascii_digit())
}

fn matches_token(text_lower: &str, doc_tokens: &HashSet<String>, token: &str) -> bool {
    if doc_tokens.contains(token) {
        return true;
    }
    // Allow ASCII model/technology names to match longer tokens such as
    // "pcie" inside "pcie4". Short tokens keep exact matching to avoid noise.
    token.is_ascii() && token.len() >= 3 && text_lower.contains(token)
}

fn compact_text(input: &str) -> String {
    input
        .chars()
        .filter(|ch| ch.is_alphanumeric() || ('\u{3400}'..='\u{9fff}').contains(ch))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Drop candidates that do not contain any meaningful query term. When the
/// query includes a distinctive ASCII model/brand term (for example `MI50` or
/// `X99`), at least one such term must also occur in the result.
pub struct RelevanceFilterOutcome {
    pub results: Vec<SearchResult>,
    pub dropped: usize,
}

pub fn filter_low_relevance(results: Vec<SearchResult>, query: &str) -> RelevanceFilterOutcome {
    let query_tokens = meaningful_query_tokens(query);
    if query_tokens.is_empty() || results.is_empty() {
        return RelevanceFilterOutcome {
            results,
            dropped: 0,
        };
    }
    let model_tokens: Vec<String> = query_tokens
        .iter()
        .filter(|token| is_model_token(token))
        .cloned()
        .collect();
    let distinctive: Vec<String> = if model_tokens.is_empty() {
        query_tokens
            .iter()
            .filter(|token| is_distinctive_token(token))
            .cloned()
            .collect()
    } else {
        model_tokens
    };
    let mut kept = Vec::with_capacity(results.len());
    let mut dropped = 0usize;
    for item in results {
        let text_lower = format!("{} {} {}", item.title, item.snippet, item.url).to_lowercase();
        let doc_tokens: HashSet<String> = tokens(&text_lower).into_iter().collect();
        let has_any_term = query_tokens
            .iter()
            .any(|token| matches_token(&text_lower, &doc_tokens, token));
        let has_distinctive_term = distinctive.is_empty()
            || distinctive
                .iter()
                .any(|token| matches_token(&text_lower, &doc_tokens, token));
        if has_any_term && has_distinctive_term {
            kept.push(item);
        } else {
            dropped += 1;
        }
    }
    RelevanceFilterOutcome {
        results: kept,
        dropped,
    }
}

const ADULT_DOMAIN_TOKENS: &[&str] = &[
    "porn",
    "porno",
    "pornhub",
    "xvideos",
    "xnxx",
    "xhamster",
    "redtube",
    "youporn",
    "porntube",
    "spankbang",
    "eporner",
    "beeg",
    "brazzers",
    "bangbros",
    "naughtyamerica",
    "realitykings",
    "onlyfans",
    "fansly",
    "chaturbate",
    "stripchat",
    "livejasmin",
    "bongacams",
    "myfreecams",
    "cam4",
    "camgirl",
    "sexcam",
    "sexvid",
    "sextube",
    "sexvideo",
    "hentai",
    "nhentai",
    "hanime",
    "exhentai",
    "javbus",
    "javdb",
    "javmost",
    "javguru",
    "supjav",
    "missav",
    "jable",
    "91porn",
    "avgle",
    "rule34",
    "gelbooru",
    "adultfriendfinder",
    "xxx",
];

const ADULT_TEXT_TERMS: &[&str] = &[
    "色情",
    "淫秽",
    "黄片",
    "毛片",
    "黄网",
    "黄色网站",
    "黄色视频",
    "成人视频",
    "成人网站",
    "成人电影",
    "成人影片",
    "成人漫画",
    "成人动漫",
    "成人社区",
    "成人论坛",
    "成人直播",
    "成人内容",
    "色情视频",
    "色情网站",
    "色情直播",
    "av女优",
    "av在线",
    "av影片",
    "av网站",
    "av观看",
    "av下载",
    "日本av",
    "国产av",
    "女优",
    "约炮",
    "約炮",
    "裸聊",
    "裸体",
    "做爱",
    "性爱",
    "性交",
    "口交",
    "肛交",
    "自慰",
    "乱伦",
    "偷拍",
    "裙底",
    "嫩模",
    "外围女",
    "楼凤",
    "招嫖",
    "嫖娼",
    "禁片",
    "里番",
    "工口",
    "无码",
    "無修正",
    "国产自拍",
    "麻豆传媒",
    "糖心vlog",
    "草榴",
    "91视频",
    "援交",
    "撸管",
    "射精",
    "阴茎",
    "阴道",
    "春药",
    "迷药",
    "催情",
    "アダルト",
    "エロ",
    "痴女",
    "中出し",
    "乱交",
    "セックス",
    "官能",
    "人妻",
    "熟女",
];

const ADULT_ASCII_TOKENS: &[&str] = &[
    "porn",
    "porno",
    "pornography",
    "xxx",
    "nsfw",
    "hentai",
    "milf",
    "creampie",
    "blowjob",
    "handjob",
    "cumshot",
    "masturbation",
    "camgirl",
    "onlyfans",
    "bdsm",
    "escort",
    "sexvideo",
    "sextape",
    "sexcam",
    "pornhub",
    "xvideos",
    "xhamster",
    "xnxx",
];

const ADULT_ASCII_PHRASES: &[&str] = &[
    "sex video",
    "sex videos",
    "porn video",
    "porn videos",
    "adult video",
    "adult videos",
    "naked girl",
    "naked girls",
    "naked woman",
    "naked women",
    "nude girl",
    "nude girls",
    "free porn",
    "sex tape",
    "sex cam",
    "live sex",
    "adult cam",
    "adult chat",
    "adult dating",
    "japanese av",
    "av video",
];

const SPAM_TEXT_TERMS: &[&str] = &[
    "刷单",
    "兼职日赚",
    "加微信",
    "加v",
    "电报群",
    "内部优惠券",
    "领券",
    "博彩",
    "赌场",
    "娱乐城",
    "威尼斯人",
    "澳门赌场",
    "六合彩",
    "时时彩",
    "投注",
];

const AD_DOMAIN_TOKENS: &[&str] = &[
    "doubleclick",
    "googlesyndication",
    "googleadservices",
    "adservice",
    "adclick",
    "eclk",
    "hooos",
];

const AD_TEXT_MARKERS: &[&str] = &[
    "[广告]",
    "【广告】",
    "(广告)",
    "（广告）",
    "[推广]",
    "【推广】",
    "[赞助]",
    "【赞助】",
    "[sponsored]",
    "(sponsored)",
    "[promoted]",
    "(promoted)",
    "商业推广",
    "广告推广",
    "赞助内容",
    "advertorial",
    "advertisement",
];

pub struct BlockedContentOutcome {
    pub results: Vec<SearchResult>,
    pub dropped_adult: usize,
    pub dropped_ad: usize,
}

fn host_from_url(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_lowercase))
        .unwrap_or_default()
}

fn host_matches_token(host: &str, token: &str) -> bool {
    host.split('.').any(|label| {
        label == token
            || label.starts_with(token)
            || (token.len() >= 4 && label.ends_with(token))
    })
}

fn contains_ascii_term(doc_tokens: &HashSet<String>, term: &str) -> bool {
    if doc_tokens.contains(term) {
        return true;
    }
    term.len() >= 5
        && doc_tokens
            .iter()
            .any(|token| token.starts_with(term))
}

fn is_adult_or_spam(url: &str, text_lower: &str, doc_tokens: &HashSet<String>) -> bool {
    let host = host_from_url(url);
    if ADULT_DOMAIN_TOKENS
        .iter()
        .any(|token| host_matches_token(&host, token))
    {
        return true;
    }
    if ADULT_TEXT_TERMS.iter().any(|term| text_lower.contains(term))
        || SPAM_TEXT_TERMS.iter().any(|term| text_lower.contains(term))
    {
        return true;
    }
    if ADULT_ASCII_TOKENS
        .iter()
        .any(|term| contains_ascii_term(doc_tokens, term))
    {
        return true;
    }
    if ADULT_ASCII_PHRASES
        .iter()
        .any(|phrase| text_lower.contains(phrase))
    {
        return true;
    }
    let url_lower = url.to_lowercase();
    url_lower.contains("/porn")
        || url_lower.contains("/xxx")
        || url_lower.contains("/hentai")
        || url_lower.contains("/adult/")
}

fn is_ad_or_promotional(item: &SearchResult, text_lower: &str) -> bool {
    let host = host_from_url(&item.url);
    if AD_DOMAIN_TOKENS
        .iter()
        .any(|token| host_matches_token(&host, token))
    {
        return true;
    }
    let title_lower = item.title.trim().to_lowercase();
    let snippet_lower = item.snippet.trim().to_lowercase();
    if AD_TEXT_MARKERS
        .iter()
        .any(|marker| title_lower.contains(marker) || text_lower.contains(marker))
    {
        return true;
    }
    let title_is_labeled = ["广告", "推广", "赞助", "sponsored", "promoted", "advertisement", "ad:"]
        .iter()
        .any(|prefix| title_lower.starts_with(prefix))
        || [" - 广告", " - 推广", " | 广告", " | 推广", " - sponsored", " | sponsored"]
            .iter()
            .any(|suffix| title_lower.ends_with(suffix));
    if title_is_labeled {
        return true;
    }
    ["广告", "推广", "赞助", "sponsored", "promoted", "advertisement"]
        .iter()
        .any(|prefix| {
            snippet_lower.starts_with(prefix)
                && snippet_lower
                    .chars()
                    .nth(prefix.chars().count())
                    .map(|ch| ch.is_whitespace() || matches!(ch, '·' | '-' | '|' | ':' | '：'))
                    .unwrap_or(false)
        })
}

/// Remove adult/porn, spam and clearly labeled advertising results before
/// relevance ranking. This complements engine-side safe search, which some
/// Chinese engines ignore or implement inconsistently.
///
/// `safesearch` levels follow the API contract: 2 (strict, default) removes
/// both adult/spam and ads; 1 removes adult/spam only; 0 disables the adult/spam
/// filter so callers can intentionally query sensitive topics. Labeled ads and
/// ad-redirect domains stay filtered at every level.
pub fn filter_blocked_content(results: Vec<SearchResult>, safesearch: i64) -> BlockedContentOutcome {
    let block_adult = safesearch >= 1;
    let mut kept = Vec::with_capacity(results.len());
    let mut dropped_adult = 0usize;
    let mut dropped_ad = 0usize;
    for item in results {
        let text_lower = format!("{} {}", item.title, item.snippet).to_lowercase();
        let doc_tokens: HashSet<String> = tokens(&text_lower).into_iter().collect();
        if block_adult && is_adult_or_spam(&item.url, &text_lower, &doc_tokens) {
            dropped_adult += 1;
            continue;
        }
        if is_ad_or_promotional(&item, &text_lower) {
            dropped_ad += 1;
            continue;
        }
        kept.push(item);
    }
    BlockedContentOutcome {
        results: kept,
        dropped_adult,
        dropped_ad,
    }
}

fn engine_weight(item: &SearchResult) -> f64 {
    let mut names: Vec<String> = Vec::new();
    if let Some(engine) = &item.engine {
        names.push(engine.to_lowercase());
    }
    for engine in &item.engines {
        let lower = engine.to_lowercase();
        if !names.contains(&lower) {
            names.push(lower);
        }
    }
    let mut weight = 1.0_f64;
    for name in &names {
        let candidate = if name == "cnbing" || name == "bing" || name.starts_with("bing ") {
            1.50
        } else if name == "exa" {
            1.35
        } else if name == "parallel" {
            1.30
        } else if name == "firecrawl" {
            1.25
        } else if name == "context" {
            1.20
        } else if name == "360search" {
            1.30
        } else if matches!(name.as_str(), "duckduckgo" | "brave" | "mojeek") {
            1.25
        } else if matches!(name.as_str(), "yandex" | "qwant") {
            1.15
        } else if matches!(name.as_str(), "baidu" | "sogou" | "quark") {
            1.10
        } else if matches!(name.as_str(), "github" | "stack overflow" | "stackexchange") {
            1.10
        } else {
            1.00
        };
        weight = weight.max(candidate);
    }
    weight
}

pub fn rerank_by_query_relevance(results: &mut [SearchResult], query: &str) {
    let query_tokens = meaningful_query_tokens(query);
    if query_tokens.is_empty() {
        sort_by_score(results);
        return;
    }
    let query_set: HashSet<&String> = query_tokens.iter().collect();
    let weights: HashMap<&String, f64> = query_tokens
        .iter()
        .map(|token| (token, token_weight(token)))
        .collect();
    let total_weight: f64 = weights.values().sum::<f64>().max(1.0);
    let distinctive: Vec<&String> = query_tokens
        .iter()
        .filter(|token| is_distinctive_token(token))
        .collect();
    let bm25 = bm25_scores(query, results);
    let max_bm25 = bm25.iter().copied().fold(0.0_f64, f64::max);
    let compact_query = compact_text(query);
    for (index, item) in results.iter_mut().enumerate() {
        let title_lower = item.title.to_lowercase();
        let snippet_lower = item.snippet.to_lowercase();
        let url_lower = item.url.to_lowercase();
        let title_tokens: HashSet<String> = tokens(&title_lower).into_iter().collect();
        let snippet_tokens: HashSet<String> = tokens(&snippet_lower).into_iter().collect();
        let url_tokens: HashSet<String> = tokens(&url_lower).into_iter().collect();
        let weighted_matches = |text_lower: &str, doc_tokens: &HashSet<String>| -> f64 {
            query_set
                .iter()
                .filter(|token| matches_token(text_lower, doc_tokens, token))
                .map(|token| weights.get(*token).copied().unwrap_or(1.0))
                .sum()
        };
        let title_coverage = weighted_matches(&title_lower, &title_tokens) / total_weight;
        let snippet_coverage = weighted_matches(&snippet_lower, &snippet_tokens) / total_weight;
        let url_coverage = weighted_matches(&url_lower, &url_tokens) / total_weight;
        let bm25_normalized = if max_bm25 > 0.0 {
            bm25[index] / max_bm25
        } else {
            0.0
        };
        let phrase_bonus = if compact_query.chars().count() >= 2 {
            if compact_text(&item.title).contains(&compact_query) {
                0.45
            } else if compact_text(&item.snippet).contains(&compact_query) {
                0.20
            } else {
                0.0
            }
        } else {
            0.0
        };
        let distinctive_bonus = if distinctive.is_empty() {
            0.0
        } else if distinctive
            .iter()
            .any(|token| matches_token(&title_lower, &title_tokens, token))
        {
            0.30
        } else if distinctive
            .iter()
            .any(|token| matches_token(&snippet_lower, &snippet_tokens, token))
        {
            0.10
        } else {
            0.0
        };
        let base = (item.score.unwrap_or(1.0).clamp(0.1, 8.0) * engine_weight(item)).sqrt();
        let relevance = 0.20
            + 1.10 * title_coverage
            + 0.40 * snippet_coverage
            + 0.15 * url_coverage
            + 0.65 * bm25_normalized
            + phrase_bonus
            + distinctive_bonus;
        item.score = Some(base * relevance);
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
            content: None,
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

    #[test]
    fn relevance_filter_drops_unrelated_and_missing_model_results() {
        let items = vec![
            result(
                "Led Zeppelin - Official Site",
                "https://example.com/led",
                "Rock band history",
                1.0,
            ),
            result(
                "50mm 指示灯 批发",
                "https://example.com/led50",
                "指示灯 产品",
                1.0,
            ),
            result(
                "MI50 显卡指示灯说明",
                "https://example.com/mi50",
                "MI50 指示灯状态与故障",
                1.0,
            ),
        ];
        let outcome = filter_low_relevance(items, "MI50 指示灯");
        assert_eq!(outcome.dropped, 2);
        assert_eq!(outcome.results.len(), 1);
        assert!(outcome.results[0].title.contains("MI50"));
    }

    #[test]
    fn relevance_filter_requires_model_token_when_present() {
        let items = vec![
            result(
                "fast-fifo",
                "https://www.npmjs.com/package/fast-fifo",
                "code module for queues",
                1.0,
            ),
            result(
                "X99 Q-code b4 meaning",
                "https://example.com/x99-b4",
                "X99 motherboard Q-code b4",
                1.0,
            ),
        ];
        let outcome = filter_low_relevance(items, "X99 Q-code b4");
        assert_eq!(outcome.results.len(), 1);
        assert_eq!(outcome.dropped, 1);
        assert!(outcome.results[0].title.contains("X99"));
    }

    #[test]
    fn blocks_adult_spam_and_labeled_ads() {
        let items = vec![
            result(
                "MI50 显卡视频",
                "https://www.pornhub.com/view_video.php",
                "MI50 指示灯",
                1.0,
            ),
            result(
                "MI50 同城约炮",
                "https://example.com/meet",
                "MI50 指示灯 裸聊",
                1.0,
            ),
            result(
                "[广告] MI50 指示灯优惠",
                "https://example.com/ad",
                "MI50 指示灯",
                1.0,
            ),
            result(
                "MI50 显卡改一体水经验分享",
                "https://example.com/mi50",
                "MI50 指示灯 状态",
                1.0,
            ),
        ];
        let outcome = filter_blocked_content(items.clone(), 2);
        assert_eq!(outcome.dropped_adult, 2);
        assert_eq!(outcome.dropped_ad, 1);
        assert_eq!(outcome.results.len(), 1);
        assert!(outcome.results[0].url.contains("/mi50"));

        let unrestricted = filter_blocked_content(items, 0);
        assert_eq!(unrestricted.dropped_adult, 0);
        assert_eq!(unrestricted.dropped_ad, 1);
        assert_eq!(unrestricted.results.len(), 3);
    }

    #[test]
    fn relevance_rerank_prefers_distinctive_model_term_with_bm25() {
        let mut items = vec![
            result(
                "50mm 指示灯 批发",
                "https://example.com/led50",
                "指示灯 产品",
                1.0,
            ),
            result(
                "MI50 显卡改一体水经验分享",
                "https://example.com/mi50",
                "MI50 显卡 指示灯 状态",
                1.0,
            ),
        ];
        rerank_by_query_relevance(&mut items, "MI50 指示灯");
        assert!(items[0].title.contains("MI50"));
    }
}
