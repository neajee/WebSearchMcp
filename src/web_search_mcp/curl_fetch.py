import asyncio
import atexit
import logging
import re
import threading
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from html import unescape
from html.parser import HTMLParser

from curl_cffi.requests import Session

from .config import settings
from .runtime_settings import get_runtime_settings, proxy_port

logger = logging.getLogger(__name__)
REDIRECT_STATUSES = {301, 302, 303, 307, 308}
CHUNK_SIZE = 64 * 1024


@dataclass(frozen=True)
class FetchResponse:
    url: str
    status: int
    content_type: str
    location: str | None
    title: str
    body: str
    proxy: str | None = None


class _TitleParser(HTMLParser):
    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self._inside_title = False
        self.parts: list[str] = []

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        if tag.lower() == "title":
            self._inside_title = True

    def handle_endtag(self, tag: str) -> None:
        if tag.lower() == "title":
            self._inside_title = False

    def handle_data(self, data: str) -> None:
        if self._inside_title:
            self.parts.append(data)


def _title_from_html(body: str) -> str:
    parser = _TitleParser()
    try:
        parser.feed(body)
    except Exception:
        match = re.search(r"<title\b[^>]*>(.*?)</title\s*>", body, re.I | re.S)
        return unescape(re.sub(r"<[^>]+>", "", match.group(1))).strip()[:500] if match else ""
    return " ".join(" ".join(parser.parts).split())[:500]


class CurlFetchPool:
    def __init__(self) -> None:
        self._executor = ThreadPoolExecutor(
            max_workers=max(1, settings.fetch_concurrency),
            thread_name_prefix="curl-fetch",
        )
        self._proxy_index = 0
        self._preferred_proxy: str | None = None
        self._proxy_lock = threading.Lock()
        atexit.register(self.close)

    def _proxy_order(self) -> tuple[str | None, ...]:
        proxies = tuple(get_runtime_settings().get("fetch_proxies", [])) or (None,)
        with self._proxy_lock:
            if self._preferred_proxy in proxies:
                start = proxies.index(self._preferred_proxy)
            else:
                start = self._proxy_index % len(proxies)
        return proxies[start:] + proxies[:start]

    def _remember_proxy(self, proxy: str | None) -> None:
        if proxy is None:
            return
        proxies = tuple(get_runtime_settings().get("fetch_proxies", []))
        with self._proxy_lock:
            self._preferred_proxy = proxy
            self._proxy_index = proxies.index(proxy) if proxy in proxies else 0

    def _advance_after_failure(self, first_proxy: str | None) -> None:
        proxies = tuple(get_runtime_settings().get("fetch_proxies", []))
        if not proxies:
            return
        with self._proxy_lock:
            if self._preferred_proxy == first_proxy:
                self._preferred_proxy = None
            start = proxies.index(first_proxy) if first_proxy in proxies else self._proxy_index
            self._proxy_index = (start + 1) % len(proxies)

    @staticmethod
    def _request_once(url: str, proxy: str | None) -> FetchResponse:
        timeout = min(settings.fetch_timeout, settings.fetch_proxy_timeout)
        with Session(impersonate="chrome", trust_env=False, timeout=timeout) as session:
            with session.stream(
                "GET",
                url,
                proxy=proxy,
                timeout=timeout,
                allow_redirects=False,
            ) as response:
                status = response.status_code
                content_type = response.headers.get("content-type", "")
                location = response.headers.get("location")
                if status in REDIRECT_STATUSES:
                    return FetchResponse(
                        str(response.url), status, content_type, location, "", "", proxy
                    )

                content_length = response.headers.get("content-length")
                if content_length:
                    try:
                        declared_size = int(content_length)
                    except ValueError:
                        declared_size = 0
                    if declared_size > settings.max_fetch_bytes:
                        raise ValueError("Page exceeds MAX_FETCH_BYTES")

                chunks = bytearray()
                for chunk in response.iter_content(CHUNK_SIZE):
                    if len(chunks) + len(chunk) > settings.max_fetch_bytes:
                        raise ValueError("Page exceeds MAX_FETCH_BYTES")
                    chunks.extend(chunk)
                body = bytes(chunks).decode(response.encoding or "utf-8", errors="replace")
                return FetchResponse(
                    str(response.url), status, content_type, location,
                    _title_from_html(body), body, proxy,
                )

    async def get(self, url: str) -> FetchResponse:
        loop = asyncio.get_running_loop()
        last_error: Exception | None = None
        proxy_order = self._proxy_order()
        for proxy in proxy_order:
            try:
                response = await loop.run_in_executor(
                    self._executor, self._request_once, url, proxy
                )
            except ValueError:
                raise
            except Exception as exc:
                last_error = exc
                logger.warning("Fetch attempt failed via proxy %s (%s); rotating", proxy_port(proxy), type(exc).__name__)
                continue

            self._remember_proxy(proxy)
            return response

        self._advance_after_failure(proxy_order[0])
        if last_error is not None:
            raise RuntimeError(
                f"Fetch failed via all configured proxies ({type(last_error).__name__})"
            ) from last_error
        raise RuntimeError("No fetch proxy is configured")

    def close(self) -> None:
        self._executor.shutdown(wait=False, cancel_futures=True)


requests = CurlFetchPool()
