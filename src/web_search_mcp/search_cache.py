import hashlib
import json
import logging
import os
import re
import shutil
import threading
import time
import tempfile
import unicodedata
from datetime import datetime, timedelta, timezone
from difflib import SequenceMatcher
from pathlib import Path

import duckdb

from .ranking import _tokens, normalize_text
from .runtime_settings import get_runtime_settings
from .url_utils import normalize_url

logger = logging.getLogger(__name__)
FUZZY_MIN_SEQUENCE = 0.68
FUZZY_MIN_JACCARD = 0.55
FUZZY_CONTAINMENT_MIN = 0.82
FUZZY_CONTAINMENT_SEQUENCE = 0.60
_LEGACY_TOKEN_PATTERN = re.compile(r"[a-z0-9]+|[\u3400-\u9fff]+", re.IGNORECASE)
_MAINTENANCE_FILE = "cache-maintenance.json"


def _legacy_tokens(text: str) -> list[str]:
    tokens: list[str] = []
    for chunk in _LEGACY_TOKEN_PATTERN.findall(unicodedata.normalize("NFKC", text).casefold()):
        if "\u3400" <= chunk[0] <= "\u9fff":
            tokens.extend([chunk] if len(chunk) == 1 else [chunk[i:i + 2] for i in range(len(chunk) - 1)])
        else:
            tokens.append(chunk)
    return tokens


_ZH_EDGE_MODIFIER = r"(?:最新的?|今天的?|今日的?|最近的?|目前的?|现在的?|当前的?|刚刚的?|实时的?)"
_EN_EDGE_MODIFIER = r"(?:latest|today(?:['’]?s)?|recent(?:ly)?|breaking|current(?:ly)?)"
_EDGE_LEADING_ZH = re.compile(rf"^{_ZH_EDGE_MODIFIER}", re.IGNORECASE)
_EDGE_TRAILING_ZH = re.compile(rf"{_ZH_EDGE_MODIFIER}$", re.IGNORECASE)
_EDGE_LEADING_EN = re.compile(rf"^{_EN_EDGE_MODIFIER}(?=$|[^a-z0-9])", re.IGNORECASE)
_EDGE_TRAILING_EN = re.compile(rf"(?:^|[^a-z0-9]){_EN_EDGE_MODIFIER}$", re.IGNORECASE)
_EDGE_PUNCTUATION = " \t\r\n,，。.!！?？:：;；、-—_|/（）()[]【】\"'“”‘’"


def _strip_edge_modifiers(text: str) -> str:
    """Strip leading/trailing recency modifiers so they share the exact cache key.

    Only edge modifiers are removed; modifiers in the middle of a query remain
    part of the topic. If a query consists solely of modifiers, the original
    text is returned so it still gets a stable key.
    """
    original = text
    current = text.strip(_EDGE_PUNCTUATION)
    while current:
        updated = current
        for pattern in (_EDGE_LEADING_ZH, _EDGE_LEADING_EN, _EDGE_TRAILING_ZH, _EDGE_TRAILING_EN):
            candidate = pattern.sub("", updated, count=1).strip(_EDGE_PUNCTUATION)
            if candidate != updated:
                updated = candidate
                if not updated:
                    break
        if updated == current:
            break
        current = updated
    return current or original


def _normalized_query(query: str) -> str:
    stripped = _strip_edge_modifiers(normalize_text(query))
    tokens = _tokens(stripped) if stripped else []
    return " ".join(tokens) if tokens else " ".join(_tokens(query))


def _canonical_key(normalized: str, filters: dict, version: int) -> str:
    canonical = json.dumps(
        {"q": normalized, **filters, "v": version},
        sort_keys=True,
        ensure_ascii=False,
        separators=(",", ":"),
    )
    return hashlib.sha256(canonical.encode()).hexdigest()


def _cache_key(query: str, filters: dict) -> tuple[str, str]:
    normalized = _normalized_query(query)
    return normalized, _canonical_key(normalized, filters, 2)


def _legacy_cache_key(query: str, filters: dict) -> str:
    normalized = " ".join(_legacy_tokens(query))
    return _canonical_key(normalized, filters, 1)


def _freshness_ttl(time_range: str | None) -> timedelta:
    key = time_range or "default"
    hours = get_runtime_settings().get("ttl_hours", {}).get(key, 720)
    return timedelta(hours=max(1, min(int(hours), 87600)))


def _maintenance_path() -> Path:
    database = Path(os.getenv("SEARCH_CACHE_DB", "/var/lib/web-search-mcp/search.duckdb"))
    return database.parent / _MAINTENANCE_FILE


def _read_maintenance() -> dict:
    fallback = {"last_cleanup_at": None, "last_cleanup_count": 0, "last_cleanup_trigger": None}
    try:
        value = json.loads(_maintenance_path().read_text(encoding="utf-8"))
        return {**fallback, **value} if isinstance(value, dict) else fallback
    except (OSError, ValueError):
        return fallback


def _record_cleanup(count: int, trigger: str) -> dict:
    value = {
        "last_cleanup_at": datetime.now(timezone.utc).isoformat(),
        "last_cleanup_count": int(count),
        "last_cleanup_trigger": trigger,
    }
    path = _maintenance_path()
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        fd, temporary = tempfile.mkstemp(prefix=".cache-maintenance.", dir=path.parent)
        try:
            with os.fdopen(fd, "w", encoding="utf-8") as file:
                json.dump(value, file, ensure_ascii=False, indent=2)
                file.flush()
                os.fsync(file.fileno())
            os.chmod(temporary, 0o600)
            os.replace(temporary, path)
        finally:
            if os.path.exists(temporary):
                os.unlink(temporary)
    except OSError as exc:
        logger.warning(
            "Could not persist cache maintenance stats",
            extra={"event_data": {"event": "cache.maintenance_write_failed", "error_type": type(exc).__name__}},
        )
    return value


def _similarity_settings() -> tuple[float, float]:
    settings = get_runtime_settings()
    try:
        jaccard = float(settings.get("fuzzy_min_jaccard", FUZZY_MIN_JACCARD))
        sequence = float(settings.get("fuzzy_min_sequence", FUZZY_MIN_SEQUENCE))
    except (TypeError, ValueError):
        jaccard, sequence = FUZZY_MIN_JACCARD, FUZZY_MIN_SEQUENCE
    return max(0.0, min(jaccard, 1.0)), max(0.0, min(sequence, 1.0))


class SearchCache:
    def __init__(self) -> None:
        self._lock = threading.RLock()
        self._connection: duckdb.DuckDBPyConnection | None = None
        self._fts_ready = False
        self._fts_retry_at = 0.0
        self._pending_fts_updates = 0
        self._backup_started = False
        self._backup_stop = threading.Event()
        self._last_log_prune = 0.0

    def _db(self) -> duckdb.DuckDBPyConnection:
        if self._connection is None:
            path = Path(os.getenv("SEARCH_CACHE_DB", "/var/lib/web-search-mcp/search.duckdb"))
            path.parent.mkdir(parents=True, exist_ok=True)
            extension_dir = path.parent / "extensions"
            extension_dir.mkdir(parents=True, exist_ok=True)
            self._connection = duckdb.connect(
                str(path), config={"extension_directory": str(extension_dir)}
            )
            self._connection.execute("""
                CREATE TABLE IF NOT EXISTS search_cache (
                    cache_key VARCHAR PRIMARY KEY,
                    filter_key VARCHAR NOT NULL,
                    query_norm VARCHAR NOT NULL,
                    query_terms VARCHAR NOT NULL,
                    payload JSON NOT NULL,
                    cached_at TIMESTAMP NOT NULL,
                    expires_at TIMESTAMP NOT NULL,
                    exact_hits BIGINT DEFAULT 0,
                    similar_hits BIGINT DEFAULT 0,
                    last_hit_at TIMESTAMP,
                    last_hit_type VARCHAR
                )
            """)
            self._connection.execute("""
                ALTER TABLE search_cache ADD COLUMN IF NOT EXISTS exact_hits BIGINT DEFAULT 0
            """)
            self._connection.execute("""
                ALTER TABLE search_cache ADD COLUMN IF NOT EXISTS similar_hits BIGINT DEFAULT 0
            """)
            self._connection.execute("""
                ALTER TABLE search_cache ADD COLUMN IF NOT EXISTS last_hit_at TIMESTAMP
            """)
            self._connection.execute("""
                ALTER TABLE search_cache ADD COLUMN IF NOT EXISTS last_hit_type VARCHAR
            """)
            self._connection.execute("""
                ALTER TABLE search_cache ADD COLUMN IF NOT EXISTS pinned BOOLEAN DEFAULT FALSE
            """)
            self._connection.execute("""
                ALTER TABLE search_cache ADD COLUMN IF NOT EXISTS expires_at_before_pin TIMESTAMP
            """)
            self._connection.execute("""
                ALTER TABLE search_cache ADD COLUMN IF NOT EXISTS ttl_seconds BIGINT
            """)
            self._connection.execute("""
                UPDATE search_cache SET ttl_seconds = date_diff('second', cached_at, expires_at)
                WHERE ttl_seconds IS NULL
            """)
            self._connection.execute("""
                CREATE TABLE IF NOT EXISTS cache_hit_events (
                    event_id BIGINT PRIMARY KEY,
                    cache_key VARCHAR NOT NULL,
                    hit_at TIMESTAMP NOT NULL,
                    hit_type VARCHAR NOT NULL,
                    similarity_score DOUBLE
                )
            """)
            self._connection.execute("""
                CREATE SEQUENCE IF NOT EXISTS cache_hit_event_seq START 1
            """)
            self._connection.execute("""
                CREATE TABLE IF NOT EXISTS cache_miss_events (
                    event_id BIGINT PRIMARY KEY,
                    day DATE NOT NULL,
                    query_hash VARCHAR NOT NULL,
                    reason VARCHAR NOT NULL,
                    dimensions VARCHAR NOT NULL,
                    created_at TIMESTAMP NOT NULL
                )
            """)
            self._connection.execute("""
                CREATE SEQUENCE IF NOT EXISTS cache_miss_event_seq START 1
            """)
            self._connection.execute("""
                CREATE TABLE IF NOT EXISTS fetch_events (
                    event_id BIGINT PRIMARY KEY,
                    url VARCHAR NOT NULL,
                    status INTEGER,
                    elapsed_ms INTEGER NOT NULL,
                    proxy_port VARCHAR,
                    error_type VARCHAR,
                    created_at TIMESTAMP NOT NULL
                )
            """)
            self._connection.execute("""
                CREATE SEQUENCE IF NOT EXISTS fetch_event_seq START 1
            """)
            self._connection.execute("""
                CREATE TABLE IF NOT EXISTS cache_daily_stats (
                    day DATE PRIMARY KEY,
                    exact_hits BIGINT DEFAULT 0,
                    similar_hits BIGINT DEFAULT 0,
                    misses BIGINT DEFAULT 0
                )
            """)
            self._connection.execute("""
                ALTER TABLE cache_daily_stats ADD COLUMN IF NOT EXISTS stale_hits BIGINT DEFAULT 0
            """)
            self._connection.execute("""
                CREATE TABLE IF NOT EXISTS engine_health_events (
                    event_id BIGINT PRIMARY KEY,
                    engine VARCHAR NOT NULL,
                    success BOOLEAN NOT NULL,
                    elapsed_ms INTEGER NOT NULL,
                    error_type VARCHAR,
                    blocked BOOLEAN DEFAULT FALSE,
                    created_at TIMESTAMP NOT NULL
                )
            """)
            self._connection.execute("""
                CREATE SEQUENCE IF NOT EXISTS engine_health_event_seq START 1
            """)
            self._connection.execute("""
                CREATE TABLE IF NOT EXISTS fetch_cache (
                    cache_key VARCHAR PRIMARY KEY,
                    url VARCHAR NOT NULL,
                    status INTEGER,
                    content_type VARCHAR,
                    title VARCHAR,
                    markdown VARCHAR NOT NULL,
                    method VARCHAR,
                    proxy VARCHAR,
                    fetched_at TIMESTAMP NOT NULL,
                    expires_at TIMESTAMP NOT NULL
                )
            """)
            self._connection.execute("""
                CREATE TABLE IF NOT EXISTS cache_value_stats (
                    id INTEGER PRIMARY KEY,
                    upstream_ms DOUBLE DEFAULT 0,
                    upstream_calls BIGINT DEFAULT 0
                )
            """)
            self._connection.execute("""
                CREATE TABLE IF NOT EXISTS service_logs (
                    log_id BIGINT PRIMARY KEY,
                    timestamp TIMESTAMP NOT NULL,
                    level VARCHAR NOT NULL,
                    logger VARCHAR,
                    message VARCHAR,
                    event VARCHAR,
                    payload JSON NOT NULL
                )
            """)
            self._connection.execute("""
                CREATE SEQUENCE IF NOT EXISTS service_log_seq START 1
            """)
            self._connection.execute("""
                CREATE TABLE IF NOT EXISTS log_imports (
                    source VARCHAR PRIMARY KEY,
                    size_bytes BIGINT NOT NULL,
                    imported_rows BIGINT NOT NULL,
                    imported_at TIMESTAMP NOT NULL
                )
            """)
            self._connection.execute(
                "CREATE INDEX IF NOT EXISTS search_cache_expiry ON search_cache(expires_at)"
            )
            self._start_backup_thread()
        return self._connection

    def _fts(self, connection: duckdb.DuckDBPyConnection) -> bool:
        if self._fts_ready:
            return True
        if time.monotonic() < self._fts_retry_at:
            return False
        try:
            connection.execute("INSTALL fts")
            connection.execute("LOAD fts")
            exists = connection.execute("""
                SELECT 1 FROM information_schema.schemata
                WHERE schema_name = 'fts_main_search_cache'
            """).fetchone()
            if not exists:
                self._rebuild_fts(connection)
            self._fts_ready = True
        except Exception as exc:
            # Exact caching remains available if the optional fuzzy index cannot load.
            self._fts_retry_at = time.monotonic() + 300
            logger.warning(
                "DuckDB FTS unavailable",
                extra={"event_data": {"event": "cache.fts_unavailable", "error_type": type(exc).__name__}},
            )
        return self._fts_ready

    @staticmethod
    def _record_lookup(
        connection: duckdb.DuckDBPyConnection,
        now: datetime,
        status: str,
        cache_key: str | None = None,
        similarity_score: float | None = None,
    ) -> None:
        column = {"exact": "exact_hits", "similar": "similar_hits", "stale": "stale_hits", "miss": "misses"}[status]
        connection.execute(f"""
            INSERT INTO cache_daily_stats (day, {column}) VALUES (?, 1)
            ON CONFLICT (day) DO UPDATE SET
                {column} = cache_daily_stats.{column} + 1
        """, [now.date()])
        if cache_key:
            connection.execute("""
                INSERT INTO cache_hit_events
                VALUES (nextval('cache_hit_event_seq'), ?, ?, ?, ?)
            """, [cache_key, now, status, similarity_score])

    @staticmethod
    def _record_miss(
        connection: duckdb.DuckDBPyConnection,
        now: datetime,
        normalized_query: str,
        filter_key: str,
        query_filters: dict,
    ) -> None:
        prior = connection.execute("""
            SELECT filter_key FROM search_cache
            WHERE query_norm = ? AND expires_at > ?
            ORDER BY cached_at DESC LIMIT 1
        """, [normalized_query, now]).fetchone()
        reason = "new_query"
        dimensions: list[str] = []
        if prior:
            old_filters = json.loads(prior[0])
            dimensions = sorted(
                key for key in set(old_filters) | set(query_filters)
                if old_filters.get(key) != query_filters.get(key)
            )
            reason = "filter_mismatch" if dimensions else "query_variant"
            if not dimensions:
                dimensions = ["query"]
        else:
            candidate = connection.execute("""
                SELECT query_norm, filter_key FROM search_cache
                WHERE expires_at > ?
                ORDER BY cached_at DESC LIMIT 200
            """, [now]).fetchall()
            query_tokens = set(_tokens(normalized_query))
            best_overlap, best_filter_key = 0.0, None
            for candidate_query, candidate_filter_key in candidate:
                candidate_tokens = set(_tokens(candidate_query))
                overlap = len(query_tokens & candidate_tokens) / max(len(query_tokens | candidate_tokens), 1)
                if overlap > best_overlap:
                    best_overlap, best_filter_key = overlap, candidate_filter_key
            if best_overlap >= 0.25:
                reason = "query_variant"
                dimensions = ["query"]
                if best_filter_key:
                    old_filters = json.loads(best_filter_key)
                    dimensions.extend(key for key in set(old_filters) | set(query_filters)
                                      if old_filters.get(key) != query_filters.get(key))
        connection.execute("""
            INSERT INTO cache_miss_events
            VALUES (nextval('cache_miss_event_seq'), ?, ?, ?, ?, ?)
        """, [now.date(), hashlib.sha256(normalized_query.encode()).hexdigest()[:16], reason,
              json.dumps(dimensions, ensure_ascii=False), now])

    def record_fetch(
        self, url: str, status: int | None, elapsed_ms: int,
        proxy_port: str | None, error_type: str | None,
    ) -> None:
        with self._lock:
            self._db().execute("""
                INSERT INTO fetch_events
                VALUES (nextval('fetch_event_seq'), ?, ?, ?, ?, ?, ?)
            """, [url, status, elapsed_ms, proxy_port, error_type,
                  datetime.now(timezone.utc).replace(tzinfo=None)])

    def list_fetches(self, query: str = "", status: str = "all", limit: int = 50, offset: int = 0) -> dict:
        clauses = []
        params: list = []
        if query.strip():
            clauses.append("url ILIKE ?")
            params.append(f"%{query.strip()[:120]}%")
        if status == "failed":
            clauses.append("(error_type IS NOT NULL OR status >= 400)")
        elif status == "success":
            clauses.append("error_type IS NULL AND status < 400")
        where = f"WHERE {' AND '.join(clauses)}" if clauses else ""
        with self._lock:
            connection = self._db()
            total = connection.execute(f"SELECT count(*) FROM fetch_events {where}", params).fetchone()[0]
            rows = connection.execute(f"""
                SELECT url, status, elapsed_ms, proxy_port, error_type, created_at
                FROM fetch_events {where} ORDER BY created_at DESC LIMIT ? OFFSET ?
            """, [*params, max(1, min(limit, 100)), max(0, offset)]).fetchall()
        return {"total": total, "items": [
            {"url": url, "status": code, "elapsed_ms": elapsed, "proxy_port": proxy,
             "error_type": error, "created_at": created.replace(tzinfo=timezone.utc).isoformat()}
            for url, code, elapsed, proxy, error, created in rows
        ]}

    @staticmethod
    def _rebuild_fts(connection: duckdb.DuckDBPyConnection) -> None:
        connection.execute("""
            PRAGMA create_fts_index(
                'search_cache', 'cache_key', 'query_terms',
                stemmer = 'none', stopwords = 'none', overwrite = 1
            )
        """)

    @staticmethod
    def _terms(text: str) -> str:
        # Base-26 encodes UTF-8 terms as lowercase ASCII for DuckDB's default FTS tokenizer.
        encoded = []
        for token in _tokens(text):
            number = int.from_bytes(token.encode("utf-8"), "big")
            chars = ""
            while number:
                number, remainder = divmod(number, 26)
                chars = chr(97 + remainder) + chars
            encoded.append("x" + (chars or "a"))
        return " ".join(encoded)

    def lookup(self, query: str, filters: dict) -> tuple[dict | None, str]:
        normalized, key = _cache_key(query, filters)
        legacy_key = _legacy_cache_key(query, filters)
        filter_key = json.dumps(
            filters, sort_keys=True, ensure_ascii=False, separators=(",", ":")
        )
        grace_hours = max(0.0, float(get_runtime_settings().get("stale_grace_hours", 168)))
        now = datetime.now(timezone.utc).replace(tzinfo=None)
        with self._lock:
            connection = self._db()
            # Keep expired rows for a grace window so stale-while-error can reuse them.
            cutoff = now - timedelta(hours=grace_hours)
            expired = connection.execute(
                "DELETE FROM search_cache WHERE expires_at <= ? AND pinned = FALSE RETURNING cache_key",
                [cutoff],
            ).fetchall()
            if expired:
                connection.executemany("DELETE FROM cache_hit_events WHERE cache_key = ?", expired)
                _record_cleanup(len(expired), "auto")
            if expired and self._fts(connection):
                self._rebuild_fts(connection)
                self._pending_fts_updates = 0
            exact = connection.execute(
                "SELECT cache_key, payload FROM search_cache WHERE cache_key IN (?, ?) AND expires_at > ?",
                [key, legacy_key, now],
            ).fetchall()
            if exact:
                found_key, payload = exact[0]
                connection.execute("""
                    UPDATE search_cache SET exact_hits = exact_hits + 1,
                        last_hit_at = ?, last_hit_type = 'exact' WHERE cache_key = ?
                """, [now, found_key])
                self._record_lookup(connection, now, "exact", found_key)
                return json.loads(payload), "exact"

            tokens = _tokens(normalized)
            if len(set(tokens)) < 2 or not self._fts(connection):
                self._record_lookup(connection, now, "miss")
                return None, "miss"
            min_jaccard, min_sequence = _similarity_settings()
            encoded_query = self._terms(normalized)
            candidates = connection.execute("""
                SELECT cache_key, query_norm, payload, score
                FROM (
                    SELECT cache_key, query_norm, payload,
                           fts_main_search_cache.match_bm25(
                               cache_key, ?, fields := 'query_terms'
                           ) AS score
                    FROM search_cache
                    WHERE filter_key = ? AND expires_at > ?
                ) matches
                WHERE score IS NOT NULL
                ORDER BY score DESC
                LIMIT 20
            """, [encoded_query, filter_key, now]).fetchall()
            query_set = set(tokens)
            best: tuple[float, float, float, float] | None = None
            for cache_key, candidate_query, payload, _ in candidates:
                candidate_tokens = _tokens(candidate_query)
                candidate_set = set(candidate_tokens)
                overlap = len(query_set & candidate_set)
                if overlap == 0:
                    continue
                jaccard = overlap / max(len(query_set | candidate_set), 1)
                containment = overlap / max(min(len(query_set), len(candidate_set)), 1)
                sequence = SequenceMatcher(None, tokens, candidate_tokens).ratio()
                if best is None or (jaccard + sequence) > (best[0] + best[1]):
                    best = (jaccard, sequence, containment, overlap)
                accepted = (
                    (jaccard >= min_jaccard and sequence >= min_sequence)
                    or (
                        containment >= FUZZY_CONTAINMENT_MIN
                        and sequence >= FUZZY_CONTAINMENT_SEQUENCE
                        and overlap >= 2
                    )
                )
                if accepted:
                    similarity_score = round((jaccard + sequence) / 2, 4)
                    connection.execute("""
                        UPDATE search_cache SET similar_hits = similar_hits + 1,
                            last_hit_at = ?, last_hit_type = 'similar' WHERE cache_key = ?
                    """, [now, cache_key])
                    self._record_lookup(connection, now, "similar", cache_key, similarity_score)
                    return json.loads(payload), "similar"
            if best is not None:
                logger.info(
                    "cache similarity near miss",
                    extra={"event_data": {
                        "event": "cache.similarity_evaluated",
                        "accepted": False,
                        "best_jaccard": round(best[0], 4),
                        "best_sequence": round(best[1], 4),
                        "best_containment": round(best[2], 4),
                        "threshold_jaccard": min_jaccard,
                        "threshold_sequence": min_sequence,
                    }},
                )
            self._record_lookup(connection, now, "miss")
            self._record_miss(connection, now, normalized, filter_key, filters)
        return None, "miss"

    def lookup_stale(self, query: str, filters: dict) -> tuple[dict | None, str]:
        """Return an expired-but-retained payload for stale-while-error fallback."""
        grace_hours = float(get_runtime_settings().get("stale_grace_hours", 168))
        if grace_hours <= 0:
            return None, "miss"
        normalized, key = _cache_key(query, filters)
        legacy_key = _legacy_cache_key(query, filters)
        filter_key = json.dumps(
            filters, sort_keys=True, ensure_ascii=False, separators=(",", ":")
        )
        now = datetime.now(timezone.utc).replace(tzinfo=None)
        cutoff = now - timedelta(hours=grace_hours)
        with self._lock:
            connection = self._db()
            row = connection.execute("""
                SELECT cache_key, payload FROM search_cache
                WHERE cache_key IN (?, ?) AND filter_key = ?
                  AND expires_at > ? AND expires_at <= ?
                ORDER BY expires_at DESC LIMIT 1
            """, [key, legacy_key, filter_key, cutoff, now]).fetchone()
            if not row:
                return None, "miss"
            cache_key, payload = row
            connection.execute("""
                UPDATE search_cache SET last_hit_at = ?, last_hit_type = 'stale' WHERE cache_key = ?
            """, [now, cache_key])
            self._record_lookup(connection, now, "stale", cache_key)
            return json.loads(payload), "stale"

    def store(
        self, query: str, filters: dict, payload: dict, time_range: str | None
    ) -> None:
        normalized, key = _cache_key(query, filters)
        filter_key = json.dumps(
            filters, sort_keys=True, ensure_ascii=False, separators=(",", ":")
        )
        cached_at = datetime.now(timezone.utc).replace(tzinfo=None)
        ttl = _freshness_ttl(time_range)
        expires_at = cached_at + ttl
        with self._lock:
            connection = self._db()
            self._fts(connection)
            connection.execute("""
                INSERT INTO search_cache
                (cache_key, filter_key, query_norm, query_terms, payload, cached_at, expires_at,
                 ttl_seconds, pinned, expires_at_before_pin)
                VALUES (?, ?, ?, ?, ?, ?, ?, ?, FALSE, NULL)
                ON CONFLICT (cache_key) DO UPDATE SET
                    filter_key = excluded.filter_key,
                    query_norm = excluded.query_norm,
                    query_terms = excluded.query_terms,
                    payload = excluded.payload,
                    cached_at = excluded.cached_at,
                    expires_at = CASE WHEN search_cache.pinned THEN search_cache.expires_at ELSE excluded.expires_at END,
                    ttl_seconds = CASE WHEN search_cache.pinned THEN search_cache.ttl_seconds ELSE excluded.ttl_seconds END
            """, [
                key, filter_key, normalized, self._terms(normalized),
                json.dumps(payload, ensure_ascii=False), cached_at, expires_at, int(ttl.total_seconds()),
            ])
            if self._fts_ready:
                # DuckDB FTS is not maintained incrementally; rebuild so the new
                # entry is immediately available to fuzzy cache lookup.
                self._rebuild_fts(connection)
                self._pending_fts_updates = 0
            upstream_ms = self._upstream_ms_from_payload(payload)
            if upstream_ms is not None:
                connection.execute("""
                    INSERT INTO cache_value_stats (id, upstream_ms, upstream_calls)
                    VALUES (1, ?, 1)
                    ON CONFLICT (id) DO UPDATE SET
                        upstream_ms = cache_value_stats.upstream_ms + excluded.upstream_ms,
                        upstream_calls = cache_value_stats.upstream_calls + 1
                """, [upstream_ms])

    @staticmethod
    def _upstream_ms_from_payload(payload: dict) -> float | None:
        timings = payload.get("timings") if isinstance(payload, dict) else None
        if not isinstance(timings, dict):
            return None
        for key in ("total_ms", "searxng_ms"):
            value = timings.get(key)
            if isinstance(value, (int, float)) and value >= 0:
                return float(value)
        return None

    def list_entries(
        self, query: str = "", limit: int = 10, offset: int = 0, status: str = "all",
        category: str = "", engine: str = "", language: str = "",
        time_range: str = "", hit_type: str = "", sort: str = "recent",
    ) -> dict:
        now = datetime.now(timezone.utc).replace(tzinfo=None)
        limit = max(1, min(limit, 100))
        offset = max(0, offset)
        with self._lock:
            connection = self._db()
            total, fresh, expired, exact_hits, similar_hits = connection.execute("""
                SELECT count(*), count(*) FILTER (WHERE expires_at > ?),
                       count(*) FILTER (WHERE expires_at <= ?),
                       coalesce(sum(exact_hits), 0), coalesce(sum(similar_hits), 0)
                FROM search_cache
            """, [now, now]).fetchone()
            daily_rows = connection.execute("""
                SELECT CAST(day AS VARCHAR), exact_hits, similar_hits, misses, stale_hits
                FROM cache_daily_stats WHERE day >= ? ORDER BY day
            """, [now.date() - timedelta(days=13)]).fetchall()
            expiring_24h_count = connection.execute("""
                SELECT count(*) FROM search_cache
                WHERE pinned = FALSE AND expires_at > ? AND expires_at <= ?
            """, [now, now + timedelta(hours=24)]).fetchone()[0]
            ttl_bucket_counts = connection.execute("""
                SELECT
                    count(*) FILTER (WHERE pinned = FALSE AND expires_at > ? AND expires_at <= ?),
                    count(*) FILTER (WHERE pinned = FALSE AND expires_at > ? AND expires_at <= ?),
                    count(*) FILTER (WHERE pinned = FALSE AND expires_at > ? AND expires_at <= ?),
                    count(*) FILTER (WHERE pinned = TRUE OR expires_at > ?)
                FROM search_cache WHERE expires_at > ?
            """, [
                now, now + timedelta(hours=24),
                now + timedelta(hours=24), now + timedelta(days=7),
                now + timedelta(days=7), now + timedelta(days=30),
                now + timedelta(days=30), now,
            ]).fetchone()
            value_row = connection.execute("""
                SELECT upstream_ms, upstream_calls FROM cache_value_stats WHERE id = 1
            """).fetchone()
            hot_rows = connection.execute("""
                SELECT cache_key, payload, exact_hits, similar_hits
                FROM search_cache
                WHERE exact_hits + similar_hits > 0
                ORDER BY exact_hits + similar_hits DESC, cached_at DESC
                LIMIT 6
            """).fetchall()
            expiring_rows = connection.execute("""
                SELECT cache_key, payload, expires_at
                FROM search_cache
                WHERE pinned = FALSE AND expires_at > ? AND expires_at <= ?
                ORDER BY expires_at ASC LIMIT 5
            """, [now, now + timedelta(hours=24)]).fetchall()
            miss_rows = connection.execute("""
                SELECT reason, count(*) AS amount FROM cache_miss_events
                WHERE created_at >= ? GROUP BY reason ORDER BY amount DESC
            """, [now - timedelta(days=14)]).fetchall()
            miss_dimension_rows = connection.execute("""
                SELECT dimensions FROM cache_miss_events WHERE created_at >= ?
            """, [now - timedelta(days=14)]).fetchall()
            db_path = Path(os.getenv("SEARCH_CACHE_DB", "/var/lib/web-search-mcp/search.duckdb"))
            conditions = []
            params: list = []
            if query.strip():
                conditions.append("(query_norm ILIKE ? OR CAST(payload AS VARCHAR) ILIKE ?)")
                pattern = f"%{query.strip()[:100]}%"
                params.extend([pattern, pattern])
            if status == "fresh":
                conditions.append("expires_at > ?")
                params.append(now)
            elif status == "expired":
                conditions.append("expires_at <= ?")
                params.append(now)
            elif status == "hit":
                conditions.append("exact_hits + similar_hits > 0")
            elif status == "pinned":
                conditions.append("pinned = TRUE")
            if category:
                conditions.append("filter_key LIKE ?")
                params.append(f'%"category":"{category[:40]}"%')
            if engine:
                conditions.append("filter_key LIKE ?")
                params.append(f'%"engines":[%{engine[:80]}%]%')
            if language:
                conditions.append("filter_key LIKE ?")
                params.append(f'%"language":"{language[:24]}"%')
            if time_range:
                conditions.append("filter_key LIKE ?")
                params.append(f'%"time_range":"{time_range[:16]}"%')
            if hit_type == "exact":
                conditions.append("exact_hits > 0")
            elif hit_type == "similar":
                conditions.append("similar_hits > 0")
            elif hit_type == "miss":
                conditions.append("exact_hits + similar_hits = 0")
            where = f"WHERE {' AND '.join(conditions)}" if conditions else ""
            filtered_total = connection.execute(
                f"SELECT count(*) FROM search_cache {where}", params
            ).fetchone()[0]
            sort_sql = {
                "hits": "exact_hits + similar_hits DESC, cached_at DESC",
                "expiring": "pinned ASC, expires_at ASC",
                "recent": "cached_at DESC",
            }.get(sort, "cached_at DESC")
            rows = connection.execute(f"""
                SELECT cache_key, payload, filter_key, cached_at, expires_at,
                       exact_hits, similar_hits, last_hit_at, last_hit_type, pinned
                FROM search_cache {where}
                ORDER BY {sort_sql}
                LIMIT ? OFFSET ?
            """, [*params, limit, offset]).fetchall()
        entries = []
        for cache_key, payload, filter_key, cached_at, expires_at, exact_count, similar_count, last_hit_at, last_hit_type, pinned in rows:
            data = json.loads(payload)
            filters = json.loads(filter_key)
            entries.append({
                "cache_key": cache_key,
                "query": data.get("query", ""),
                "category": filters.get("category", "general"),
                "engines": filters.get("engines", []),
                "language": filters.get("language"),
                "time_range": filters.get("time_range"),
                "page": filters.get("pageno", 1),
                "safesearch": filters.get("safesearch", 0),
                "result_count": len(data.get("results", [])),
                "results": [
                    {"title": item.get("title", ""), "url": item.get("url", ""),
                     "snippet": item.get("snippet", "")}
                    for item in data.get("results", [])[:5]
                ],
                "cached_at": cached_at.replace(tzinfo=timezone.utc).isoformat(),
                "expires_at": expires_at.replace(tzinfo=timezone.utc).isoformat(),
                "expired": expires_at <= now,
                "pinned": pinned,
                "exact_hits": exact_count or 0,
                "similar_hits": similar_count or 0,
                "last_hit_at": last_hit_at.replace(tzinfo=timezone.utc).isoformat() if last_hit_at else None,
                "last_hit_type": last_hit_type,
            })
        daily_by_date = {
            day: {"exact": exact, "similar": similar, "misses": misses, "stale": stale}
            for day, exact, similar, misses, stale in daily_rows
        }
        daily = [
            {"day": (now.date() - timedelta(days=days_ago)).isoformat(),
             **daily_by_date.get((now.date() - timedelta(days=days_ago)).isoformat(),
                                 {"exact": 0, "similar": 0, "misses": 0, "stale": 0})}
            for days_ago in range(13, -1, -1)
        ]
        exact_hits = int(exact_hits or 0)
        similar_hits = int(similar_hits or 0)
        total_lookups = sum(item["exact"] + item["similar"] + item["misses"] for item in daily)
        stale_hits_14d = sum(item["stale"] for item in daily)
        total_hits = exact_hits + similar_hits
        maintenance = _read_maintenance()
        upstream_ms, upstream_calls = value_row if value_row else (0, 0)
        upstream_calls = int(upstream_calls or 0)
        avg_upstream_ms = round(float(upstream_ms or 0) / upstream_calls, 1) if upstream_calls else 0
        saved_requests = exact_hits + similar_hits
        h24, d7, d30, longer = [int(value or 0) for value in ttl_bucket_counts]
        ttl_buckets = [
            {"key": "24h", "label": "≤ 24 小时", "count": h24},
            {"key": "7d", "label": "1–7 天", "count": d7},
            {"key": "30d", "label": "7–30 天", "count": d30},
            {"key": "long", "label": "> 30 天 / 固定", "count": longer},
        ]
        cleanup_grace_hours = max(0.0, float(get_runtime_settings().get("stale_grace_hours", 168)))
        hot_hits = []
        for cache_key, payload, exact_count, similar_count in hot_rows:
            data = json.loads(payload)
            hot_hits.append({
                "cache_key": cache_key,
                "query": data.get("query", ""),
                "exact_hits": exact_count or 0,
                "similar_hits": similar_count or 0,
                "total_hits": (exact_count or 0) + (similar_count or 0),
                "result_count": len(data.get("results", [])),
            })
        expiring_soon = []
        for cache_key, payload, expires_at in expiring_rows:
            data = json.loads(payload)
            expiring_soon.append({"cache_key": cache_key, "query": data.get("query", ""),
                                  "expires_at": expires_at.replace(tzinfo=timezone.utc).isoformat()})
        miss_dimensions: dict[str, int] = {}
        for (encoded_dimensions,) in miss_dimension_rows:
            for dimension in json.loads(encoded_dimensions or "[]"):
                miss_dimensions[dimension] = miss_dimensions.get(dimension, 0) + 1
        return {
            "entries": entries,
            "total": total,
            "matched": filtered_total,
            "fresh": fresh,
            "expired": expired,
            "exact_hits": exact_hits,
            "similar_hits": similar_hits,
            "total_hits": total_hits,
            "total_lookups_14d": total_lookups,
            "hit_rate_14d": round(
                100 * sum(item["exact"] + item["similar"] for item in daily) / total_lookups,
                1,
            ) if total_lookups else 0,
            "daily": daily,
            "hot_hits": hot_hits,
            "expiring_soon": expiring_soon,
            "miss_reasons": [{"reason": reason, "count": amount} for reason, amount in miss_rows],
            "miss_dimensions": [{"dimension": key, "count": value}
                                for key, value in sorted(miss_dimensions.items(), key=lambda item: item[1], reverse=True)],
            "database_bytes": db_path.stat().st_size if db_path.exists() else 0,
            "ttl_buckets": ttl_buckets,
            "expiring_24h_count": int(expiring_24h_count or 0),
            "last_cleanup_at": maintenance.get("last_cleanup_at"),
            "last_cleanup_count": int(maintenance.get("last_cleanup_count") or 0),
            "last_cleanup_trigger": maintenance.get("last_cleanup_trigger"),
            "cleanup_grace_hours": cleanup_grace_hours,
            "saved_requests": saved_requests,
            "avg_upstream_ms": avg_upstream_ms,
            "upstream_calls_sampled": upstream_calls,
            "estimated_saved_ms": round(avg_upstream_ms * saved_requests) if upstream_calls else 0,
            "stale_hits_14d": stale_hits_14d,
            "proxy_health": self.proxy_health(),
            "limit": limit,
            "offset": offset,
        }

    def get_entry(self, cache_key: str) -> dict | None:
        now = datetime.now(timezone.utc).replace(tzinfo=None)
        with self._lock:
            row = self._db().execute("""
                SELECT payload, filter_key, cached_at, expires_at,
                       exact_hits, similar_hits, last_hit_at, last_hit_type, pinned, ttl_seconds
                FROM search_cache WHERE cache_key = ?
            """, [cache_key]).fetchone()
            history = self._db().execute("""
                SELECT hit_at, hit_type, similarity_score FROM cache_hit_events
                WHERE cache_key = ? ORDER BY hit_at DESC LIMIT 50
            """, [cache_key]).fetchall()
        if not row:
            return None
        payload, filter_key, cached_at, expires_at, exact_count, similar_count, last_hit_at, last_hit_type, pinned, ttl_seconds = row
        data = json.loads(payload)
        return {
            "cache_key": cache_key,
            "query": data.get("query", ""),
            "filters": json.loads(filter_key),
            "cached_at": cached_at.replace(tzinfo=timezone.utc).isoformat(),
            "expires_at": expires_at.replace(tzinfo=timezone.utc).isoformat(),
            "expired": expires_at <= now,
            "pinned": pinned,
            "ttl_remaining_seconds": None if pinned else max(0, int((expires_at - now).total_seconds())),
            "ttl_seconds": ttl_seconds,
            "exact_hits": exact_count or 0,
            "similar_hits": similar_count or 0,
            "last_hit_at": last_hit_at.replace(tzinfo=timezone.utc).isoformat() if last_hit_at else None,
            "last_hit_type": last_hit_type,
            "hit_history": [{"at": at.replace(tzinfo=timezone.utc).isoformat(),
                              "type": kind, "similarity_score": score}
                             for at, kind, score in history],
            "results": data.get("results", []),
        }

    def delete_entries(self, cache_keys: list[str]) -> int:
        keys = list(dict.fromkeys(item for item in cache_keys if isinstance(item, str)))
        if not keys:
            return 0
        with self._lock:
            connection = self._db()
            rows = connection.execute(
                "DELETE FROM search_cache WHERE cache_key IN (SELECT UNNEST(?)) RETURNING cache_key",
                [keys],
            ).fetchall()
            if rows:
                connection.executemany("DELETE FROM cache_hit_events WHERE cache_key = ?", rows)
                self._rebuild_if_ready(connection)
            return len(rows)

    def clear_expired(self) -> int:
        now = datetime.now(timezone.utc).replace(tzinfo=None)
        with self._lock:
            connection = self._db()
            keys = connection.execute(
                "DELETE FROM search_cache WHERE expires_at <= ? AND pinned = FALSE RETURNING cache_key", [now]
            ).fetchall()
            if keys:
                connection.executemany("DELETE FROM cache_hit_events WHERE cache_key = ?", keys)
                self._rebuild_if_ready(connection)
            _record_cleanup(len(keys), "manual")
            return len(keys)

    def clear_all(self) -> int:
        with self._lock:
            connection = self._db()
            count = connection.execute("SELECT count(*) FROM search_cache").fetchone()[0]
            connection.execute("DELETE FROM search_cache")
            connection.execute("DELETE FROM cache_hit_events")
            self._rebuild_if_ready(connection)
            return int(count)

    def set_pinned(self, cache_key: str, pinned: bool) -> bool:
        now = datetime.now(timezone.utc).replace(tzinfo=None)
        with self._lock:
            connection = self._db()
            if pinned:
                result = connection.execute("""
                    UPDATE search_cache SET pinned = TRUE, expires_at_before_pin = expires_at,
                        expires_at = TIMESTAMP '9999-12-31 23:59:59'
                    WHERE cache_key = ? AND pinned = FALSE RETURNING cache_key
                """, [cache_key]).fetchone()
            else:
                result = connection.execute("""
                    UPDATE search_cache SET pinned = FALSE,
                        expires_at = coalesce(expires_at_before_pin, ? + ttl_seconds * INTERVAL '1 second'),
                        expires_at_before_pin = NULL
                    WHERE cache_key = ? AND pinned = TRUE RETURNING cache_key
                """, [now, cache_key]).fetchone()
            return result is not None

    def set_ttl(self, cache_key: str, ttl_seconds: int) -> bool:
        ttl_seconds = max(3600, min(int(ttl_seconds), 31536000))
        now = datetime.now(timezone.utc).replace(tzinfo=None)
        with self._lock:
            row = self._db().execute("""
                UPDATE search_cache SET pinned = FALSE, expires_at_before_pin = NULL,
                    ttl_seconds = ?, expires_at = ? + ? * INTERVAL '1 second'
                WHERE cache_key = ? RETURNING cache_key
            """, [ttl_seconds, now, ttl_seconds, cache_key]).fetchone()
            return row is not None

    def _rebuild_if_ready(self, connection: duckdb.DuckDBPyConnection) -> None:
        if self._fts_ready:
            self._rebuild_fts(connection)
            self._pending_fts_updates = 0

    def record_engine_health(self, events: list[dict]) -> None:
        rows = []
        now = datetime.now(timezone.utc).replace(tzinfo=None)
        for event in events or []:
            engine = str(event.get("engine") or "").strip()[:120]
            if not engine:
                continue
            error_type = str(event.get("error_type") or "").strip()[:120] or None
            rows.append((
                engine,
                bool(event.get("success")),
                max(0, int(event.get("elapsed_ms") or 0)),
                error_type,
                bool(event.get("blocked")),
                now,
            ))
        if not rows:
            return
        with self._lock:
            self._db().executemany("""
                INSERT INTO engine_health_events
                VALUES (nextval('engine_health_event_seq'), ?, ?, ?, ?, ?, ?)
            """, rows)

    def engine_health(self, days: int = 14, limit: int = 200) -> list[dict]:
        since = datetime.now(timezone.utc).replace(tzinfo=None) - timedelta(days=max(1, days))
        with self._lock:
            connection = self._db()
            rows = connection.execute("""
                SELECT engine, count(*) AS calls,
                       sum(CASE WHEN success THEN 1 ELSE 0 END) AS successes,
                       sum(CASE WHEN NOT success THEN 1 ELSE 0 END) AS failures,
                       sum(CASE WHEN blocked THEN 1 ELSE 0 END) AS blocked,
                       avg(CASE WHEN success THEN elapsed_ms END) AS avg_ms,
                       max(created_at) AS last_seen
                FROM engine_health_events WHERE created_at >= ?
                GROUP BY engine
                ORDER BY failures DESC, calls DESC, engine
                LIMIT ?
            """, [since, max(1, min(limit, 500))]).fetchall()
            errors = connection.execute("""
                SELECT engine, arg_max(error_type, event_id)
                FROM engine_health_events
                WHERE created_at >= ? AND NOT success AND error_type IS NOT NULL
                GROUP BY engine
            """, [since]).fetchall()
        error_by_engine = {engine: error for engine, error in errors}
        output = []
        for engine, calls, successes, failures, blocked, avg_ms, last_seen in rows:
            calls = int(calls or 0)
            successes = int(successes or 0)
            failures = int(failures or 0)
            blocked = int(blocked or 0)
            output.append({
                "engine": engine,
                "calls": calls,
                "successes": successes,
                "failures": failures,
                "blocked": blocked,
                "success_rate": round(100 * successes / calls, 1) if calls else 0,
                "avg_ms": round(float(avg_ms or 0)),
                "last_error": error_by_engine.get(engine),
                "last_seen": last_seen.replace(tzinfo=timezone.utc).isoformat() if last_seen else None,
            })
        return output

    def proxy_health(self, days: int = 14, limit: int = 20) -> list[dict]:
        since = datetime.now(timezone.utc).replace(tzinfo=None) - timedelta(days=max(1, days))
        with self._lock:
            connection = self._db()
            rows = connection.execute("""
                SELECT coalesce(proxy_port, 'direct') AS proxy, count(*) AS calls,
                       sum(CASE WHEN status IS NOT NULL AND status < 400 AND error_type IS NULL THEN 1 ELSE 0 END) AS successes,
                       sum(CASE WHEN status IS NULL OR status >= 400 OR error_type IS NOT NULL THEN 1 ELSE 0 END) AS failures,
                       avg(elapsed_ms) AS avg_ms,
                       max(created_at) AS last_seen
                FROM fetch_events WHERE created_at >= ?
                GROUP BY 1
                ORDER BY failures DESC, calls DESC, proxy
                LIMIT ?
            """, [since, max(1, min(limit, 100))]).fetchall()
            errors = connection.execute("""
                SELECT coalesce(proxy_port, 'direct'), arg_max(error_type, event_id)
                FROM fetch_events
                WHERE created_at >= ? AND error_type IS NOT NULL
                GROUP BY 1
            """, [since]).fetchall()
        error_by_proxy = {proxy: error for proxy, error in errors}
        output = []
        for proxy, calls, successes, failures, avg_ms, last_seen in rows:
            proxy = str(proxy)
            calls = int(calls or 0)
            successes = int(successes or 0)
            failures = int(failures or 0)
            output.append({
                "proxy": proxy,
                "kind": "direct" if proxy == "direct" else "proxy",
                "calls": calls,
                "successes": successes,
                "failures": failures,
                "success_rate": round(100 * successes / calls, 1) if calls else 0,
                "avg_ms": round(float(avg_ms or 0)),
                "last_error": error_by_proxy.get(proxy),
                "last_seen": last_seen.replace(tzinfo=timezone.utc).isoformat() if last_seen else None,
            })
        return output

    def get_fetch_cache(self, url: str) -> dict | None:
        key = normalize_url(url)
        if not key:
            return None
        now = datetime.now(timezone.utc).replace(tzinfo=None)
        try:
            with self._lock:
                row = self._db().execute("""
                    SELECT url, status, content_type, title, markdown, method, proxy,
                           fetched_at, expires_at
                    FROM fetch_cache WHERE cache_key = ? AND expires_at > ?
                """, [key, now]).fetchone()
        except Exception as exc:
            logger.warning(
                "Fetch cache lookup failed",
                extra={"event_data": {"event": "fetch_cache.lookup_failed", "error_type": type(exc).__name__}},
            )
            return None
        if not row:
            return None
        url_value, status, content_type, title, markdown, method, proxy, fetched_at, expires_at = row
        return {
            "url": url_value,
            "status": status,
            "content_type": content_type,
            "title": title or "",
            "markdown": markdown or "",
            "method": method or "cache",
            "proxy": proxy,
            "fetched_at": fetched_at.replace(tzinfo=timezone.utc).isoformat() if fetched_at else None,
            "expires_at": expires_at.replace(tzinfo=timezone.utc).isoformat() if expires_at else None,
        }

    def store_fetch_cache(self, url: str, page: dict) -> bool:
        try:
            hours = float(get_runtime_settings().get("fetch_cache_hours", 24))
        except (TypeError, ValueError):
            hours = 24.0
        if hours <= 0:
            return False
        key = normalize_url(url)
        if not key or not page.get("markdown"):
            return False
        now = datetime.now(timezone.utc).replace(tzinfo=None)
        expires_at = now + timedelta(hours=hours)
        try:
            with self._lock:
                self._db().execute("""
                    INSERT INTO fetch_cache
                    (cache_key, url, status, content_type, title, markdown, method, proxy, fetched_at, expires_at)
                    VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                    ON CONFLICT (cache_key) DO UPDATE SET
                        url = excluded.url,
                        status = excluded.status,
                        content_type = excluded.content_type,
                        title = excluded.title,
                        markdown = excluded.markdown,
                        method = excluded.method,
                        proxy = excluded.proxy,
                        fetched_at = excluded.fetched_at,
                        expires_at = excluded.expires_at
                """, [
                    key, str(page.get("url") or url), page.get("status"),
                    page.get("content_type"), page.get("title"), page.get("markdown"),
                    page.get("method"), page.get("proxy"), now, expires_at,
                ])
            return True
        except Exception as exc:
            logger.warning(
                "Fetch cache store failed",
                extra={"event_data": {"event": "fetch_cache.store_failed", "error_type": type(exc).__name__}},
            )
            return False

    def health_check(self) -> bool:
        try:
            with self._lock:
                return self._db().execute("SELECT 1").fetchone()[0] == 1
        except Exception:
            return False

    @staticmethod
    def _log_timestamp(value: object, fallback: datetime) -> datetime:
        if isinstance(value, str) and value.strip():
            text = value.strip()
            if text.endswith("Z"):
                text = text[:-1] + "+00:00"
            try:
                parsed = datetime.fromisoformat(text)
            except ValueError:
                parsed = None
            if parsed is not None:
                if parsed.tzinfo is not None:
                    parsed = parsed.astimezone(timezone.utc).replace(tzinfo=None)
                return parsed
        return fallback

    def _prune_logs_if_due(self, connection: duckdb.DuckDBPyConnection, force: bool = False) -> None:
        now_monotonic = time.monotonic()
        if not force and now_monotonic - self._last_log_prune < 60:
            return
        self._last_log_prune = now_monotonic
        now = datetime.now(timezone.utc).replace(tzinfo=None)
        try:
            retention_days = float(os.getenv("MCP_LOG_RETENTION_DAYS", "30"))
        except ValueError:
            retention_days = 30.0
        if retention_days > 0:
            connection.execute(
                "DELETE FROM service_logs WHERE timestamp < ?",
                [now - timedelta(days=retention_days)],
            )
        try:
            max_rows = int(os.getenv("MCP_LOG_MAX_ROWS", "100000"))
        except ValueError:
            max_rows = 100000
        if max_rows > 0:
            total = int(connection.execute("SELECT count(*) FROM service_logs").fetchone()[0])
            if total > max_rows:
                connection.execute("""
                    DELETE FROM service_logs WHERE log_id IN (
                        SELECT log_id FROM service_logs ORDER BY log_id ASC LIMIT ?
                    )
                """, [total - max_rows])

    def append_logs(self, records: list[dict]) -> int:
        fallback = datetime.now(timezone.utc).replace(tzinfo=None)
        rows = []
        for payload in records or []:
            if not isinstance(payload, dict):
                continue
            timestamp = self._log_timestamp(payload.get("timestamp"), fallback)
            level = str(payload.get("level") or "INFO").upper()[:24]
            logger_name = str(payload.get("logger") or "")[:200] or None
            message = str(payload.get("message") or "")
            event = str(payload.get("event") or "")[:200] or None
            try:
                encoded = json.dumps(payload, ensure_ascii=False, default=str)
            except (TypeError, ValueError):
                encoded = json.dumps({
                    "timestamp": payload.get("timestamp"),
                    "level": level,
                    "logger": logger_name,
                    "message": message,
                }, ensure_ascii=False)
            rows.append((timestamp, level, logger_name, message, event, encoded))
        if not rows:
            return 0
        with self._lock:
            connection = self._db()
            connection.executemany("""
                INSERT INTO service_logs
                VALUES (nextval('service_log_seq'), ?, ?, ?, ?, ?, ?)
            """, rows)
            self._prune_logs_if_due(connection)
        return len(rows)

    def list_logs(self, level: str = "", query: str = "", limit: int = 100, offset: int = 0) -> dict:
        limit = max(1, min(int(limit), 500))
        offset = max(0, int(offset))
        clauses: list[str] = []
        params: list = []
        level = (level or "").strip().upper()
        if level:
            clauses.append("level = ?")
            params.append(level)
        keyword = (query or "").strip().casefold()
        if keyword:
            clauses.append("contains(lower(CAST(payload AS VARCHAR)), ?)")
            params.append(keyword)
        where = f"WHERE {' AND '.join(clauses)}" if clauses else ""
        with self._lock:
            connection = self._db()
            total = int(connection.execute(
                f"SELECT count(*) FROM service_logs {where}", params
            ).fetchone()[0])
            rows = connection.execute(f"""
                SELECT payload FROM service_logs {where}
                ORDER BY log_id DESC LIMIT ? OFFSET ?
            """, [*params, limit, offset]).fetchall()
        items = []
        for (payload,) in rows:
            if isinstance(payload, str):
                try:
                    payload = json.loads(payload)
                except ValueError:
                    continue
            if isinstance(payload, dict):
                items.append(payload)
        return {"items": items, "total": total, "total_loaded": total, "limit": limit, "offset": offset}

    def import_legacy_logs(self, directory: Path) -> int:
        if not directory.is_dir():
            return 0
        try:
            files = sorted(
                (path for path in directory.glob("mcp.jsonl*") if path.is_file()),
                key=lambda path: path.stat().st_mtime,
            )
        except OSError:
            return 0
        imported = 0
        for path in files:
            try:
                size = path.stat().st_size
            except OSError:
                continue
            with self._lock:
                seen = self._db().execute(
                    "SELECT size_bytes FROM log_imports WHERE source = ?", [path.name]
                ).fetchone()
            if seen is not None and int(seen[0]) == size:
                try:
                    path.unlink()
                except OSError:
                    pass
                continue
            payloads = []
            try:
                lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
            except OSError:
                continue
            for line in lines:
                line = line.strip()
                if not line:
                    continue
                try:
                    item = json.loads(line)
                except ValueError:
                    continue
                if isinstance(item, dict):
                    payloads.append(item)
            count = self.append_logs(payloads)
            with self._lock:
                connection = self._db()
                connection.execute("""
                    INSERT INTO log_imports (source, size_bytes, imported_rows, imported_at)
                    VALUES (?, ?, ?, ?)
                    ON CONFLICT (source) DO UPDATE SET
                        size_bytes = excluded.size_bytes,
                        imported_rows = excluded.imported_rows,
                        imported_at = excluded.imported_at
                """, [path.name, size, count, datetime.now(timezone.utc).replace(tzinfo=None)])
                self._prune_logs_if_due(connection, force=True)
            imported += count
            try:
                path.unlink()
            except OSError:
                pass
        return imported

    def backup_database(self) -> str | None:
        path = Path(os.getenv("SEARCH_CACHE_DB", "/var/lib/web-search-mcp/search.duckdb"))
        if not path.exists():
            return None
        with self._lock:
            connection = self._db()
            connection.execute("CHECKPOINT")
            backup_dir = path.parent / "backups"
            backup_dir.mkdir(parents=True, exist_ok=True)
            target = backup_dir / f"search-{datetime.now(timezone.utc).strftime('%Y%m%d-%H%M%S-%f')}.duckdb"
            temporary = target.with_suffix(".tmp")
            shutil.copy2(path, temporary)
            os.chmod(temporary, 0o600)
            os.replace(temporary, target)
            try:
                keep = max(1, int(os.getenv("SEARCH_CACHE_BACKUP_KEEP", "7")))
            except ValueError:
                keep = 7
            backups = sorted(backup_dir.glob("search-*.duckdb"), key=lambda item: item.stat().st_mtime, reverse=True)
            for old in backups[keep:]:
                try:
                    old.unlink()
                except OSError:
                    pass
        return str(target)

    def _start_backup_thread(self) -> None:
        if self._backup_started:
            return
        self._backup_started = True
        try:
            hours = float(os.getenv("SEARCH_CACHE_BACKUP_HOURS", "24"))
        except ValueError:
            hours = 24.0
        if hours <= 0:
            return

        def loop() -> None:
            while not self._backup_stop.wait(hours * 3600):
                try:
                    self.backup_database()
                except Exception as exc:
                    logger.warning(
                        "DuckDB backup failed",
                        extra={"event_data": {"event": "cache.backup_failed", "error_type": type(exc).__name__}},
                    )

        threading.Thread(target=loop, name="search-cache-backup", daemon=True).start()

    def export_entries(self) -> list[dict]:
        with self._lock:
            rows = self._db().execute("""
                SELECT cache_key, payload, filter_key, cached_at, expires_at, exact_hits,
                       similar_hits, last_hit_at, last_hit_type, pinned, ttl_seconds
                FROM search_cache ORDER BY cached_at DESC
            """).fetchall()
        fields = ("cache_key", "payload", "filter_key", "cached_at", "expires_at",
                  "exact_hits", "similar_hits", "last_hit_at", "last_hit_type", "pinned", "ttl_seconds")
        output = []
        for values in rows:
            row = dict(zip(fields, values))
            row["payload"] = json.loads(row["payload"])
            row["filters"] = json.loads(row.pop("filter_key"))
            for key in ("cached_at", "expires_at", "last_hit_at"):
                if row[key]:
                    row[key] = row[key].replace(tzinfo=timezone.utc).isoformat()
            output.append(row)
        return output


search_cache = SearchCache()
