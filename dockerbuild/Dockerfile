FROM python:3.12-slim@sha256:5b5fe805d367f8f5a359ded6ab2652b7f9a206453ee6ee789c0045ba6ec15016 AS mcp
WORKDIR /build
ARG PIP_INDEX_URL=https://mirrors.aliyun.com/pypi/simple/
COPY pyproject.toml ./pyproject.toml
RUN --mount=type=cache,target=/root/.cache/pip \
    PIP_NO_CACHE_DIR=0 pip install --index-url "$PIP_INDEX_URL" \
    "mcp>=2,<3" "httpx>=0.28,<1" "curl-cffi>=0.17,<1" \
    "html2text>=2024.2.26,<2026" "duckdb>=1.4,<2"
COPY src ./src
RUN --mount=type=cache,target=/root/.cache/pip \
    PIP_NO_CACHE_DIR=0 pip install --no-deps .
FROM valkey/valkey:9-alpine@sha256:ae04a5023e8dcdcf6aee74542ca38e1e55769bad888e7b2fb99c232b6a63b21a AS valkey
FROM searxng/searxng:latest@sha256:2c7656ab9a5f6d50783c9345174d126c070de859ac784045b603b90db7effcd0

COPY --from=mcp /usr/local/bin/python3.12 /usr/local/bin/python3.12
COPY --from=mcp /usr/local/lib/ /usr/local/lib/
COPY --from=valkey /usr/local/bin/valkey-server /opt/valkey/valkey-server
COPY --from=valkey /lib/ld-musl-x86_64.so.1 /opt/valkey/ld-musl.so.1
COPY --from=valkey /usr/lib/libssl.so.3 /opt/valkey/lib/libssl.so.3
COPY --from=valkey /usr/lib/libcrypto.so.3 /opt/valkey/lib/libcrypto.so.3
COPY --from=valkey /usr/lib/libgcc_s.so.1 /opt/valkey/lib/libgcc_s.so.1
COPY dockerbuild/settings.yml /opt/searxng-settings.yml
COPY dockerbuild/start.py /opt/start.py
COPY frontend/dist/index.html /opt/websearch/index.html
RUN sed -i 's@valkey://searxng-valkey:6379/0@valkey://127.0.0.1:6379/0@' /opt/searxng-settings.yml \
    && mkdir -p /data/valkey /data/mcp /data/logs /opt/websearch
ENV LD_LIBRARY_PATH=/usr/local/lib SEARXNG_URL=http://127.0.0.1:8080 GRANIAN_HOST=127.0.0.1 \
    SEARCH_CACHE_DB=/data/mcp/search.duckdb MCP_LEGACY_LOG_DIR=/data/logs \
    MCP_CONSOLE_HTML=/opt/websearch/index.html \
    NO_PROXY=localhost,127.0.0.1,host.docker.internal \
    no_proxy=localhost,127.0.0.1,host.docker.internal
EXPOSE 8000
HEALTHCHECK --interval=30s --timeout=5s --start-period=25s --retries=3 \
    CMD python -c "import urllib.request; urllib.request.urlopen('http://127.0.0.1:8000/healthz', timeout=3)" || exit 1
ENTRYPOINT ["/usr/local/bin/python3.12", "/opt/start.py"]
