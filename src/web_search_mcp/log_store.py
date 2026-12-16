import os
from pathlib import Path

from .search_cache import search_cache


def legacy_log_dir() -> Path:
    configured = os.getenv("MCP_LEGACY_LOG_DIR") or os.getenv("MCP_LOG_DIR")
    return Path(configured or "/var/log/web-search-mcp")


def migrate_legacy_logs() -> int:
    return search_cache.import_legacy_logs(legacy_log_dir())
