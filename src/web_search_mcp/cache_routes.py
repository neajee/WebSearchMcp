import asyncio
import csv
import io
import json
import logging
import os
import shutil
import socket
import time
from datetime import datetime, timezone
from pathlib import Path
from urllib.parse import urlsplit

import httpx
from starlette.requests import Request
from starlette.responses import HTMLResponse, JSONResponse, Response
from starlette.routing import Route

from .cache_view import get_cache_page
from .config import settings
from .fetch import fetcher
from .runtime_settings import get_runtime_settings, proxy_port, update_runtime_settings
from .searxng_admin import (
    clear_engine_overrides,
    config_snapshot,
    engine_overrides,
    engine_status,
    get_searxng_config,
    set_engine_overrides,
)
from .search import web_search, web_search_many
from .search_cache import search_cache

logger = logging.getLogger(__name__)


def _json_error(message: str, status: int) -> JSONResponse:
    return JSONResponse({"error": message}, status_code=status, headers={"Cache-Control": "no-store"})


def _same_origin(request: Request) -> bool:
    origin = request.headers.get("origin")
    if not origin:
        return False
    parsed = urlsplit(origin)
    if parsed.scheme not in {"http", "https"}:
        return False
    forwarded_host = request.headers.get("x-forwarded-host")
    request_host = forwarded_host or request.headers.get("host", "")
    forwarded_scheme = request.headers.get("x-forwarded-proto", request.url.scheme).split(",", 1)[0].strip()
    expected = urlsplit(f"{forwarded_scheme}://{request_host}")
    return (
        parsed.scheme == expected.scheme
        and parsed.hostname == expected.hostname
        and parsed.port == expected.port
    )


async def _body(request: Request) -> dict | None:
    try:
        value = await request.json()
    except Exception:
        return None
    return value if isinstance(value, dict) else None


async def cache_page(_: Request) -> HTMLResponse:
    page = get_cache_page()
    if page is None:
        return HTMLResponse(
            "<!doctype html><meta charset=utf-8><title>WebSearch</title>"
            "<p>WebSearch console is not built. Run <code>npm run build</code> in <code>frontend/</code>.</p>",
            status_code=503,
            headers={"Cache-Control": "no-store"},
        )
    return HTMLResponse(page, headers={"Cache-Control": "no-store"})


async def cache_data(request: Request) -> JSONResponse:
    params = request.query_params
    try:
        limit = int(params.get("limit", "10"))
        offset = int(params.get("offset", "0"))
        data = search_cache.list_entries(
            query=params.get("q", ""), limit=limit, offset=offset,
            status=params.get("status", "all"), category=params.get("category", ""),
            engine=params.get("engine", ""), language=params.get("language", ""),
            time_range=params.get("time_range", ""), hit_type=params.get("hit_type", ""),
            sort=params.get("sort", "recent"),
        )
        return JSONResponse(data, headers={"Cache-Control": "no-store"})
    except ValueError:
        return _json_error("Invalid pagination values", 400)
    except Exception as exc:
        logger.exception("Cache list query failed: %s", exc)
        return _json_error("Cache data is temporarily unavailable", 503)


async def cache_detail(request: Request) -> JSONResponse:
    try:
        data = search_cache.get_entry(request.path_params["cache_key"])
        if data is None:
            return _json_error("Cache entry not found", 404)
        return JSONResponse(data, headers={"Cache-Control": "no-store"})
    except Exception as exc:
        logger.exception("Cache detail query failed: %s", exc)
        return _json_error("Cache data is temporarily unavailable", 503)


async def mutate_cache(request: Request) -> JSONResponse:
    if not _same_origin(request):
        return _json_error("Same-origin request required", 403)
    key = request.path_params["cache_key"]
    if request.method == "DELETE":
        deleted = search_cache.delete_entries([key])
        return JSONResponse({"deleted": deleted}, headers={"Cache-Control": "no-store"})
    body = await _body(request)
    if body is None:
        return _json_error("Invalid request body", 400)
    if isinstance(body.get("pinned"), bool):
        updated = search_cache.set_pinned(key, body["pinned"])
    elif isinstance(body.get("ttl_seconds"), int):
        updated = search_cache.set_ttl(key, body["ttl_seconds"])
    else:
        return _json_error("Expected pinned or ttl_seconds", 400)
    return JSONResponse({"updated": updated}, status_code=200 if updated else 404,
                        headers={"Cache-Control": "no-store"})


async def cache_actions(request: Request) -> JSONResponse:
    if not _same_origin(request):
        return _json_error("Same-origin request required", 403)
    body = await _body(request)
    if body is None:
        return _json_error("Invalid request body", 400)
    action = body.get("action")
    if action == "delete":
        keys = body.get("keys", [])
        if not isinstance(keys, list):
            return _json_error("keys must be a list", 400)
        count = search_cache.delete_entries(keys[:200])
    elif action == "clear_expired":
        count = search_cache.clear_expired()
    elif action == "clear_all":
        count = search_cache.clear_all()
    else:
        return _json_error("Unknown cache action", 400)
    return JSONResponse({"deleted": count}, headers={"Cache-Control": "no-store"})


async def cache_refresh(request: Request) -> JSONResponse:
    if not _same_origin(request):
        return _json_error("Same-origin request required", 403)
    item = search_cache.get_entry(request.path_params["cache_key"])
    if item is None:
        return _json_error("Cache entry not found", 404)
    filters = item["filters"]
    try:
        result = await web_search(
            item["query"],
            [part for part in filters.get("category", "general").split(",") if part],
            filters.get("engines") or None,
            filters.get("pageno", 1), filters.get("time_range"),
            filters.get("language"), filters.get("safesearch", 0),
        )
        return JSONResponse(result, headers={"Cache-Control": "no-store"})
    except Exception as exc:
        logger.exception("Manual cache refresh failed: %s", exc)
        return _json_error("Search request failed", 502)


async def cache_export(request: Request) -> Response:
    fmt = request.query_params.get("format", "json").lower()
    entries = search_cache.export_entries()
    if fmt == "csv":
        output = io.StringIO()
        fields = ["cache_key", "payload", "filters", "cached_at", "expires_at", "exact_hits",
                  "similar_hits", "last_hit_at", "last_hit_type", "pinned", "ttl_seconds"]
        writer = csv.DictWriter(output, fieldnames=fields)
        writer.writeheader()
        for entry in entries:
            entry = dict(entry)
            entry["payload"] = json.dumps(entry["payload"], ensure_ascii=False)
            entry["filters"] = json.dumps(entry["filters"], ensure_ascii=False)
            writer.writerow(entry)
        return Response(output.getvalue(), media_type="text/csv; charset=utf-8",
                        headers={"Content-Disposition": "attachment; filename=search-cache.csv"})
    if fmt != "json":
        return _json_error("format must be json or csv", 400)
    return JSONResponse(entries, headers={"Content-Disposition": "attachment; filename=search-cache.json"})


async def fetch_records(request: Request) -> JSONResponse:
    params = request.query_params
    try:
        data = search_cache.list_fetches(params.get("q", ""), params.get("status", "all"),
                                         int(params.get("limit", "50")), int(params.get("offset", "0")))
        return JSONResponse(data, headers={"Cache-Control": "no-store"})
    except ValueError:
        return _json_error("Invalid pagination values", 400)


async def service_logs(request: Request) -> JSONResponse:
    params = request.query_params
    try:
        limit = max(1, min(int(params.get("limit", "100")), 500))
        offset = max(0, int(params.get("offset", "0")))
    except ValueError:
        return _json_error("Invalid pagination values", 400)
    try:
        data = search_cache.list_logs(params.get("level", ""), params.get("q", ""), limit, offset)
        return JSONResponse(data, headers={"Cache-Control": "no-store"})
    except Exception as exc:
        logger.exception("Service log query failed: %s", exc)
        return _json_error("Service logs are temporarily unavailable", 503)


async def cache_settings(request: Request) -> JSONResponse:
    if request.method == "GET":
        return JSONResponse(get_runtime_settings(), headers={"Cache-Control": "no-store"})
    if not _same_origin(request):
        return _json_error("Same-origin request required", 403)
    body = await _body(request)
    if body is None:
        return _json_error("Invalid request body", 400)
    try:
        values = {}
        if "ttl_hours" in body:
            ttl = body["ttl_hours"]
            if not isinstance(ttl, dict) or any(key not in {"default", "day", "week", "month", "year"} for key in ttl):
                return _json_error("Invalid TTL rules", 400)
            values["ttl_hours"] = {key: max(1, min(int(value), 87600)) for key, value in ttl.items()}
        for key in ("stale_grace_hours", "fetch_cache_hours"):
            if key in body:
                value = body[key]
                if isinstance(value, bool) or not isinstance(value, (int, float)):
                    return _json_error(f"{key} must be a number", 400)
                values[key] = max(0, min(int(value), 87600))
        for key in ("fuzzy_min_jaccard", "fuzzy_min_sequence"):
            if key in body:
                value = body[key]
                if isinstance(value, bool) or not isinstance(value, (int, float)):
                    return _json_error(f"{key} must be a number", 400)
                values[key] = round(max(0.3, min(float(value), 0.99)), 2)
        for key in ("fetch_proxies", "allow_domains", "deny_domains"):
            if key in body:
                if not isinstance(body[key], list) or len(body[key]) > 50:
                    return _json_error(f"{key} must be a list of at most 50 items", 400)
                values[key] = [str(value).strip() for value in body[key] if str(value).strip()]
        for proxy in values.get("fetch_proxies", []):
            parsed = urlsplit(proxy)
            if parsed.scheme not in {"http", "https"} or not parsed.hostname:
                return _json_error("Proxy URLs must use http or https", 400)
        for key in ("allow_domains", "deny_domains"):
            if any("/" in domain or " " in domain for domain in values.get(key, [])):
                return _json_error("Domain rules must contain hostnames only", 400)
        return JSONResponse(update_runtime_settings(values), headers={"Cache-Control": "no-store"})
    except (TypeError, ValueError):
        return _json_error("Invalid settings values", 400)


async def searxng_engines(request: Request) -> JSONResponse:
    if request.method == "GET":
        stale = False
        try:
            config = await get_searxng_config()
        except Exception as exc:
            logger.warning("SearXNG config unavailable: %s", type(exc).__name__)
            config = config_snapshot()
            if config is None:
                return _json_error("SearXNG config is temporarily unavailable", 503)
            stale = True
        overrides = engine_overrides()
        engines = []
        for item in config["engines"]:
            if not isinstance(item, dict) or not isinstance(item.get("name"), str):
                continue
            name = item["name"]
            engines.append({
                "name": name,
                "enabled": bool(item.get("enabled", False)),
                "categories": item.get("categories", []),
                "shortcut": item.get("shortcut", ""),
                "overridden": name in overrides,
            })
        return JSONResponse({
            "instance_name": config.get("instance_name", "SearXNG"),
            "categories": config.get("categories", []),
            "engines": engines,
            "overrides": overrides,
            "apply": engine_status(),
            "stale": stale,
        }, headers={"Cache-Control": "no-store"})

    if not _same_origin(request):
        return _json_error("Same-origin request required", 403)
    if request.method == "DELETE":
        clear_engine_overrides()
        return JSONResponse({"status": "pending", "reset": True}, status_code=202,
                            headers={"Cache-Control": "no-store"})

    body = await _body(request)
    changes = body.get("engines") if body else None
    if not isinstance(changes, list) or not changes or len(changes) > 250:
        return _json_error("engines must be a list of 1 to 250 changes", 400)
    if any(not isinstance(item, dict) or not isinstance(item.get("name"), str)
           or not isinstance(item.get("enabled"), bool) for item in changes):
        return _json_error("Each engine change needs a name and enabled boolean", 400)
    names = [item["name"].strip() for item in changes]
    if any(not name or len(name) > 120 for name in names) or len(set(names)) != len(names):
        return _json_error("Engine names must be unique and non-empty", 400)
    try:
        config = await get_searxng_config()
    except Exception as exc:
        logger.warning("SearXNG config unavailable: %s", type(exc).__name__)
        return _json_error("SearXNG config is temporarily unavailable", 503)
    available = {item.get("name") for item in config["engines"] if isinstance(item, dict)}
    unknown = sorted(set(names) - available)
    if unknown:
        return JSONResponse({"error": "Unknown engine names", "engines": unknown}, status_code=400,
                            headers={"Cache-Control": "no-store"})
    set_engine_overrides({item["name"].strip(): item["enabled"] for item in changes})
    return JSONResponse({"status": "pending", "updated": len(changes)}, status_code=202,
                        headers={"Cache-Control": "no-store"})


async def test_search(request: Request) -> JSONResponse:
    if not _same_origin(request):
        return _json_error("Same-origin request required", 403)
    body = await _body(request)
    if body is None or not body.get("query"):
        return _json_error("query is required", 400)
    started = time.perf_counter()
    query = body["query"]
    try:
        if isinstance(query, list) and len(query) > 1:
            data = await web_search_many(query[:5], body.get("categories"), body.get("engines"),
                                         body.get("pageno", 1), body.get("time_range"),
                                         body.get("language"), body.get("safesearch", 0))
        else:
            data = await web_search(query[0] if isinstance(query, list) else query,
                                    body.get("categories"), body.get("engines"),
                                    body.get("pageno", 1), body.get("time_range"),
                                    body.get("language"), body.get("safesearch", 0))
        return JSONResponse({**data, "playground_ms": round((time.perf_counter() - started) * 1000)},
                            headers={"Cache-Control": "no-store"})
    except Exception as exc:
        logger.warning("Search playground request failed: %s", type(exc).__name__)
        return JSONResponse({"query": query, "results": [],
                             "playground_ms": round((time.perf_counter() - started) * 1000)},
                            headers={"Cache-Control": "no-store"})


async def test_fetch(request: Request) -> JSONResponse:
    if not _same_origin(request):
        return _json_error("Same-origin request required", 403)
    body = await _body(request)
    if body is None or not isinstance(body.get("url"), str):
        return _json_error("url is required", 400)
    started = time.perf_counter()
    try:
        page = await fetcher.fetch(body["url"], body.get("max_chars", 12000))
        elapsed = round((time.perf_counter() - started) * 1000)
        if page.get("cache_status") != "hit":
            search_cache.record_fetch(page["url"], page["status"], elapsed,
                                      proxy_port(page.get("proxy")), None)
        return JSONResponse({"url": page["url"], "status": page["status"], "title": page["title"],
                             "markdown": page["markdown"], "proxy_port": proxy_port(page.get("proxy")),
                             "elapsed_ms": elapsed, "cache_status": page.get("cache_status", "miss"),
                             "requires_js": bool(page.get("requires_js")), "warning": page.get("warning"),
                             "cached_at": page.get("cached_at")},
                            headers={"Cache-Control": "no-store"})
    except Exception as exc:
        elapsed = round((time.perf_counter() - started) * 1000)
        search_cache.record_fetch(body["url"], None, elapsed, None, type(exc).__name__)
        return JSONResponse({"url": body["url"], "error": str(exc), "error_type": type(exc).__name__,
                             "elapsed_ms": elapsed},
                            headers={"Cache-Control": "no-store"})


def _valkey_ping() -> bool:
    host = os.getenv("VALKEY_HOST", "127.0.0.1")
    try:
        port = int(os.getenv("VALKEY_PORT", "6379"))
        with socket.create_connection((host, port), timeout=0.6) as connection:
            connection.sendall(b"*1\r\n$4\r\nPING\r\n")
            return b"PONG" in connection.recv(64)
    except (OSError, ValueError):
        return False


async def healthz(_: Request) -> JSONResponse:
    database_ok = search_cache.health_check()
    searxng_started = time.perf_counter()
    searxng_check: dict = {"status": "ok"}
    try:
        async with httpx.AsyncClient(timeout=1.5, trust_env=False) as client:
            response = await client.get(f"{settings.searxng_url.rstrip('/')}/config")
            response.raise_for_status()
            data = response.json()
            if not isinstance(data, dict) or not isinstance(data.get("engines"), list):
                raise ValueError("Unexpected SearXNG response")
        searxng_check["latency_ms"] = round((time.perf_counter() - searxng_started) * 1000)
    except Exception as exc:
        searxng_check = {
            "status": "unavailable",
            "latency_ms": round((time.perf_counter() - searxng_started) * 1000),
            "error_type": type(exc).__name__,
        }
    valkey_ok = await asyncio.to_thread(_valkey_ping)
    valkey_check = {"status": "ok" if valkey_ok else "unavailable"}
    database_dir = Path(os.getenv("SEARCH_CACHE_DB", "/var/lib/web-search-mcp/search.duckdb")).parent
    try:
        disk = shutil.disk_usage(database_dir if database_dir.exists() else Path("/"))
        used_percent = round(100 * disk.used / disk.total, 1) if disk.total else 0.0
        disk_check = {
            "status": "ok" if used_percent < 92 else "degraded",
            "total_bytes": disk.total,
            "free_bytes": disk.free,
            "used_percent": used_percent,
        }
    except OSError as exc:
        disk_check = {"status": "unavailable", "error_type": type(exc).__name__}
    healthy = database_ok and searxng_check["status"] == "ok" and valkey_ok and disk_check["status"] == "ok"
    payload = {
        "status": "ok" if healthy else ("degraded" if database_ok else "unhealthy"),
        "service": "WebSearch",
        "timestamp": datetime.now(timezone.utc).isoformat(),
        "checks": {
            "database": {"status": "ok" if database_ok else "unavailable"},
            "searxng": searxng_check,
            "valkey": valkey_check,
            "disk": disk_check,
        },
    }
    return JSONResponse(payload, status_code=200 if database_ok else 503,
                        headers={"Cache-Control": "no-store"})


async def cache_health(_: Request) -> JSONResponse:
    return JSONResponse({
        "engines": search_cache.engine_health(),
        "proxies": search_cache.proxy_health(),
    }, headers={"Cache-Control": "no-store"})


cache_routes = [
    Route("/", cache_page, methods=["GET"]),
    Route("/healthz", healthz, methods=["GET"]),
    Route("/cache/health", cache_health, methods=["GET"]),
    Route("/cache/data", cache_data, methods=["GET"]),
    Route("/cache/data/{cache_key:str}", cache_detail, methods=["GET"]),
    Route("/cache/data/{cache_key:str}", mutate_cache, methods=["PATCH", "DELETE"]),
    Route("/cache/data/{cache_key:str}/refresh", cache_refresh, methods=["POST"]),
    Route("/cache/actions", cache_actions, methods=["POST"]),
    Route("/cache/export", cache_export, methods=["GET"]),
    Route("/cache/fetches", fetch_records, methods=["GET"]),
    Route("/cache/logs", service_logs, methods=["GET"]),
    Route("/cache/settings", cache_settings, methods=["GET", "PUT"]),
    Route("/cache/searxng/engines", searxng_engines, methods=["GET", "PUT", "DELETE"]),
    Route("/cache/test/search", test_search, methods=["POST"]),
    Route("/cache/test/fetch", test_fetch, methods=["POST"]),
    Route("/cache", cache_page, methods=["GET"]),
]
