FROM python:3.12-slim

ENV PYTHONDONTWRITEBYTECODE=1 \
    PYTHONUNBUFFERED=1 \
    PIP_NO_CACHE_DIR=1

WORKDIR /app
COPY pyproject.toml ./
ARG PIP_INDEX_URL=https://mirrors.aliyun.com/pypi/simple/
RUN --mount=type=cache,target=/root/.cache/pip \
    PIP_NO_CACHE_DIR=0 pip install --index-url "$PIP_INDEX_URL" \
    "mcp>=2,<3" "httpx>=0.28,<1" "curl-cffi>=0.17,<1" \
    "html2text>=2024.2.26,<2026" "duckdb>=1.4,<2"
COPY src ./src
RUN --mount=type=cache,target=/root/.cache/pip \
    PIP_NO_CACHE_DIR=0 pip install --no-deps .
COPY frontend/dist/index.html /opt/websearch/index.html

RUN useradd --create-home --uid 10001 app \
    && mkdir -p /var/lib/websearch \
    && chown -R app:app /var/lib/websearch
ENV MCP_CONSOLE_HTML=/opt/websearch/index.html \
    SEARCH_CACHE_DB=/var/lib/websearch/search.duckdb
USER app
EXPOSE 8000
HEALTHCHECK --interval=30s --timeout=5s --start-period=25s --retries=3 \
    CMD python -c "import urllib.request; urllib.request.urlopen('http://127.0.0.1:8000/healthz', timeout=3)" || exit 1
CMD ["python", "-m", "web_search_mcp"]
