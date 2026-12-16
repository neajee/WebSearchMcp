import asyncio
import hashlib
import logging
import time

import httpx

from .config import settings
from .ranking import prefers_recent, rank_results
from .search_cache import search_cache
from .searxng_admin import engine_status
from .url_utils import dedup_url, normalize_url

logger = logging.getLogger(__name__)
ENGINE_BATCH_SIZE = 8
MAX_BATCH_QUERIES = 5
MAX_PARALLEL_QUERIES = 2
MAX_BATCH_RESULTS = 20
MIN_BM25_RELEVANCE_SCORE = 1.0
_general_engines: tuple[float, list[str], tuple[str, str]] = (0, [], ("", ""))
_engine_cache_lock = asyncio.Lock()
_engine_requests = asyncio.Semaphore(4)


def _engine_version() -> tuple[str, str]:
    status = engine_status()
    return str(status.get("status") or ""), str(status.get("updated_at") or "")


def invalidate_engine_cache() -> None:
    global _general_engines
    _general_engines = (0, [], ("", ""))


_BLOCKED_HINTS = (
    "blocked", "captcha", "too many requests", "rate limit", "ratelimit",
    "forbidden", "access denied", "suspended", "unusual traffic",
)


def _is_blocked_error(message: str) -> bool:
    lowered = (message or "").casefold()
    return any(hint in lowered for hint in _BLOCKED_HINTS)


def _failure_details(exc: Exception) -> tuple[str, bool]:
    status = getattr(getattr(exc, "response", None), "status_code", None)
    message = str(exc)
    if status in {403, 429}:
        return f"http_{status}", True
    if status:
        return f"http_{status}", _is_blocked_error(message)
    if isinstance(exc, httpx.TimeoutException):
        return "timeout", False
    error_type = type(exc).__name__.lower()
    return error_type[:80], _is_blocked_error(message)


def _record_engine_events(events: list[dict]) -> None:
    try:
        search_cache.record_engine_health(events)
    except Exception as exc:
        logger.warning(
            "Could not record engine health events",
            extra={"event_data": {"event": "engine_health.record_failed", "error_type": type(exc).__name__}},
        )


def _record_engine_failures(engines: list[str], elapsed_ms: int, exc: Exception) -> None:
    error_type, blocked = _failure_details(exc)
    events = [
        {"engine": engine, "success": False, "elapsed_ms": elapsed_ms,
         "error_type": error_type, "blocked": blocked}
        for engine in engines if engine
    ]
    if events:
        _record_engine_events(events)


def _record_engine_page(engines: list[str], data: dict, elapsed_ms: int) -> None:
    unresponsive: dict[str, str] = {}
    for item in data.get("unresponsive_engines", []) or []:
        if isinstance(item, (list, tuple)) and len(item) >= 2:
            unresponsive[str(item[0]).casefold()] = str(item[1])
    events: list[dict] = []
    considered: set[str] = set()
    for engine in engines:
        key = engine.casefold()
        if key in considered:
            continue
        considered.add(key)
        if key in unresponsive:
            message = unresponsive[key]
            events.append({
                "engine": engine, "success": False, "elapsed_ms": elapsed_ms,
                "error_type": message[:120], "blocked": _is_blocked_error(message),
            })
        else:
            events.append({
                "engine": engine, "success": True, "elapsed_ms": elapsed_ms,
                "error_type": None, "blocked": False,
            })
    for key, message in unresponsive.items():
        if key not in considered:
            considered.add(key)
            events.append({
                "engine": key, "success": False, "elapsed_ms": elapsed_ms,
                "error_type": message[:120], "blocked": _is_blocked_error(message),
            })
    for item in data.get("results", []) or []:
        if not isinstance(item, dict):
            continue
        engine = str(item.get("engine") or "").strip()
        key = engine.casefold()
        if engine and key not in considered and key not in unresponsive:
            considered.add(key)
            events.append({
                "engine": engine, "success": True, "elapsed_ms": elapsed_ms,
                "error_type": None, "blocked": False,
            })
    if events:
        _record_engine_events(events)


async def _load_general_engines(client: httpx.AsyncClient) -> list[str]:
    global _general_engines
    async with _engine_cache_lock:
        version = _engine_version()
        if (
            time.monotonic() - _general_engines[0] < 300
            and _general_engines[1]
            and _general_engines[2] == version
        ):
            return _general_engines[1]
        try:
            response = await client.get(
                f"{settings.searxng_url.rstrip('/')}/config", timeout=8
            )
            response.raise_for_status()
            configured = response.json().get("engines", [])
            names = list(dict.fromkeys(
                engine["name"] for engine in configured
                if isinstance(engine, dict)
                and "general" in engine.get("categories", [])
                and engine.get("enabled", True)
                and isinstance(engine.get("name"), str)
            ))
            if names:
                _general_engines = (time.monotonic(), names, version)
                return names
        except (httpx.HTTPError, ValueError, TypeError) as exc:
            logger.warning("Could not load SearXNG general engines: %s", exc)
        return []


async def _search_engine_batches(client: httpx.AsyncClient, params: dict, engines: list[str], page: int) -> list[dict]:
    batches = [engines[index:index + ENGINE_BATCH_SIZE] for index in range(0, len(engines), ENGINE_BATCH_SIZE)]
    if not batches:
        batches = [[]]

    async def request(batch: list[str]) -> dict:
        request_params = {**params, "pageno": page}
        if batch:
            request_params.pop("categories", None)
            request_params["engines"] = ",".join(batch)
        started = time.perf_counter()
        try:
            async with _engine_requests:
                response = await client.get(f"{settings.searxng_url.rstrip('/')}/search", params=request_params)
            response.raise_for_status()
            data = response.json()
        except Exception as exc:
            _record_engine_failures(batch, round((time.perf_counter() - started) * 1000), exc)
            raise
        elapsed_ms = round((time.perf_counter() - started) * 1000)
        _record_engine_page(batch, data, elapsed_ms)
        return data

    tasks = {asyncio.create_task(request(batch)) for batch in batches}
    pages: list[dict] = []
    errors: list[Exception] = []
    try:
        while tasks:
            done, tasks = await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
            for task in done:
                try:
                    pages.append(task.result())
                except Exception as exc:
                    errors.append(exc)
                    logger.warning(
                        "SearXNG engine batch failed",
                        extra={"event_data": {
                            "event": "search.engine_batch_failed",
                            "error_type": type(exc).__name__,
                            "status_code": getattr(getattr(exc, "response", None), "status_code", None),
                        }},
                    )
            if tasks and any(page_data.get("results") for page_data in pages):
                done, pending = await asyncio.wait(tasks, timeout=0.25)
                for task in done:
                    try:
                        pages.append(task.result())
                    except Exception as exc:
                        errors.append(exc)
                        logger.warning(
                            "SearXNG engine batch failed",
                            extra={"event_data": {
                                "event": "search.engine_batch_failed",
                                "error_type": type(exc).__name__,
                                "status_code": getattr(getattr(exc, "response", None), "status_code", None),
                            }},
                        )
                tasks = pending
                break
    finally:
        for task in tasks:
            task.cancel()
        if tasks:
            await asyncio.gather(*tasks, return_exceptions=True)
    if not pages and errors:
        raise errors[0]
    return pages


async def web_search(
    query: str,
    categories: list[str] | None = None,
    engines: list[str] | None = None,
    pageno: int = 1,
    time_range: str | None = None,
    language: str | None = None,
    safesearch: int = 0,
) -> dict:
    if not query.strip():
        raise ValueError("query must not be empty")
    total_started = time.perf_counter()
    pageno = max(1, min(pageno, 20))
    query = query.strip()[:500]
    normalized_categories = sorted({item.strip().lower() for item in (categories or [])[:5] if item.strip()})
    category = ",".join(normalized_categories) if normalized_categories else "general"
    selected_engines = sorted({engine.strip().lower() for engine in (engines or [])[:60] if engine.strip()})
    time_range = time_range if time_range in {"day", "week", "month", "year"} else None
    language = language.strip().lower()[:20] if language and language.strip() else None
    safe_level = max(0, min(safesearch, 2))
    filters = {
        "category": category,
        "engines": selected_engines,
        "pageno": pageno,
        "time_range": time_range,
        "language": language,
        "safesearch": safe_level,
    }
    cache_started = time.perf_counter()
    cached = None
    cache_status = "miss"
    try:
        cached, cache_status = search_cache.lookup(query, filters)
    except Exception as exc:
        logger.warning(
            "DuckDB search cache lookup failed",
            extra={"event_data": {"event": "cache.lookup_failed", "error_type": type(exc).__name__}},
        )
    cache_ms = round((time.perf_counter() - cache_started) * 1000)
    cached_rank_ms = 0
    if cached:
        if cache_status == "similar":
            similar_rank_started = time.perf_counter()
            results = rank_results(query, cached.get("results", []), prefer_recent=True if time_range else None)
            cached_rank_ms = round((time.perf_counter() - similar_rank_started) * 1000)
            scored_count = len(results)
            results = [
                item for item in results
                if item.get("relevance_score", 0) >= MIN_BM25_RELEVANCE_SCORE
            ]
            if not results:
                cached = None
                cache_status = "miss"
            else:
                cached["results"] = results[:20]
                cached["total_scored"] = scored_count
                cached["filtered_out"] = scored_count - len(results)
        elif prefers_recent(query, time_range):
            # Edge recency modifiers are normalized out of the exact key, so
            # re-rank on an exact hit to preserve recency ordering for queries
            # such as "最新 AI" that share a key with "AI".
            exact_rank_started = time.perf_counter()
            cached["results"] = rank_results(
                query, cached.get("results", []), prefer_recent=True
            )
            cached_rank_ms = round((time.perf_counter() - exact_rank_started) * 1000)
        if cached:
            cached["query"] = query
            cached["cache_status"] = cache_status
            cached.pop("unresponsive_engines", None)
            cached.pop("engine_health", None)
            cached.pop("warning", None)
            cached["timings"] = {
                "total_ms": round((time.perf_counter() - total_started) * 1000),
                "engine_config_ms": 0,
                "searxng_ms": 0,
                "rank_ms": cached_rank_ms,
                "cache_ms": cache_ms,
            }
            logger.info(
                "web_search cache hit",
                extra={"event_data": {
                    "event": "cache.hit", "cache_status": cache_status,
                    "returned": len(cached.get("results", [])), "cache_ms": cache_ms,
                }},
            )
            return cached

    params: dict[str, str | int] = {
        "q": query,
        "format": "json",
        "categories": category,
        "safesearch": safe_level,
    }
    if time_range:
        params["time_range"] = time_range
    if language:
        params["language"] = language
    engine_config_ms = 0
    searxng_ms = 0
    try:
        async with httpx.AsyncClient(timeout=10, trust_env=True) as client:
            if not selected_engines and category == "general":
                config_started = time.perf_counter()
                selected_engines = await _load_general_engines(client)
                engine_config_ms = round((time.perf_counter() - config_started) * 1000)
            if selected_engines:
                params.pop("categories", None)
                params["engines"] = ",".join(selected_engines)

            search_started = time.perf_counter()
            if selected_engines and not engines and category == "general":
                pages = await _search_engine_batches(client, params, selected_engines, pageno)
            else:
                try:
                    async with _engine_requests:
                        response = await client.get(
                            f"{settings.searxng_url.rstrip('/')}/search",
                            params={**params, "pageno": pageno},
                        )
                    response.raise_for_status()
                    page_data = response.json()
                except Exception as exc:
                    _record_engine_failures(
                        selected_engines,
                        round((time.perf_counter() - search_started) * 1000),
                        exc,
                    )
                    raise
                elapsed_ms = round((time.perf_counter() - search_started) * 1000)
                _record_engine_page(selected_engines, page_data, elapsed_ms)
                pages = [page_data]
            searxng_ms = round((time.perf_counter() - search_started) * 1000)
    except Exception as exc:
        logger.warning(
            "SearXNG search failed; attempting stale cache fallback",
            extra={"event_data": {
                "event": "search.upstream_failed",
                "error_type": type(exc).__name__,
            }},
        )
        stale_payload = None
        try:
            stale_payload, _ = search_cache.lookup_stale(query, filters)
        except Exception as stale_exc:
            logger.warning(
                "Stale cache fallback lookup failed",
                extra={"event_data": {"event": "cache.stale_lookup_failed", "error_type": type(stale_exc).__name__}},
            )
        if stale_payload:
            stale_payload["query"] = query
            stale_payload["cache_status"] = "stale"
            stale_payload["stale"] = True
            stale_payload["stale_reason"] = "upstream_error"
            stale_payload["warning"] = "上游搜索暂时不可用，已返回最近一次的缓存结果，内容可能已过时。"
            stale_payload.pop("unresponsive_engines", None)
            stale_payload.pop("engine_health", None)
            stale_ranked_ms = 0
            if stale_payload.get("results") and prefers_recent(query, time_range):
                stale_rank_started = time.perf_counter()
                stale_payload["results"] = rank_results(
                    query, stale_payload.get("results", []), prefer_recent=True
                )
                stale_ranked_ms = round((time.perf_counter() - stale_rank_started) * 1000)
            stale_payload["timings"] = {
                "total_ms": round((time.perf_counter() - total_started) * 1000),
                "engine_config_ms": engine_config_ms,
                "searxng_ms": 0,
                "rank_ms": stale_ranked_ms,
                "cache_ms": cache_ms,
            }
            logger.info(
                "web_search stale fallback served",
                extra={"event_data": {
                    "event": "cache.stale_fallback",
                    "stale_reason": "upstream_error",
                    "error_type": type(exc).__name__,
                    "returned": len(stale_payload.get("results", [])),
                }},
            )
            return stale_payload
        raise
    candidates = [item for data in pages for item in data.get("results", [])]
    seen: set[str] = set()
    results = []
    for item in candidates:
        url = item.get("url")
        if not isinstance(url, str) or not url:
            continue
        url_key = dedup_url(url)
        if not url_key or url_key in seen:
            continue
        seen.add(url_key)
        results.append({
            "id": f"p{pageno}_result_{len(results) + 1}",
            "title": item.get("title", ""),
            "url": url,
            "snippet": item.get("content", ""),
            "engine": item.get("engine", ""),
            "score": item.get("score"),
            "published_date": item.get("publishedDate"),
        })
        if len(results) == 50:
            break
    ranking_started = time.perf_counter()
    results = rank_results(query, results, prefer_recent=True if time_range else None)
    rank_ms = round((time.perf_counter() - ranking_started) * 1000)
    scored_count = len(results)
    results = [
        item for item in results
        if item.get("relevance_score") is None
        or item["relevance_score"] >= MIN_BM25_RELEVANCE_SCORE
    ]
    timings = {
        "total_ms": round((time.perf_counter() - total_started) * 1000),
        "engine_config_ms": engine_config_ms,
        "searxng_ms": searxng_ms,
        "rank_ms": rank_ms,
        "cache_ms": cache_ms,
    }
    logger.info(
        "web_search timings=%s candidates=%d returned=%d failed_engines=%d",
        timings,
        scored_count,
        min(len(results), 20),
        sum(len(data.get("unresponsive_engines", [])) for data in pages),
    )
    engine_failures = [
        {"engine": item[0], "error": item[1]}
        for data in pages for item in data.get("unresponsive_engines", [])
        if isinstance(item, (list, tuple)) and len(item) >= 2
    ]
    response_data = {
        "query": query,
        "category": category,
        "engine_scope": "all_general" if selected_engines and not engines else "selected",
        "engine_count": len(selected_engines),
        "scorer": "local-bm25",
        "page": pageno,
        "total_scored": scored_count,
        "filtered_out": scored_count - len(results),
        "relevance_threshold": MIN_BM25_RELEVANCE_SCORE,
        "timings": timings,
        "results": results[:20],
        "cache_status": "miss",
    }
    if scored_count and not results:
        logger.info("web_search candidates filtered by relevance threshold query_hash=%s", hashlib.sha256(query.encode()).hexdigest()[:12])
    if results or (not pages) or not engine_failures:
        try:
            search_cache.store(query, filters, response_data, time_range)
        except Exception as exc:
            logger.warning(
                "DuckDB search cache store failed",
                extra={"event_data": {"event": "cache.store_failed", "error_type": type(exc).__name__}},
            )
    return response_data


async def web_search_many(
    queries: list[str],
    categories: list[str] | None = None,
    engines: list[str] | None = None,
    pageno: int = 1,
    time_range: str | None = None,
    language: str | None = None,
    safesearch: int = 0,
) -> dict:
    """Run a bounded batch of independent searches and interleave unique results."""
    clean_queries = []
    seen_queries: set[str] = set()
    for item in queries[:MAX_BATCH_QUERIES]:
        if not isinstance(item, str) or not item.strip():
            continue
        cleaned = item.strip()[:500]
        query_key = " ".join(cleaned.casefold().split())
        if query_key not in seen_queries:
            seen_queries.add(query_key)
            clean_queries.append(cleaned)
    if not clean_queries:
        raise ValueError("at least one non-empty query is required")
    if len(clean_queries) == 1:
        return await web_search(
            clean_queries[0], categories, engines, pageno,
            time_range, language, safesearch,
        )

    semaphore = asyncio.Semaphore(MAX_PARALLEL_QUERIES)

    async def run_one(query: str) -> dict:
        async with semaphore:
            return await web_search(
                query, categories, engines, pageno,
                time_range, language, safesearch,
            )

    started = time.perf_counter()
    outcomes = await asyncio.gather(
        *(run_one(query) for query in clean_queries), return_exceptions=True
    )
    responses: list[dict] = []
    successful_queries: list[str] = []
    query_failures: list[dict] = []
    for query, outcome in zip(clean_queries, outcomes):
        if isinstance(outcome, asyncio.CancelledError):
            raise outcome
        if isinstance(outcome, Exception):
            logger.warning(
                "web_search batch query failed",
                extra={"event_data": {
                    "event": "search.batch_query_failed",
                    "query_hash": hashlib.sha256(query.encode()).hexdigest()[:12],
                    "error_type": type(outcome).__name__,
                }},
            )
            query_failures.append({"query": query, "error_type": type(outcome).__name__})
            continue
        responses.append(outcome)
        successful_queries.append(query)
    if not responses:
        elapsed = round((time.perf_counter() - started) * 1000)
        return {
            "query": clean_queries[0], "queries": clean_queries,
            "category": ",".join(sorted({item.strip().lower() for item in (categories or [])[:5] if item.strip()})) or "general",
            "page": max(1, min(pageno, 20)), "results": [],
            "total_scored": 0, "filtered_out": 0, "cache_status": "miss",
            "timings": {"total_ms": elapsed},
            "per_query": [{"query": query, "result_count": 0} for query in clean_queries],
        }
    merged: list[dict] = []
    by_url: dict[str, dict] = {}
    for rank in range(max((len(item.get("results", [])) for item in responses), default=0)):
        for query, response in zip(successful_queries, responses):
            results = response.get("results", [])
            if rank >= len(results):
                continue
            result = results[rank]
            raw_url = str(result.get("url") or "")
            url_key = normalize_url(raw_url) or raw_url.casefold().rstrip("/")
            if not url_key:
                continue
            existing = by_url.get(url_key)
            if existing:
                if query not in existing["matched_queries"]:
                    existing["matched_queries"].append(query)
                new_score = result.get("relevance_score")
                if isinstance(new_score, (int, float)):
                    existing["relevance_score"] = max(float(existing.get("relevance_score") or 0), float(new_score))
                continue
            entry = {
                **result,
                "id": f"batch_{len(merged) + 1}",
                "matched_query": query,
                "matched_queries": [query],
            }
            by_url[url_key] = entry
            merged.append(entry)
            if len(merged) >= MAX_BATCH_RESULTS:
                break
        if len(merged) >= MAX_BATCH_RESULTS:
            break

    for entry in merged:
        matches = len(entry.get("matched_queries", []))
        entry["multi_query_matches"] = matches
        if matches > 1:
            entry["relevance_score"] = round(
                float(entry.get("relevance_score") or 0) + 0.15 * (matches - 1), 4
            )
    ordered = sorted(
        enumerate(merged),
        key=lambda pair: (
            pair[1].get("multi_query_matches", 1),
            float(pair[1].get("relevance_score") or 0),
            -pair[0],
        ),
        reverse=True,
    )
    merged = [{**entry, "id": f"batch_{index + 1}"} for index, (_, entry) in enumerate(ordered)]

    timing_sets = [item.get("timings", {}) for item in responses]
    first = responses[0]
    response_by_query = dict(zip(successful_queries, responses))
    per_query = []
    for query in clean_queries:
        response = response_by_query.get(query)
        if response is None:
            per_query.append({
                "query": query, "result_count": 0,
            })
        else:
            per_query.append({
                "query": query,
                "result_count": len(response.get("results", [])),
                "cache_status": response.get("cache_status", "unknown"),
                "timings": response.get("timings", {}),
            })
    return {
        **first,
        "query": clean_queries[0],
        "queries": clean_queries,
        "results": merged,
        "total_scored": sum(item.get("total_scored", 0) for item in responses),
        "filtered_out": sum(item.get("filtered_out", 0) for item in responses),
        "engine_count": max((item.get("engine_count", 0) for item in responses), default=0),
        "timings": {
            "total_ms": round((time.perf_counter() - started) * 1000),
            "engine_config_ms": max((item.get("engine_config_ms", 0) for item in timing_sets), default=0),
            "searxng_ms": max((item.get("searxng_ms", 0) for item in timing_sets), default=0),
            "rank_ms": sum(item.get("rank_ms", 0) for item in timing_sets),
            "cache_ms": sum(item.get("cache_ms", 0) for item in timing_sets),
        },
        "cache_status": "batch",
        "per_query": per_query,
    }
