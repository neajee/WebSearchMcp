import re

import html2text


CONTENT_SELECTORS = ("css:main", "css:article", "css:[role=main]")
JS_SHELL_WARNING = (
    "页面内容过短，可能依赖 JavaScript 渲染；当前抓取不执行 JavaScript，返回内容可能不完整或为空。"
)
JS_SHELL_NOTE = (
    "> 注意：该页面可能需要 JavaScript 渲染，当前抓取未执行 JavaScript，以下内容可能不完整或为空。"
)
_SCRIPT_STYLE_PATTERN = re.compile(r"<(script|style|noscript)\b[^>]*>.*?</\1\s*>", re.IGNORECASE | re.DOTALL)
_TAG_PATTERN = re.compile(r"<[^>]+>")
_SCRIPT_PATTERN = re.compile(r"<script\b", re.IGNORECASE)
_SPA_ROOT_PATTERN = re.compile(
    r"""<div[^>]+id=["'](?:root|app|__next|__nuxt|main-app)["'][^>]*>\s*(?:<!--.*?-->\s*)?</div>""",
    re.IGNORECASE | re.DOTALL,
)
_MARKDOWN_NOISE_PATTERN = re.compile(r"[#>*_`\-\[\]\(\)!|:]+")
_URL_PATTERN = re.compile(r"https?://\S+")
MIN_VISIBLE_TEXT_CHARS = 80
MIN_MARKDOWN_CHARS = 120


def _longest_content_element(page):
    candidates = []
    for selector in CONTENT_SELECTORS:
        for element in page.eles(selector, timeout=0):
            text = element.text.strip()
            if text:
                candidates.append((len(text), element))
    return max(candidates, key=lambda item: item[0])[1] if candidates else None


def extract_page_content(page) -> tuple[str, str]:
    title = (page.title or "").strip()[:500]
    element = _longest_content_element(page) or page.ele("tag:body", timeout=0)
    html = element.html if element else page.html
    return title, html or ""


def _plain_markdown_length(markdown: str) -> int:
    text = _URL_PATTERN.sub(" ", markdown or "")
    text = _MARKDOWN_NOISE_PATTERN.sub(" ", text)
    return len(re.sub(r"\s+", " ", text).strip())


def looks_like_js_shell(html: str, markdown: str) -> bool:
    """Detect SPA shells that render almost no server-side content."""
    raw = str(html or "")
    if not raw or not _SCRIPT_PATTERN.search(raw):
        return False
    without_scripts = _SCRIPT_STYLE_PATTERN.sub(" ", raw)
    visible_text = re.sub(r"\s+", " ", _TAG_PATTERN.sub(" ", without_scripts)).strip()
    markdown_length = _plain_markdown_length(markdown)
    if len(visible_text) < MIN_VISIBLE_TEXT_CHARS and markdown_length < MIN_MARKDOWN_CHARS:
        return True
    return bool(_SPA_ROOT_PATTERN.search(raw)) and markdown_length < 250


def to_markdown(html: str, max_chars: int) -> tuple[str, bool]:
    converter = html2text.HTML2Text()
    converter.body_width = 0
    converter.ignore_images = True
    converter.ignore_links = False
    converter.ignore_emphasis = False
    markdown = converter.handle(html)
    markdown = re.sub(r"\n{3,}", "\n\n", markdown).strip()
    return markdown[:max_chars], len(markdown) > max_chars
