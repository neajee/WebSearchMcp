import json
import logging
import os
import queue
import sys
import threading
import traceback
from datetime import datetime, timezone

from .search_cache import search_cache

_FORMATTER = logging.Formatter()


def record_payload(record: logging.LogRecord) -> dict:
    payload = {
        "timestamp": datetime.fromtimestamp(record.created, timezone.utc).isoformat(),
        "level": record.levelname,
        "logger": record.name,
        "message": record.getMessage(),
    }
    payload.update(getattr(record, "event_data", {}))
    if record.exc_info:
        payload["exception"] = _FORMATTER.formatException(record.exc_info)
    return payload


class JsonFormatter(logging.Formatter):
    def format(self, record: logging.LogRecord) -> str:
        return json.dumps(record_payload(record), ensure_ascii=False, default=str)


class DatabaseLogHandler(logging.Handler):
    """Queue log records and persist them to DuckDB without blocking requests."""

    def __init__(self, max_queue: int = 20000) -> None:
        super().__init__()
        self._queue: queue.Queue[dict | None] = queue.Queue(maxsize=max_queue)
        self._stop = threading.Event()
        self._thread = threading.Thread(
            target=self._writer_loop, name="websearch-log-writer", daemon=True
        )
        self._thread.start()

    def emit(self, record: logging.LogRecord) -> None:
        try:
            self._queue.put_nowait(record_payload(record))
        except queue.Full:
            pass
        except Exception:
            self.handleError(record)

    def _writer_loop(self) -> None:
        while True:
            try:
                first = self._queue.get(timeout=0.2)
            except queue.Empty:
                if self._stop.is_set():
                    return
                continue
            batch = [first]
            while len(batch) < 500:
                try:
                    batch.append(self._queue.get_nowait())
                except queue.Empty:
                    break
            records = [item for item in batch if item is not None]
            if not records:
                continue
            try:
                search_cache.append_logs(records)
            except Exception as exc:  # Never let logging break the service.
                try:
                    sys.stderr.write(
                        f"WebSearch log database write failed: {type(exc).__name__}: {exc}\n"
                    )
                except Exception:
                    pass

    def close(self) -> None:
        self._stop.set()
        if self._thread.is_alive():
            self._thread.join(timeout=3)
        super().close()


def configure_logging() -> None:
    formatter = JsonFormatter()
    console_handler = logging.StreamHandler()
    console_handler.setFormatter(formatter)
    handlers: list[logging.Handler] = [console_handler]
    if os.getenv("MCP_LOG_DB_DISABLED", "").strip().lower() not in {"1", "true", "yes"}:
        db_handler = DatabaseLogHandler()
        db_handler.setFormatter(formatter)
        handlers.append(db_handler)
    logging.basicConfig(
        level=os.getenv("MCP_LOG_LEVEL", "INFO").upper(),
        handlers=handlers,
        force=True,
    )
    logging.getLogger("httpx").setLevel(logging.WARNING)
    logging.getLogger("httpcore").setLevel(logging.WARNING)
    try:
        from .log_store import migrate_legacy_logs

        migrated = migrate_legacy_logs()
        if migrated:
            logging.getLogger(__name__).info(
                "Migrated legacy JSONL logs to database",
                extra={"event_data": {"event": "logs.migrated", "rows": migrated}},
            )
    except Exception as exc:
        logging.getLogger(__name__).warning(
            "Legacy log migration skipped",
            extra={"event_data": {"event": "logs.migration_failed", "error_type": type(exc).__name__}},
        )


def stack_trace(exc: BaseException) -> str:
    return "".join(traceback.format_tb(exc.__traceback__))
