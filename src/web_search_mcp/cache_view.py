import os
from pathlib import Path

_CONSOLE_PAGE_CACHE: tuple[str, float, str] | None = None


def _console_page_candidates() -> list[Path]:
    paths: list[Path] = []
    configured = os.getenv("MCP_CONSOLE_HTML", "").strip()
    if configured:
        paths.append(Path(configured))
    # Source checkout: <repo>/src/web_search_mcp/cache_view.py -> <repo>/frontend/dist/index.html
    paths.append(Path(__file__).resolve().parents[2] / "frontend" / "dist" / "index.html")
    paths.append(Path("/opt/websearch/index.html"))
    return paths


def get_cache_page() -> str | None:
    """Return the built console HTML, reloading it when the file changes."""
    global _CONSOLE_PAGE_CACHE
    for path in _console_page_candidates():
        try:
            stat = path.stat()
        except OSError:
            continue
        if not path.is_file():
            continue
        key = str(path)
        cached = _CONSOLE_PAGE_CACHE
        if cached and cached[0] == key and cached[1] == stat.st_mtime:
            return cached[2]
        try:
            html = path.read_text(encoding="utf-8")
        except OSError:
            continue
        _CONSOLE_PAGE_CACHE = (key, stat.st_mtime, html)
        return html
    return None
