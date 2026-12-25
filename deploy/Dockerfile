FROM rust:1-slim-bookworm@sha256:5419b3197ea2d9fb5bb9ca5c1fcf7d66b8617a0867d71cd4afde89b228aefff0 AS builder

WORKDIR /build
RUN apt-get -o Acquire::Retries=5 update \
    && apt-get -o Acquire::Retries=5 install -y --no-install-recommends build-essential cmake git perl pkg-config libclang-dev clang \
    && rm -rf /var/lib/apt/lists/*
ENV CC=clang CXX=clang++ \
    BINDGEN_EXTRA_CLANG_ARGS="-I/usr/lib/gcc/x86_64-linux-gnu/12/include -I/usr/include/x86_64-linux-gnu -I/usr/include"
ARG TARGETARCH=amd64
ARG OBSCURA_VERSION=0.2.9
ARG RUSTXNG_VERSION=1.4.1
ARG MEOW_VERSION=0.33.3
ARG BINARY_DOWNLOAD_PROXY=
ARG OBSCURA_BASE_URL=
ARG RUSTXNG_BASE_URL=

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/build/target \
    cargo build --release --workspace --locked \
    && mkdir -p /dist /opt/obscura /opt/rustxng /opt/meow \
    && cp /build/target/release/websearch-mcp /build/target/release/websearch-supervisor \
          /build/target/release/websearch-fetch-binary /dist/ \
    && /dist/websearch-fetch-binary \
        --tool obscura --version "$OBSCURA_VERSION" --arch "$TARGETARCH" \
        --proxy "$BINARY_DOWNLOAD_PROXY" --base-url "$OBSCURA_BASE_URL" \
        --output /opt/obscura/obscura \
    && /dist/websearch-fetch-binary \
        --tool rustxng --version "$RUSTXNG_VERSION" --arch "$TARGETARCH" \
        --proxy "$BINARY_DOWNLOAD_PROXY" --base-url "$RUSTXNG_BASE_URL" \
        --output /opt/rustxng/rustxng \
    && /dist/websearch-fetch-binary \
        --tool meow --version "$MEOW_VERSION" --arch "$TARGETARCH" \
        --proxy "$BINARY_DOWNLOAD_PROXY" \
        --output /opt/meow/meow

FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c AS runtime

RUN mkdir -p /opt/websearch /opt/rustxng /opt/obscura /opt/meow /data/mcp /data/logs /etc/ssl/certs /home/websearch \
    && groupadd -g 977 websearch \
    && useradd -u 977 -g 977 -M -d /home/websearch -s /usr/sbin/nologin websearch \
    && chown -R 977:977 /data /home/websearch

COPY --from=builder /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=builder /dist/websearch-mcp /opt/websearch/websearch-mcp
COPY --from=builder /dist/websearch-supervisor /opt/websearch/websearch-supervisor
COPY --from=builder /opt/obscura/obscura /opt/obscura/obscura
COPY --from=builder /opt/rustxng/rustxng /opt/rustxng/rustxng
COPY --from=builder /opt/meow/meow /opt/meow/meow
COPY deploy/settings.yml /opt/rustxng-settings.yml
COPY frontend/dist/index.html /opt/websearch/index.html

ENV SEARCH_CACHE_DB=/data/mcp/search.sqlite3 \
    MCP_CONSOLE_HTML=/opt/websearch/index.html \
    PORT=8000 \
    HOME=/home/websearch \
    RUSTXNG_BIN=/opt/rustxng/rustxng \
    OBSCURA_BIN=/opt/obscura/obscura \
    PROXY_CORE_BIN=/opt/meow/meow \
    RUSTXNG_BASE_CONFIG=/opt/rustxng-settings.yml \
    RUSTXNG_GENERATED_CONFIG=/data/mcp/rustxng-settings.yml \
    SEARXNG_ENGINE_OVERRIDES=/data/mcp/searxng-engine-overrides.json \
    SEARXNG_RESTART_REQUEST=/data/mcp/searxng-restart.request \
    SEARXNG_ENGINE_STATUS=/data/mcp/searxng-engine-status.json \
    SEARXNG_ENGINE_SNAPSHOT=/data/mcp/searxng-engine-snapshot.json \
    RENDER_ENABLED=1 \
    RENDER_CONCURRENCY=20 \
    RENDER_TIMEOUT_MS=8000 \
    NO_PROXY=localhost,127.0.0.1,host.docker.internal \
    no_proxy=localhost,127.0.0.1,host.docker.internal

WORKDIR /data/mcp
USER 977:977
EXPOSE 8000
HEALTHCHECK --interval=30s --timeout=5s --start-period=25s --retries=3 \
    CMD ["/opt/websearch/websearch-mcp", "--healthcheck"]
ENTRYPOINT ["/opt/websearch/websearch-supervisor"]
