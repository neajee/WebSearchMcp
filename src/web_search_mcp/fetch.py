import asyncio
import logging
from urllib.parse import urljoin

from .config import settings
from .curl_fetch import REDIRECT_STATUSES, FetchResponse, requests
from .page_content import (
    JS_SHELL_NOTE,
    JS_SHELL_WARNING,
    looks_like_js_shell,
    to_markdown,
)
from .search_cache import search_cache
from .security import validate_public_url

logger = logging.getLogger(__name__)
MAX_REDIRECTS = 6
MAX_CACHED_MARKDOWN_CHARS = 50000


async def _fetch_with_curl(url: str) -> FetchResponse:
    current = url
    for _ in range(MAX_REDIRECTS):
        await validate_public_url(current)
        response = await requests.get(current)
        if response.status not in REDIRECT_STATUSES or not response.location:
            return response
        current = urljoin(response.url, response.location)
    raise ValueError("Too many redirects")


def _result(
    url: str,
    status: int,
    title: str,
    markdown: str,
    method: str,
    content_type: str,
    truncated: bool,
    proxy: str | None,
    *,
    cache_status: str = "miss",
    requires_js: bool = False,
    warning: str | None = None,
    cached_at: str | None = None,
) -> dict:
    result = {
        "url": url,
        "status": status,
        "title": title,
        "markdown": markdown,
        "method": method,
        "content_type": content_type,
        "truncated": truncated,
        "proxy": proxy,
        "cache_status": cache_status,
        "requires_js": requires_js,
    }
    if warning:
        result["warning"] = warning
    if cached_at:
        result["cached_at"] = cached_at
    return result


def _is_cacheable(response: FetchResponse) -> bool:
    if not (200 <= response.status < 300):
        return False
    content_type = (response.content_type or "").casefold()
    return not content_type or "html" in content_type or "text" in content_type


class FetchService:
    def __init__(self) -> None:
        self._semaphore = asyncio.Semaphore(max(1, settings.fetch_concurrency))

    async def fetch(self, url: str, max_chars: int | None = None) -> dict:
        limit = max(500, min(max_chars or settings.max_text_chars, MAX_CACHED_MARKDOWN_CHARS))
        async with self._semaphore:
            cached = search_cache.get_fetch_cache(url)
            if cached and cached.get("markdown"):
                full_markdown = cached["markdown"]
                return _result(
                    cached["url"],
                    int(cached.get("status") or 200),
                    cached.get("title") or "",
                    full_markdown[:limit],
                    cached.get("method") or "cache",
                    cached.get("content_type") or "",
                    len(full_markdown) > limit,
                    cached.get("proxy"),
                    cache_status="hit",
                    cached_at=cached.get("fetched_at"),
                )

            response = await _fetch_with_curl(url)
            full_markdown, full_truncated = to_markdown(response.body, MAX_CACHED_MARKDOWN_CHARS)
            requires_js = looks_like_js_shell(response.body, full_markdown)
            warning = None
            if requires_js:
                warning = JS_SHELL_WARNING
                if not full_markdown:
                    full_markdown = JS_SHELL_NOTE
                elif len(full_markdown) < 300:
                    full_markdown = f"{JS_SHELL_NOTE}\n\n{full_markdown}"
            markdown = full_markdown[:limit]
            truncated = full_truncated or len(full_markdown) > limit
            result = _result(
                response.url,
                response.status,
                response.title,
                markdown,
                "curl_cffi",
                response.content_type,
                truncated,
                response.proxy,
                cache_status="miss",
                requires_js=requires_js,
                warning=warning,
            )
            if not requires_js and _is_cacheable(response) and full_markdown.strip():
                search_cache.store_fetch_cache(url, {
                    "url": response.url,
                    "status": response.status,
                    "content_type": response.content_type,
                    "title": response.title,
                    "markdown": full_markdown,
                    "method": "curl_cffi",
                    "proxy": response.proxy,
                })
            return result


fetcher = FetchService()
