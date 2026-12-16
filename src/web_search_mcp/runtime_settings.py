import json
import os
import threading
from pathlib import Path
from urllib.parse import urlsplit

_lock = threading.RLock()
_DEFAULTS = {
    "ttl_hours": {"default": 720, "year": 168, "month": 24, "week": 6, "day": 1},
    "stale_grace_hours": int(os.getenv("STALE_GRACE_HOURS", "168")),
    "fetch_cache_hours": int(os.getenv("FETCH_CACHE_HOURS", "24")),
    "fuzzy_min_jaccard": float(os.getenv("FUZZY_MIN_JACCARD", "0.55")),
    "fuzzy_min_sequence": float(os.getenv("FUZZY_MIN_SEQUENCE", "0.68")),
    "fetch_proxies": [item.strip() for item in os.getenv("FETCH_PROXIES", "").split(",") if item.strip()],
    "allow_domains": [],
    "deny_domains": [],
}
_SCALAR_KEYS = (
    "stale_grace_hours",
    "fetch_cache_hours",
    "fuzzy_min_jaccard",
    "fuzzy_min_sequence",
)


def _path() -> Path:
    database = Path(os.getenv("SEARCH_CACHE_DB", "/var/lib/web-search-mcp/search.duckdb"))
    return database.parent / "runtime-settings.json"


def get_runtime_settings() -> dict:
    with _lock:
        path = _path()
        try:
            stored = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            stored = {}
        result = {**_DEFAULTS, **stored}
        result["ttl_hours"] = {**_DEFAULTS["ttl_hours"], **result.get("ttl_hours", {})}
        return result


def update_runtime_settings(values: dict) -> dict:
    with _lock:
        current = get_runtime_settings()
        if "ttl_hours" in values:
            current["ttl_hours"].update(values["ttl_hours"])
        for key in _SCALAR_KEYS:
            if key in values:
                current[key] = values[key]
        for key in ("fetch_proxies", "allow_domains", "deny_domains"):
            if key in values:
                current[key] = values[key]
        path = _path()
        path.parent.mkdir(parents=True, exist_ok=True)
        temporary = path.with_suffix(".tmp")
        temporary.write_text(json.dumps(current, ensure_ascii=False, indent=2), encoding="utf-8")
        os.chmod(temporary, 0o600)
        temporary.replace(path)
        return current


def proxy_port(proxy: str | None) -> str:
    if not proxy:
        return "direct"
    return str(urlsplit(proxy).port or "unknown")
