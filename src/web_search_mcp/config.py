import os
from dataclasses import dataclass


def _fetch_proxies() -> tuple[str, ...]:
    configured = tuple(
        proxy.strip()
        for proxy in os.getenv("FETCH_PROXIES", "").split(",")
        if proxy.strip()
    )
    if configured:
        return configured
    single_proxy = os.getenv("OUTBOUND_PROXY", "").strip()
    return (single_proxy,) if single_proxy else ()


@dataclass(frozen=True)
class Settings:
    searxng_url: str = os.getenv("SEARXNG_URL", "http://searxng-core:8080")
    outbound_proxy: str = os.getenv("OUTBOUND_PROXY", "").strip()
    fetch_proxies: tuple[str, ...] = _fetch_proxies()
    fetch_timeout: float = float(os.getenv("FETCH_TIMEOUT", "20"))
    fetch_proxy_timeout: float = float(os.getenv("FETCH_PROXY_TIMEOUT", "2"))
    fetch_concurrency: int = int(os.getenv("FETCH_CONCURRENCY", "8"))
    max_fetch_bytes: int = int(os.getenv("MAX_FETCH_BYTES", "5000000"))
    max_text_chars: int = int(os.getenv("MAX_TEXT_CHARS", "20000"))
settings = Settings()
