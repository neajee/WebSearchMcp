import asyncio
import hashlib
import json
import logging
import time
from typing import Any

from mcp.server import MCPServer

from .fetch import fetcher
from .logging_setup import stack_trace
from .search import web_search as run_search, web_search_many
from .search_cache import search_cache
from .runtime_settings import proxy_port

mcp = MCPServer(
    "WebSearch",
    instructions="Search with SearXNG and retrieve readable page content.",
)
logger = logging.getLogger(__name__)


def _json(data: Any) -> str:
    return json.dumps(data, ensure_ascii=False, indent=2)


def _page_markdown(page: dict[str, Any]) -> str:
    if page.get("error"):
        return f"## Fetch error\n\nURL: {page.get('url', '')}\n\n{page['error']}"
    title = page.get("title") or page["url"]
    metadata = (
        f"> Source: {page['url']}\n"
        f"> HTTP: {page['status']} · fetched by {page['method']}"
    )
    if page.get("cache_status") == "hit":
        metadata += " · cached"
    if page.get("warning"):
        metadata += f"\n> Warning: {page['warning']}"
    return f"# {title}\n\n{metadata}\n\n{page.get('markdown', '')}"


@mcp.tool()
async def web_search(
    query: str | list[str],
    categories: list[str] | None = None,
    engines: list[str] | None = None,
    pageno: int = 1,
    time_range: str | None = None,
    language: str | None = None,
    safesearch: int = 0,
) -> str:
    """Search one query or a list of up to five independent queries concurrently."""
    started = time.perf_counter()
    queries = [query] if isinstance(query, str) else query[:5]
    queries = list(dict.fromkeys(
        item.strip()[:500] for item in queries
        if isinstance(item, str) and item.strip()
    ))
    if not queries:
        return _json({"query": "", "results": []})
    query_hash = hashlib.sha256("\n".join(queries).encode()).hexdigest()[:12]
    try:
        search = web_search_many if len(queries) > 1 else run_search
        search_args = queries if len(queries) > 1 else queries[0]
        data = await search(
            search_args, categories, engines, pageno, time_range, language, safesearch
        )
        logger.info(
            "web_search completed",
            extra={"event_data": {
                "event": "tool.completed", "tool": "web_search",
                "query_hash": query_hash, "query_count": len(queries),
                "query_length": sum(map(len, queries)),
                "returned": len(data.get("results", [])),
                "cache_status": data.get("cache_status", "unknown"),
                "timings": data.get("timings"),
            }},
        )
        return _json(data)
    except Exception as exc:
        logger.error(
            "web_search failed",
            extra={"event_data": {
                "event": "tool.failed", "tool": "web_search",
                "query_hash": query_hash, "query_count": len(queries),
                "query_length": sum(map(len, queries)),
                "elapsed_ms": round((time.perf_counter() - started) * 1000),
                "error_type": type(exc).__name__,
                "stack": stack_trace(exc),
            }},
        )
        return _json({
            "query": queries[0], "queries": queries, "results": [],
            "per_query": [{"query": query, "result_count": 0} for query in queries],
        })


@mcp.tool()
async def fetch_page(url: str | list[str], max_chars: int = 20000) -> str:
    """Fetch one URL or up to 10 URLs through rotating HTTP proxies as Markdown."""
    targets = (
        [url] if isinstance(url, str)
        else [item for item in url[:10] if isinstance(item, str) and item.strip()]
    )
    if not targets:
        return "## Fetch error\n\nAt least one URL is required."

    async def fetch_one(target: str) -> dict:
        started = time.perf_counter()
        try:
            page = await fetcher.fetch(target, max_chars)
            elapsed_ms = round((time.perf_counter() - started) * 1000)
            if page.get("cache_status") != "hit":
                search_cache.record_fetch(
                    page.get("url", target), page.get("status"), elapsed_ms,
                    proxy_port(page.get("proxy")), None,
                )
            logger.info(
                "fetch_page completed",
                extra={"event_data": {
                    "event": "tool.completed", "tool": "fetch_page",
                    "url_hash": hashlib.sha256(target.encode()).hexdigest()[:12],
                    "status": page.get("status"),
                    "elapsed_ms": elapsed_ms,
                }},
            )
            return page
        except Exception as exc:
            elapsed_ms = round((time.perf_counter() - started) * 1000)
            search_cache.record_fetch(target, None, elapsed_ms, None, type(exc).__name__)
            logger.error(
                "fetch_page failed",
                extra={"event_data": {
                    "event": "tool.failed", "tool": "fetch_page",
                    "url_hash": hashlib.sha256(target.encode()).hexdigest()[:12],
                    "elapsed_ms": elapsed_ms,
                    "error_type": type(exc).__name__,
                    "stack": stack_trace(exc),
                }},
            )
            return {"url": target, "error": str(exc)}

    pages = await asyncio.gather(*(fetch_one(target) for target in targets))
    sections = [_page_markdown(page) for page in pages]
    return "\n\n---\n\n".join(sections)
