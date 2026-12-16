import re
from urllib.parse import parse_qsl, urlencode, urlsplit, urlunsplit

TRACKING_PARAMS = {
    "fbclid",
    "gclid",
    "yclid",
    "msclkid",
    "mc_cid",
    "mc_eid",
    "igshid",
    "spm",
    "ref_src",
    "ref_url",
    "_hsenc",
    "_hsmi",
}


def _is_tracking_param(name: str) -> bool:
    lowered = name.lower()
    return lowered.startswith("utm_") or lowered in TRACKING_PARAMS


def normalize_url(url: str) -> str:
    """Canonical URL used for dedup and fetch caching.

    Drops fragments and tracking parameters, sorts query parameters, strips
    trailing slashes, lowercases the host and treats http/https as equivalent.
    """
    raw = (url or "").strip()
    if not raw:
        return ""
    try:
        parts = urlsplit(raw)
        hostname = parts.hostname
        port = parts.port
    except ValueError:
        return raw.lower().rstrip("/")
    if not parts.scheme or not parts.netloc or not hostname:
        return raw.lower().rstrip("/")

    scheme = parts.scheme.lower()
    if scheme in {"http", "https"}:
        scheme = "https"
    host = hostname.lower()
    if port and not ((parts.scheme.lower() == "https" and port == 443)
                     or (parts.scheme.lower() == "http" and port == 80)):
        host = f"{host}:{port}"

    path = re.sub(r"/{2,}", "/", parts.path or "/")
    if path != "/":
        path = path.rstrip("/")
    query_pairs = [
        (key, value)
        for key, value in parse_qsl(parts.query, keep_blank_values=True)
        if not _is_tracking_param(key)
    ]
    query = urlencode(sorted(query_pairs, key=lambda item: (item[0], item[1])))
    return urlunsplit((scheme, host, path or "/", query, ""))


def dedup_url(url: str) -> str:
    return normalize_url(url) or (url or "").strip().lower()
