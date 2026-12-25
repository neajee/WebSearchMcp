# WebSearch

English | [简体中文](README_CN.md)

![WebSearch landing page](docs/screenshots/landing.png)

Self-hosted search and page-reading service for AI agents. A Rust MCP service combines RustXNG metasearch, resident Obscura browser rendering, SQLite/PostgreSQL caching, and a single-file observability console in one container.

## Architecture

```text
                       ┌─────────────────────────────────────────┐
  MCP clients ────────▶│  websearch-mcp (Rust / Axum) :8000      │
  Browser UI  ────────▶│  • /mcp  web_search / fetch_page / ...  │
                       │  • /cache/*  console JSON API           │
                       └───────┬─────────────────┬───────────────┘
                               │                 │
                     ┌─────────▼──────┐  ┌───────▼──────────────┐
                     │ RustXNG :29483 │  │ Obscura MCP HTTP     │
                     │ metasearch API │  │ :3000 browser session│
                     └────────────────┘  │ :3100+ render pool   │
                                         └──────────────────────┘
                               │
                     ┌─────────▼──────────────────────────────┐
                     │ Storage backend                        │
                     │ SQLite (default) or PostgreSQL         │
                     │ via DATABASE_URL / PG* env variables   │
                     └────────────────────────────────────────┘
```

The single container is supervised by `websearch-supervisor`, which starts, monitors, and restarts:

| Process | Bind | Purpose |
|---|---|---|
| RustXNG | `127.0.0.1:29483` | Metasearch engine and provider aggregation (through the meow-rs proxy) |
| RustXNG direct fetch pool | `127.0.0.1:29486`–`29490` | Five direct no-proxy instances for native `read_page`/`scrape_page` (4 concurrent each, 20 total) |
| RustXNG direct research | `127.0.0.1:29491` | Direct no-proxy instance for `mode="research"` multi-step search and page reads |
| Obscura browser MCP | `127.0.0.1:3000/mcp` | Persistent browser session for `browser` |
| Obscura render workers | `127.0.0.1:3100/mcp`+ (20 total) | Resident JS rendering pool for `fetch_page`, 20 concurrent renders |
| websearch-mcp | `0.0.0.0:8000` | MCP endpoint, console API, health and static console |

Only port `8000` is exposed by the server process; Compose publishes it as `50053`.

## Repository layout

```text
.
├── Cargo.toml                    # Rust workspace
├── crates/
│   ├── core/                     # Config, models, runtime settings, ranking, security, logging
│   ├── storage/                  # SQLite repository: search/fetch cache, logs, health, backups
│   ├── search/                   # RustXNG client and search orchestration/cache policy
│   ├── fetch/                    # Static HTTP fetch, HTML→Markdown, Obscura client and render pool
│   ├── server/                   # Axum app: MCP JSON-RPC, console API, health, log writer
│   ├── supervisor/               # Process supervisor, RustXNG config restart handling
│   └── downloader/               # Verified build-time downloader for Obscura / RustXNG
├── frontend/                     # React + TypeScript + Tailwind single-file console
├── deploy/
│   ├── Dockerfile                # Multi-stage Rust build + minimal Debian runtime
│   ├── compose.yaml
│   ├── settings.yml              # RustXNG base settings
│   └── fetch-binary.sh           # Verified upstream binary downloader (no Python)
├── docs/screenshots/
├── .env.example
├── README.md
└── README_CN.md
```

### Crate responsibilities

- **`websearch-core`**: environment configuration, serializable domain models, runtime settings persistence, URL normalization, BM25/fuzzy ranking utilities, URL/SSRF validation, structured logging.
- **`websearch-storage`**: `Store` trait and two adapters: `sqlite.rs` (zero-dependency embedded default) and `postgres.rs` (async `tokio-postgres` adapter using `DATABASE_URL`/`PG*`). Schema bootstrap, CRUD, cache statistics, logs, health metrics and metadata live behind one interface.
- **`websearch-search`**: RustXNG HTTP client and search orchestration: exact/similar/stale cache behavior, TTL policy, upstream health recording, multi-query merging.
- **`websearch-fetch`**: browser-fingerprinted static HTTP fetching (`wreq` Chrome136 TLS/HTTP2 emulation with proxy rotation), HTML/JS-shell detection, Markdown conversion, resident Obscura JSON-RPC client, renderer pool with metadata extraction.
- **`websearch-server`**: MCP Streamable HTTP endpoint (`/mcp`), tool schemas and dispatch, console API, health checks, CORS, static single-file console serving, log persistence task, periodic SQLite backups.
- **`websearch-supervisor`**: launches and restarts RustXNG and Obscura processes, resolves stable Obscura proxies, generates RustXNG config with engine overrides, handles engine restart requests, and stops children cleanly on `SIGTERM`.

## Quick start

### Build the console

```bash
cd frontend
npm ci
npm run build        # outputs frontend/dist/index.html
```

### Build and run the all-in-one container

```bash
cp .env.example .env    # edit proxies and CORS origins if needed
cd deploy
docker compose up -d --build
```

Endpoints:

- Console and landing page: `http://<host>:50053/`
- MCP endpoint (Streamable HTTP): `http://<host>:50053/mcp`
- Health check: `http://<host>:50053/healthz`

The Docker image stage downloads and verifies the Obscura and RustXNG release binaries with `deploy/fetch-binary.sh`. Build arguments:

| Build argument | Default | Description |
|---|---|---|
| `BINARY_DOWNLOAD_PROXY` | empty | HTTP proxy used for upstream binary downloads during build |
| `OBSCURA_VERSION` | `0.2.9` | Pinned Obscura release |
| `RUSTXNG_VERSION` | `1.4.1` | Pinned RustXNG release |
| `OBSCURA_BASE_URL` | GitHub releases | Mirror base URL for Obscura |
| `RUSTXNG_BASE_URL` | GitHub releases | Mirror base URL for RustXNG |

Example with a build proxy or mirror:

```bash
docker compose build \
  --build-arg BINARY_DOWNLOAD_PROXY=http://<proxy>:<port> \
  --build-arg RUSTXNG_BASE_URL=https://<mirror>/RustXNG/RustXNG/releases/download
```

## Environment variables

| Variable | Default | Description |
|---|---|---|
| `DATABASE_URL` | empty | PostgreSQL URL, e.g. `postgres://root:root@192.168.1.30:5432/websearch`. When empty, SQLite is used. Alternative: `PGHOST`, `PGPORT`, `PGUSER`, `PGPASSWORD`, `PGDATABASE` |
| `SEARCH_CACHE_DB` | `/data/mcp/search.sqlite3` | SQLite database path (also anchors settings/overrides paths) |
| `MCP_CONSOLE_HTML` | `/opt/websearch/index.html` | Single-file console HTML path |
| `PORT` | `8000` | HTTP/MCP listen port |
| `RUSTXNG_URL` | `http://127.0.0.1:29483` | RustXNG base URL |
| `OBSCURA_BIN` | `/opt/obscura/obscura` | Obscura executable path |
| `OBSCURA_MCP_URL` | empty (supervisor sets) | Resident Obscura browser session endpoint |
| `OBSCURA_RENDER_URLS` | empty (supervisor sets) | Comma-separated renderer MCP endpoints |
| `OBSCURA_RENDER_PROXIES` | empty (supervisor sets) | Proxy label aligned with renderer endpoints |
| `OUTBOUND_PROXY` | empty | Manual/legacy outbound proxy; when `PROXY_SUBSCRIPTIONS` is set the supervisor overrides it with the local Rust proxy core port |
| `FETCH_PROXIES` | empty | Static HTTP fetch proxy list; automatically overridden to the local Rust proxy core port when `PROXY_SUBSCRIPTIONS` is set |
| `OBSCURA_PROXY` | empty | Obscura proxy or comma-separated list; defaults to `OUTBOUND_PROXY`, then HTTP port `7890` derived from the first fetch proxy |
| `PROXY_SUBSCRIPTIONS` | empty | Independently imported airport subscriptions (`name=URL` or bare URL, comma/newline separated); enables the embedded Rust proxy core |
| `PROXY_CORE_BIN` | `/opt/meow/meow` | Rust proxy core binary path (meow-rs) |
| `PROXY_CORE_PORT` | `29484` | Local Rust proxy core listen port (127.0.0.1 only) |
| `PROXY_CORE_DATA_DIR` | `/data/mcp/proxy-core` | Proxy core config, subscription cache and provider directory |
| `EXA_ENABLED` | `true` | Enable the Exa downstream search engine; defaults to Exa's free keyless hosted MCP (`web_search_exa`) merged as `engine: "exa"` |
| `EXA_MCP_URL` | `https://mcp.exa.ai/mcp` | Exa hosted MCP endpoint (free rate-limited; can point to the EU endpoint) |
| `EXA_PROXY` | empty | Optional proxy for Exa MCP requests; direct connection to the official API is used by default |
| `EXA_API_KEY` | empty | Optional Exa API key forwarded as `x-api-key` for account quota |
| `EXA_NUM_RESULTS` | `8` | Results per Exa search (1–20) |
| `EXA_TIMEOUT_MS` | `8000` | Exa MCP request timeout in milliseconds |
| `EXA_MIN_INTERVAL_MS` | `2000` | Minimum interval between Exa requests (ms) to stay within free limits |
| `PARALLEL_ENABLED` / `FIRECRAWL_ENABLED` / `CONTEXT_ENABLED` | `true` | Enable the keyless Parallel, Firecrawl and Context.dev MCP providers (search engines `parallel`/`firecrawl`/`context` and fetch methods) |
| `PARALLEL_MCP_URL` / `FIRECRAWL_MCP_URL` / `CONTEXT_MCP_URL` | official hosted MCP URLs | `https://mcp.parallel.ai/mcp`, `https://mcp.firecrawl.dev/v2/mcp`, `https://mcp.context.dev/mcp` |
| `PARALLEL_PROXY` / `FIRECRAWL_PROXY` / `CONTEXT_PROXY` | empty | Optional per-provider MCP request proxy; direct by default |
| `PARALLEL_NUM_RESULTS` / `FIRECRAWL_NUM_RESULTS` / `CONTEXT_NUM_RESULTS` | `8` | Maximum results requested from each provider per search (1–20) |
| `PARALLEL_TIMEOUT_MS` / `FIRECRAWL_TIMEOUT_MS` / `CONTEXT_TIMEOUT_MS` | `8000` / `10000` / `10000` | Provider search request timeout (ms) |
| `PARALLEL_MIN_INTERVAL_MS` / `FIRECRAWL_MIN_INTERVAL_MS` / `CONTEXT_MIN_INTERVAL_MS` | `2000` | Minimum interval between calls to the same provider (ms); 429/quota responses cool down for 60s |
| `RUSTXNG_FETCH_URLS` | 5 direct instances `29486`–`29490` | RustXNG direct instances used by native `read_page`/`scrape_page` (injected by supervisor) |
| `RUSTXNG_RESEARCH_URL` | `http://127.0.0.1:29491` | RustXNG direct instance used by native `research` (injected by supervisor) |
| `RESEARCH_TIMEOUT_MS` | `135000` | Service-side timeout waiting for RustXNG research (ms) |
| `FETCH_TIMEOUT` | `20` | Static, native and MCP fetch request timeout in seconds |
| `FETCH_PROXY_TIMEOUT` | `2` | Per-proxy static fetch timeout |
| `FETCH_CONCURRENCY` | `20` | Maximum concurrent fetch requests (Obscura, RustXNG read/scrape, MCP fetch) |
| `MAX_FETCH_BYTES` | `5000000` | Maximum static fetch body size |
| `MAX_TEXT_CHARS` | `20000` | Default Markdown response limit |
| `RENDER_ENABLED` | `1` | Enable Obscura rendering |
| `RENDER_TIMEOUT_MS` | `8000` | Independent render timeout (ms) after HTTP content is missing/invalid |
| `RENDER_CONCURRENCY` | `20` | Number of resident Obscura renderer workers (1–20) |
| `SEARCH_CONCURRENCY` | `2` | Max concurrent upstream searches sent to RustXNG (1–5), limiting batch bursts |
| `SEARCH_MIN_INTERVAL_MS` | `1000` | Minimum gap between upstream search starts (ms), paired with RustXNG host spacing to avoid bans |
| `MCP_CORS_ORIGINS` | localhost values | Comma-separated allowed CORS origins |
| `MCP_LOG_LEVEL` | `INFO` | Console/log level |
| `MCP_LOG_RETENTION_DAYS` | `30` | Log retention in days; `0` disables time pruning |
| `MCP_LOG_MAX_ROWS` | `100000` | Maximum stored log rows; `0` disables row pruning |
| `SEARCH_CACHE_BACKUP_HOURS` | `24` | SQLite backup interval; `0` disables backups |
| `SEARCH_CACHE_BACKUP_KEEP` | `7` | Number of backup files to keep |

Runtime settings (TTL rules, stale grace, fetch cache hours, fuzzy thresholds, proxies and domain rules) are stored in `runtime-settings.json` next to the SQLite database and editable in the console without restarting.

## Standalone Rust proxy core (meow-rs)

WebSearch no longer depends on the mihomo container or its rule port. The supervisor manages an embedded standalone Rust proxy core, [meow-rs 0.33.3](https://github.com/meow-rs/meow-rs) (a Rust Clash/mihomo-compatible implementation supporting VLESS/REALITY, Hysteria2, Trojan, Shadowsocks, VMess subscriptions):

- Import multiple airport subscriptions separately via `PROXY_SUBSCRIPTIONS` in `.env`: comma/newline-separated `name=URL` or bare `URL` entries (e.g. `sub1=https://...,sub2=https://...`). Subscription URLs stay in `.env` and are never committed.
- At startup the supervisor generates `/data/mcp/proxy-core/config.yaml`; meow fetches/refreshes provider nodes itself and listens on local `127.0.0.1:29484` (`PROXY_CORE_PORT`). `OUTBOUND_PROXY`, `FETCH_PROXIES` and Obscura proxies are overridden to this local core port; there is no local-proxy fallback. If the core fails to start, the service exits instead of falling back to direct egress.
- Generated rules use sticky per-domain routing across region `load-balance + consistent-hashing` groups populated from all imported subscriptions (new provider nodes join automatically):
  - `duckduckgo.com` → `search-sg`
  - `brave.com` / `search.brave.com` / `api.github.com` / `githubusercontent.com` → `search-jp`
  - `mojeek.com` / `qwant.com` / `crossref.org` / `crates.io` / `packagist.org` → `search-eu`
  - `yandex.com` / `startpage.com` / `stackoverflow.com` / `stackexchange.com` / `arxiv.org` / `semanticscholar.org` / `pubmed.ncbi.nlm.nih.gov` / `pypi.org` → `search-us`
  - `npmjs.com` / `npmjs.org` → `search-sg`
  - Chinese engines and domestic sites (`cn.bing.com`, `so.com`, `sogou.com`, `baidu.com`, `*.cn`, etc.) use `DIRECT`; other fetched domains use the `search-default` hashed load-balance group.
- Subscriptions persist in `/data/mcp/proxy-core/subscriptions.json`. The console "Settings → 抓取代理" tab supports adding/removing/editing/enabling subscriptions, node counts and update times, manual refresh, and per-group viewing of IP groups (nodes, liveness, latency, provider and current node). Saving writes `reload.request` and the supervisor reloads meow automatically. Meow's read-only controller API listens on `127.0.0.1:29485` (`PROXY_CORE_API_PORT`).
- Consistent hashing pins each domain to one node for session stability while spreading engines across nodes/subscriptions; meow handles node health and subscription refresh. The supervisor restarts meow on crash and stops it on shutdown.

## MCP tools

The MCP endpoint is `/mcp` (Streamable HTTP, stateless JSON-RPC). Supported methods: `initialize`, `ping`, `tools/list`, `tools/call`. Single `web_search` calls always respond with SSE (`event: message` JSON-RPC frames): a cached/preview notification (`notifications/progress` when `_meta.progressToken` is provided, otherwise `notifications/web_search`) may arrive first and the final JSON-RPC tool result follows on the same stream. Other MCP methods return regular JSON-RPC responses.

### `web_search`

Search one query or up to `MAX_CONCURRENT_QUERIES=5` queries concurrently (batches are truncated to five with a warning). HTTP search endpoint `POST /search` is SSE-only. Legacy JSON and alternate search paths were removed.

Unified final response (also used as the `done` event payload):

- Always present: `queries`, `requested_filters`, `applied_filters`, `unsupported_filters`, `per_query`, `results`, `page_size`, `has_more`, `total_available`, `engines`, `duplicates`, `diagnostics`, `timings` (`cache_ms`/`rustxng_ms`/`total_ms`), `cache_status`, `stale`, `from_cache`, `warnings`; `mode="research"` additionally includes an optional `research` report field.
- Each result always contains `query_index`, `rank`, `score`, `title`, `url`, `snippet`, `engine`, `engines`, `published_date` (`YYYY-MM-DD` or `null`). Results are sorted by `(query_index, rank)`; `rank` starts at 1 for each query and scores are only comparable within one query.
- `per_query[i]` contains `query_index`, `query`, `result_count`, `timings`, `diagnostics`, `warnings`, `cache_status`, `stale` (and optional `error`).
- `diagnostics.code` is one of `ok`, `no_match`, `filtered_out`, `all_engines_failed`, `rate_limited`, `unsupported_combination`, `empty_query`; it is never `ok` when `results` is empty. `diagnostics.dropped` separately counts `outside_time_range`, `unknown_date`, `duplicate`, `unsupported_filter`, `low_relevance`, `adult`, `ad`; `engines_failed` lists failed engines; `unsupported_filters` explains every unsupported filter.
- `engines` contains `requested`, `selected`, `succeeded`, `contributed`, and `stats` (`name`, `status` = `ok|timeout|error|rate_limited|skipped`, `ms`, `returned`, `kept`).
- Optional `max_tokens` applies an approximate token budget to the response results; excess results are trimmed from the end with a warning (diagnostics becomes `filtered_out` if all results are trimmed).
- Downstream search providers: keyless hosted MCP providers Exa (`web_search_exa`), Parallel (`web_search`), Firecrawl (`firecrawl_search`) and Context.dev (`search`) are enabled by default as virtual engines `exa`, `parallel`, `firecrawl`, `context` and queried concurrently with RustXNG before unified deduplication, relevance reranking and caching. Each has result count/timeout/min-interval/enabled env vars; 429/quota responses trigger a 60s cooldown and are skipped without affecting other engines. Context.dev keyless search and default-parameter scrape work; some extra scrape options may require OAuth/API key.
- Search `mode`: default `search` runs the enhanced pipeline above; `mode="research"` calls native RustXNG research (multi-query search + page reads), maps sources into the unified `results` (each with `content`) and returns `queries`, `report`, `llm_used`, `status`, `budget_usage` etc. in the top-level `research` field. `research_depth` (1–3), `research_max_queries` (1–10) and `research_max_sources` (1–50) tune it. Research ignores `categories`/`engines`/`time_range`/`language` with a warning, still applies service safety filtering, and mode/parameters are part of the cache key.
- Query tips: for hardware/technical questions prefer concise English keywords (e.g. `MI50 amber LED Instinct`, `X99 Q-code b4`) together with `categories=["it"]` or `["general","it"]`; Chinese community questions can use Chinese keywords. `cnbing` and `360search` belong to both `general` and `it`, so `categories=["it"]` includes those Chinese engines plus GitHub/Stack Overflow technical engines.
- Optional two-stage content enrichment: `content="none"|"highlight"|"full"` (default `none`), `content_chars`, `content_top_k`. `highlight` fetches the top N results (default 5) over static HTTP with readability main-content extraction/cleaning and truncates to `content_chars` (default 800); `full` returns cleaned full-page Markdown for the top N results (default 3, default cap 12000 chars) and only falls back to Obscura rendering when static HTTP content is missing or a JS shell. When enabled each matched `SearchResult` gains an optional `content` field; the default `none` response is unchanged. Content mode/chars/top_k are part of the cache key.
- Dedupe normalizes URLs (fragment, `www.`, trailing `/`) and arXiv versions (`1707.01378` vs `1707.01378v1`), keeping the highest-scoring result and counting merged entries in `duplicates`.
- Relevance reranking combines BM25 (title-weighted over title/snippet/URL) with query-term coverage, exact-phrase bonuses and ASCII model/brand bonuses; results without any meaningful query-term match (or missing a distinctive model term such as `MI50`, `X99`, `rb`) are dropped and counted in `diagnostics.dropped.low_relevance`. Chinese queries use CJK bigrams as BM25 terms.
- Cached payloads carry a quality version marker, so ranking/engine policy upgrades invalidate old cache entries and trigger a fresh search.
- A safety layer removes adult/porn domains and keywords plus gambling/scam spam (`dropped.adult`) and labeled ads, sponsored content or ad-redirect domains (`dropped.ad`); `safesearch` defaults to `2` (strict). Pass `safesearch: 0` to disable adult/spam filtering for intentional queries (Bing `adlt` maps `0/1/2` to off/moderate/strict), or `1` to filter adult/spam only; ad filtering remains enabled at every level.
- Results without any meaningful query-term match or missing a distinctive model term such as `MI50`/`X99`/`rb` are dropped and counted in `dropped.low_relevance`.
- `applied_filters` only contains filters truly enforced for the selected engines; unsupported filters appear only in `unsupported_filters` with diagnostics details. `time_range` drops out-of-range and date-unknown results and records both counts.
- Cache entries store diagnostics, engine stats and warnings and are returned verbatim on hit (`cache_status: "hit"`, `from_cache: true`, warnings preserved). Batch partial hits use `cache_status: "mixed"` with per-query statuses.
- Similar cache hits emit an incremental `partial` event with cached results, then refresh from upstream and supplement with de-duplicated cached results (up to 20) before `done`.

SSE events (15s `: ping` heartbeat):

- `start`: `{"type":"start","queries":[...]}`
- `plan`: `{"type":"plan","query_index":0,"selected_engines":[...],"unsupported_filters":[...]}`
- `engine`: `{"type":"engine","query_index":0,"name":"bing","status":"ok","ms":812,"returned":10}`
- `partial` (optional): `{"type":"partial","query_index":0,"results":[...]}`
- `error`: `{"type":"error","code":"...","message":"..."}`
- `done`: full unified final response (exactly the same payload as a non-stream response).

MCP `POST /mcp` single `web_search` tool calls always respond with SSE (`event: message` JSON-RPC frames); other MCP methods remain JSON-RPC. `fetch_page` returns structured JSON (see below).

### `fetch_page`

`fetch_page` / `POST /fetch` accept `url` (string, array, or objects `{url,max_chars,max_tokens,method,render}`), `max_chars` (default `12000`, global integer/array/per-URL override, clamped 500–50000), `max_tokens` (optional), `method`, and `mode` (alias of method). Supported methods: `auto` (default; static HTTP then Obscura when content is missing/JS-only), `http` (static HTTP only), `obscura` (force resident Obscura rendering; `render=true` is a compatibility alias), `read_page` (native RustXNG readable-text extraction), `scrape_page` (native RustXNG structure-preserving Markdown), and `parallel`/`firecrawl`/`context` (Parallel/Firecrawl/Context.dev MCP page readers). Cache entries are method-specific.

Response is structured JSON:

`{ "results": [ { "url", "status": "ok|error", "http_status", "title", "markdown", "method", "cache_status", "requires_js", "warning", "cached_at", "content_type", "proxy_port", "proxy_route", "max_chars", "truncated", "ms", "error_code", "message" } ], "batch_total_ms": 0 }`

- Each URL succeeds or fails independently; failures use `status: "error"`, `error_code`, `message`, `ms`. `proxy_route` records the actual route: native RustXNG methods report `RustXNG 直连`, MCP methods report `Parallel MCP`/`Firecrawl MCP`/`Context.dev MCP`.
- `truncated` is a boolean field, not just prose. Optional `max_tokens` (global integer, per-URL array, or object item) applies a strict approximate token budget per URL.
- `read_page`/`scrape_page` use RustXNG's native page-reading pipeline through five direct no-proxy instances (4 concurrent each, 20 total). RustXNG refuses page reads when proxies are configured (its SSRF destination validation requires direct connections), so these are isolated from the proxied search instance.
- Before Markdown conversion the fetch pipeline strips `script/style/noscript/nav/header/footer/aside/form/dialog/template/svg/canvas/iframe` chrome to reduce boilerplate noise.
- `auto` tries HTTP first and only renders when valid content is missing (`render_timeout_ms` default `8000`), avoiding 30s blocking waits; `obscura` uses 20 resident render workers for 20 concurrent renders.
- Batch fetch runs concurrently (up to 20 URLs per request, `FETCH_CONCURRENCY=20` default across Obscura/scrape/read/MCP methods), returns per-URL `ms` and `batch_total_ms`.

### `browser`

Drive the shared resident Obscura MCP browser session. Actions include:

`navigate`, `snapshot`, `markdown`, `click`, `fill`, `type`, `press_key`, `select_option`, `evaluate`, `wait_for`, `wait_for_text`, `wait_for_function`, `links`, `interactive_elements`, `detect_forms`, `fill_form`, `scroll`, `extract`, `back`, `forward`, `reload`, `close`, `tab_new`, `tab_list`, `tab_switch`, `tab_close`, `get_cookies`, `set_cookie`, `clear_cookies`, `network_requests`, `console_messages`, `get_attribute`, `count`, `search`, `storage_state`, `set_storage_state`.

Action-specific fields can be passed directly (`url`, `ref`, `selector`, `value`, `text`, `expression`, `key`, `timeout`, `max_chars`, `wait_until`, `name`, `direction`, `amount`, `fields`) or via `arguments`. The browser session is stateful across calls and shared by all MCP clients; use `close` to reset it.

## Console and HTTP API

`GET /` serves the single-file console. API routes:

- `GET /healthz`
- `GET /cache/data`, `GET /cache/data/{key}`, `PATCH|DELETE /cache/data/{key}`, `POST /cache/data/{key}/refresh`
- `POST /cache/actions`, `GET /cache/export?format=json|csv`
- `GET /cache/fetches`, `GET /cache/logs`, `GET /cache/health`
- `GET|PUT /cache/settings`
- `GET|PUT|DELETE /cache/searxng/engines` (RustXNG engine compatibility endpoint)
- `GET|PUT /cache/proxy/subscriptions`, `POST /cache/proxy/subscriptions/refresh`, `GET /cache/proxy/groups`
- `POST /search`, `POST /fetch`

Mutating browser/API requests require a same-origin `Origin` header. The engine endpoint reads RustXNG `/config`, merges the bundled RustXNG engine catalog (178 entries: enabled defaults plus optional disabled engines such as Bing, in the `websearch-core` crate), persists overrides in `searxng-engine-overrides.json`, triggers a supervised RustXNG restart via a marker file, and reports apply status. `deploy/settings.yml` uses a low-QPS, anti-ban configuration:

- Default `general` uses `cnbing`, an XPath-based `360search`, `wikipedia`, `doc catalog` (the new RustXNG 1.4.1 official documentation catalog engine) and the Exa/Parallel/Firecrawl/Context downstream MCP providers; `categories=["it"]` selects `cnbing`, `360search`, `github`, `stack overflow`, `doc catalog` (5, plus the 4 downstream providers); `categories=["science"]` selects `arxiv`, `crossref`, `semantic scholar`, `pubmed` (4); `categories=["packages"]` selects `crates.io`, `npm`, `pypi`, `packagist` (4).
- Engines blocked/rate-limited by the current egress IP (`duckduckgo`, `brave`, `mojeek`, `yandex`, `qwant`, `quark`) stay enabled but move to the `web` category, so default queries do not repeatedly trigger CAPTCHAs; they are queried only with explicit `categories=["web"]` or `engines=[...]`.
- Disabled noise: `mdn`, `wiby`, `mwmbl`, Wikipedia entities/any-words, `wikidata`, `wikispecies`, `repology`, `europepmc`, `hex`, `rubygems`, `e-gov laws`, `www.bing.com`. RustXNG 1.4.1 removed the old built-in `baidu`/`sogou`/`360search` engine types, so `360search` is now a custom XPath engine and `baidu`/`sogou` are no longer configured.
- Anti-ban settings: `search.timeout_limit=3.0`; `ban_time_on_fail=300`, `max_ban_time_on_fail=3600`; `suspended_times` suspend CAPTCHA/Access denied for 7200s, Too many requests for 1800s, Timeout for 300s; `outgoing.host_spacing_ms=1200` with 1800ms for Bing/360/Sogou and 3000ms for sensitive hosts; `outgoing.retries=0` so failed requests are never immediately retried. Service-side `SEARCH_CONCURRENCY=2` caps concurrency and `SEARCH_MIN_INTERVAL_MS=1000` spaces upstream starts; the breaker uses reason-aware cooldowns (CAPTCHA/denied 1 hour+, timeout 180s+, max 6 hours) and respects RustXNG's remaining suspension time.
- Long cache reuse is default (720h TTL), so repeated queries hit cache instead of upstream. If a Brave Search API key is configured later, prefer the official API engine to avoid spending IP reputation.
- RustXNG 1.4.1 has no working Google/Startpage/Reddit/YouTube/ArchWiki engine type, and those pages require JS or hit anti-bot challenges through the proxy. `safesearch` is enforced by the service-side content filter across all results.

## Storage backends and backups

The storage layer supports two interchangeable backends selected at startup:

1. **PostgreSQL** — enabled when `DATABASE_URL` (or `PG*` variables) is set. If the target database does not exist, the service connects to the `postgres` maintenance database and creates it automatically, then bootstraps tables with `CREATE TABLE IF NOT EXISTS`. Multiple instances can share the database.
2. **SQLite** — enabled when no `DATABASE_URL` is set. It is the zero-dependency embedded default with WAL mode.

Both backends store the same tables: `search_cache`, `cache_hit_events`, `cache_miss_events`, `fetch_cache`, `fetch_events`, `engine_health`, `service_logs` and `meta`. JSON payloads/filters are stored as TEXT for consistent serialization between backends.

Backups:

- SQLite: `VACUUM INTO` backups in `<database-dir>/backups/`; retention controlled by `SEARCH_CACHE_BACKUP_HOURS` and `SEARCH_CACHE_BACKUP_KEEP`.
- PostgreSQL: automatic file backups are skipped; use database-native backups (`pg_dump`, PITR or your managed PostgreSQL tooling).

## Logging and health

- Service logs are emitted as JSON to stdout and written asynchronously to the `service_logs` SQLite table.
- Logs never contain full search queries or fetched URLs; search/fetch correlation uses short hashes.
- `GET /healthz` checks SQLite, RustXNG liveness, the Obscura binary, resident Obscura endpoints (TCP probe) and disk usage. HTTP 200 means the database is available (`ok` or `degraded`); 503 means the database is unavailable.
- The container health check runs `websearch-mcp --healthcheck`.

## Operations

```bash
cd deploy
docker compose ps
docker compose logs -f
docker compose down
```

- Console: `http://<host>:50053/`
- MCP: `http://<host>:50053/mcp`
- Health: `http://<host>:50053/healthz`

The data volume is `websearch-data` mounted at `/data`. The previous Python/DuckDB runtime is no longer used; existing DuckDB data is not migrated automatically. The new service creates `/data/mcp/search.sqlite3` on first start, so it is safe to keep the old database files for archive/reference.

Do not expose the MCP port directly to the public internet unless authentication and a trusted reverse proxy are configured.

## Development

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --workspace
cargo clippy --workspace --all-targets
cargo test --workspace

cd frontend
npm install
npm run build
```

For a local source run, start RustXNG and at least the Obscura MCP services (`obscura mcp --http --host 127.0.0.1 --port 3000 --stealth --proxy ...`, renderer workers on `3100+`), then run:

```bash
PORT=8000 \
SEARCH_CACHE_DB=./data/search.sqlite3 \
RUSTXNG_URL=http://127.0.0.1:29483 \
OBSCURA_MCP_URL=http://127.0.0.1:3000/mcp \
OBSCURA_RENDER_URLS=http://127.0.0.1:3100/mcp,http://127.0.0.1:3101/mcp \
OBSCURA_RENDER_PROXIES=http://127.0.0.1:7890,http://127.0.0.1:7890 \
MCP_CONSOLE_HTML=./frontend/dist/index.html \
cargo run -p websearch-server
```

### Notes and roadmap

- The static HTTP fetcher uses `wreq` with Chrome136 TLS/JA3/JA4 and HTTP/2 fingerprint emulation (including browser headers and negotiated GREASE cipher/extension profiles), replacing the previous rustls/reqwest fingerprint gap. Protected pages that still require JavaScript execution fall back to the resident Obscura browser only when static content is missing/invalid, with the independent `RENDER_TIMEOUT_MS=8000` budget.
- RustXNG provider availability and ranking quality differ from SearXNG; test your required engines and languages before replacing a SearXNG deployment.
- Planned upgrades: richer cache analytics and additional browser emulation profiles.
- Upstream binaries remain under their own licenses: Obscura (Apache-2.0), RustXNG (AGPL-3.0-or-later).
