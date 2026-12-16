import json
import os
import tempfile
import threading
from datetime import datetime, timezone
from pathlib import Path

import httpx

from .config import settings

_lock = threading.RLock()
_RESTART_FILE = "searxng-restart.request"
_OVERRIDES_FILE = "searxng-engine-overrides.json"
_STATUS_FILE = "searxng-engine-status.json"
_SNAPSHOT_FILE = "searxng-engine-snapshot.json"


def _data_dir() -> Path:
    database = Path(os.getenv("SEARCH_CACHE_DB", "/var/lib/web-search-mcp/search.duckdb"))
    return database.parent


def _read_json(filename: str, fallback: dict) -> dict:
    try:
        value = json.loads((_data_dir() / filename).read_text(encoding="utf-8"))
        return value if isinstance(value, dict) else fallback.copy()
    except (OSError, ValueError):
        return fallback.copy()


def _write_json(filename: str, value: dict, mode: int = 0o600) -> None:
    directory = _data_dir()
    directory.mkdir(parents=True, exist_ok=True)
    fd, temporary = tempfile.mkstemp(prefix=f".{filename}.", dir=directory)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as file:
            json.dump(value, file, ensure_ascii=False, indent=2)
            file.flush()
            os.fsync(file.fileno())
        os.chmod(temporary, mode)
        os.replace(temporary, directory / filename)
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)


def engine_overrides() -> dict[str, bool]:
    value = _read_json(_OVERRIDES_FILE, {})
    engines = value.get("engines", {})
    if not isinstance(engines, dict):
        return {}
    return {name: enabled for name, enabled in engines.items()
            if isinstance(name, str) and isinstance(enabled, bool)}


def engine_status() -> dict:
    return _read_json(_STATUS_FILE, {"status": "applied", "updated_at": None})


def config_snapshot() -> dict | None:
    value = _read_json(_SNAPSHOT_FILE, {})
    return value or None


def restart_requested() -> bool:
    return (_data_dir() / _RESTART_FILE).exists()


def request_restart() -> None:
    directory = _data_dir()
    directory.mkdir(parents=True, exist_ok=True)
    (_data_dir() / _RESTART_FILE).touch()


def set_engine_overrides(overrides: dict[str, bool]) -> None:
    with _lock:
        existing = engine_overrides()
        existing.update(overrides)
        _write_json(_OVERRIDES_FILE, {
            "engines": existing,
            "updated_at": datetime.now(timezone.utc).isoformat(),
        })
        _write_json(_STATUS_FILE, {
            "status": "pending",
            "updated_at": datetime.now(timezone.utc).isoformat(),
            "error": None,
        }, mode=0o644)
        _invalidate_search_engine_cache()
        request_restart()


def clear_engine_overrides() -> None:
    with _lock:
        _write_json(_OVERRIDES_FILE, {
            "engines": {},
            "updated_at": datetime.now(timezone.utc).isoformat(),
        })
        _write_json(_STATUS_FILE, {
            "status": "pending",
            "updated_at": datetime.now(timezone.utc).isoformat(),
            "error": None,
        }, mode=0o644)
        _invalidate_search_engine_cache()
        request_restart()


def _invalidate_search_engine_cache() -> None:
    from .search import invalidate_engine_cache

    invalidate_engine_cache()


async def get_searxng_config() -> dict:
    async with httpx.AsyncClient(timeout=8.0, trust_env=False) as client:
        response = await client.get(f"{settings.searxng_url.rstrip('/')}/config")
        response.raise_for_status()
        data = response.json()
    if not isinstance(data, dict) or not isinstance(data.get("engines"), list):
        raise ValueError("Unexpected SearXNG config response")
    _write_json(_SNAPSHOT_FILE, data)
    return data
