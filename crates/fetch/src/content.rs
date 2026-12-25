use regex::Regex;
use std::sync::OnceLock;

pub const JS_SHELL_WARNING: &str = "页面内容过短，可能依赖 JavaScript 渲染；自动浏览器渲染不可用或未返回有效内容，当前返回内容可能不完整或为空。";
pub const JS_SHELL_NOTE: &str = "> 注意：该页面可能需要 JavaScript 渲染，自动浏览器渲染未返回有效内容，以下内容可能不完整或为空。";
const MIN_VISIBLE_TEXT_CHARS: usize = 80;
const MIN_MARKDOWN_CHARS: usize = 120;

fn script_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?is)<script\b[^>]*>.*?</script\s*>").unwrap())
}
fn style_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?is)<style\b[^>]*>.*?</style\s*>").unwrap())
}
fn noscript_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?is)<noscript\b[^>]*>.*?</noscript\s*>").unwrap())
}
fn tag_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?s)<[^>]+>").unwrap())
}
fn script_marker_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?i)<script\b").unwrap())
}
fn spa_root_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r#"(?is)<div[^>]+id=["'](?:root|app|__next|__nuxt|main-app)["'][^>]*>\s*(?:<!--.*?-->\s*)?</div>"#).unwrap()
    })
}
fn markdown_noise_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"[#>*_`\-\[\]\(\)!|:]+").unwrap())
}
fn url_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"https?://\S+").unwrap())
}
fn whitespace_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"\s+").unwrap())
}
fn blank_lines_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"\n{3,}").unwrap())
}
fn markdown_image_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"!\[[^\]]*\]\([^)]*\)").unwrap())
}

pub fn strip_scripts(html: &str) -> String {
    let mut text = script_pattern().replace_all(html, " ").into_owned();
    text = style_pattern().replace_all(&text, " ").into_owned();
    text = noscript_pattern().replace_all(&text, " ").into_owned();
    // Remove common site chrome before HTML -> Markdown conversion.
    for tag in [
        "nav", "header", "footer", "aside", "form", "dialog", "template", "svg", "canvas", "iframe",
    ] {
        let pattern = format!(r"(?is)<{tag}\b[^>]*>.*?</{tag}\s*>");
        if let Ok(regex) = Regex::new(&pattern) {
            text = regex.replace_all(&text, " ").into_owned();
        }
    }
    text
}

pub fn plain_markdown_length(markdown: &str) -> usize {
    let text = url_pattern().replace_all(markdown, " ");
    let text = markdown_noise_pattern().replace_all(&text, " ");
    whitespace_pattern().replace_all(&text, " ").trim().len()
}

pub fn looks_like_js_shell(html: &str, markdown: &str) -> bool {
    if html.is_empty() || !script_marker_pattern().is_match(html) {
        return false;
    }
    let without_scripts = strip_scripts(html);
    let visible = whitespace_pattern()
        .replace_all(&tag_pattern().replace_all(&without_scripts, " "), " ")
        .trim()
        .len();
    let markdown_length = plain_markdown_length(markdown);
    if visible < MIN_VISIBLE_TEXT_CHARS && markdown_length < MIN_MARKDOWN_CHARS {
        return true;
    }
    spa_root_pattern().is_match(html) && markdown_length < 250
}

fn block_pattern(tag: &str) -> &'static Regex {
    static ARTICLE: OnceLock<Regex> = OnceLock::new();
    static MAIN: OnceLock<Regex> = OnceLock::new();
    match tag {
        "article" => ARTICLE.get_or_init(|| {
            Regex::new(r"(?is)<article\b[^>]*>(.*?)</article\s*>").unwrap()
        }),
        _ => MAIN.get_or_init(|| Regex::new(r"(?is)<main\b[^>]*>(.*?)</main\s*>").unwrap()),
    }
}

fn visible_text_len(html: &str) -> usize {
    let text = tag_pattern().replace_all(html, " ");
    let text = unescape_html(&whitespace_pattern().replace_all(&text, " ").trim());
    text.chars().count()
}

/// Readability-style main content extraction: prefer the largest `<article>`
/// or `<main>` block when it contains substantial text, otherwise keep the
/// cleaned full document.
fn extract_main_content(html: &str) -> Option<String> {
    for tag in ["article", "main"] {
        let pattern = block_pattern(tag);
        let best = pattern
            .captures_iter(html)
            .filter_map(|captures| captures.get(1).map(|value| value.as_str()))
            .max_by_key(|block| visible_text_len(block));
        if let Some(block) = best {
            if visible_text_len(block) >= 80 {
                return Some(block.to_string());
            }
        }
    }
    None
}

pub fn to_markdown(html: &str, max_chars: usize) -> (String, bool) {
    let cleaned = strip_scripts(html);
    let main = extract_main_content(&cleaned).unwrap_or(cleaned);
    let markdown = html2md::parse_html(&main);
    let markdown = blank_lines_pattern()
        .replace_all(markdown.trim(), "\n\n")
        .trim()
        .to_string();
    let truncated = markdown.chars().count() > max_chars;
    let output: String = markdown.chars().take(max_chars).collect();
    (output, truncated)
}

pub fn clean_markdown(markdown: &str) -> String {
    let text = markdown_image_pattern().replace_all(markdown, "");
    blank_lines_pattern()
        .replace_all(text.trim(), "\n\n")
        .trim()
        .to_string()
}

pub fn title_from_html(html: &str) -> String {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let regex = PATTERN.get_or_init(|| Regex::new(r"(?is)<title\b[^>]*>(.*?)</title\s*>").unwrap());
    let raw = regex
        .captures(html)
        .and_then(|captures| captures.get(1))
        .map(|value| value.as_str().to_string())
        .unwrap_or_default();
    let text = tag_pattern().replace_all(&raw, "").to_string();
    unescape_html(
        &whitespace_pattern()
            .replace_all(&text, " ")
            .trim()
            .chars()
            .take(500)
            .collect::<String>(),
    )
}

fn unescape_html(value: &str) -> String {
    value
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
}


fn md_image_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"!\[([^\]]*)\]\([^)]*\)").unwrap())
}
fn md_link_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"\[([^\]]+)\]\([^)]*\)").unwrap())
}
fn md_heading_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?m)^\s{0,3}#{1,6}\s+").unwrap())
}
fn md_quote_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?m)^\s{0,3}>\s?").unwrap())
}
fn md_list_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?m)^\s*(?:[-*+]|\d+\.)\s+").unwrap())
}
fn md_fence_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?m)^\s*```.*$").unwrap())
}
fn md_rule_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?m)^\s*(?:[-*_]\s*){3,}$").unwrap())
}
fn md_inline_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(\*\*|__|~~|`+)").unwrap())
}
fn md_escape_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"\\([\\`*_{}\[\]()#+\-.!>])").unwrap())
}
fn md_blank_lines_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"\n{3,}").unwrap())
}

/// Convert RustXNG's structure-preserving Markdown into plain readable text
/// for the `read_page` fetch mode.
pub fn markdown_to_text(markdown: &str) -> String {
    let text = md_escape_pattern().replace_all(markdown, "$1");
    let text = md_fence_pattern().replace_all(&text, "");
    let text = md_rule_pattern().replace_all(&text, "");
    let text = md_image_pattern().replace_all(&text, "$1");
    let text = md_link_pattern().replace_all(&text, "$1");
    let text = md_heading_pattern().replace_all(&text, "");
    let text = md_quote_pattern().replace_all(&text, "");
    let text = md_list_pattern().replace_all(&text, "");
    let text = md_inline_pattern().replace_all(&text, "");
    let lines: Vec<String> = text
        .lines()
        .map(|line| line.trim_end().to_string())
        .collect();
    let joined = lines.join("\n");
    md_blank_lines_pattern()
        .replace_all(joined.trim(), "\n\n")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_spa_shell() {
        let html =
            "<html><body><div id=\"root\"></div><script>console.log(1)</script></body></html>";
        assert!(looks_like_js_shell(html, ""));
    }

    #[test]
    fn strips_site_chrome_before_markdown() {
        let html = "<html><body><nav>Top menu</nav><header>Site</header><main><h1>Article</h1><p>Useful content.</p></main><footer>Copyright</footer><aside>Ad</aside></body></html>";
        let stripped = strip_scripts(html);
        assert!(!stripped.contains("Top menu"));
        assert!(!stripped.contains("Copyright"));
        assert!(!stripped.contains("Ad"));
        assert!(stripped.contains("Useful content"));
    }

    #[test]
    fn prefers_article_main_content_over_page_chrome() {
        let paragraph = "This is the real article body with enough detail about MI50 indicator lights and diagnostics. ".repeat(2);
        let html = format!(
            "<html><body><div class=\"promo\">Promotional sidebar noise</div><article><h1>MI50 Guide</h1><p>{paragraph}</p></article><footer>Footer links</footer></body></html>"
        );
        let (markdown, _) = to_markdown(&html, 5000);
        assert!(markdown.contains("MI50 Guide"));
        assert!(markdown.contains("real article body"));
        assert!(!markdown.contains("Promotional sidebar noise"));
    }

    #[test]
    fn markdown_to_text_strips_markup() {
        let markdown = "# Title\n\nRead [the docs](https://example.com) and **bold** text.\n\n```rust\nprintln!(\\\"hi\\\");\n```\n\n- item one\n- item two\n\n> quote\n";
        let text = markdown_to_text(markdown);
        assert!(text.contains("Title"));
        assert!(text.contains("Read the docs and bold text."));
        assert!(text.contains("println!"));
        assert!(text.contains("item one"));
        assert!(text.contains("quote"));
        assert!(!text.contains("](https://example.com)"));
        assert!(!text.contains("```"));
    }

    #[test]
    fn converts_and_cleans_markdown() {
        let html = "<html><body><h1>Hello</h1><p>World</p><script>alert(1)</script></body></html>";
        let (markdown, truncated) = to_markdown(html, 1000);
        assert!(!truncated);
        assert!(markdown.contains("Hello"));
        assert!(!markdown.contains("alert"));
        let cleaned = clean_markdown("a ![img](data:image/png;base64,abc) b");
        assert_eq!(cleaned, "a  b");
    }
}
