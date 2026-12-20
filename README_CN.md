# WebSearch

[English](README.md) | 简体中文

![WebSearch 介绍页](docs/screenshots/landing.png)

面向 AI Agent 的自托管搜索与网页读取服务：Rust MCP 服务集成 RustXNG 元搜索、常驻 Obscura 浏览器渲染、SQLite / PostgreSQL 缓存和单文件可观测控制台，全部运行在一个容器中。

## 架构

```text
                       ┌─────────────────────────────────────────┐
  MCP 客户端 ─────────▶│  websearch-mcp (Rust / Axum) :8000      │
  浏览器控制台 ───────▶│  • /mcp  web_search / fetch_page / ...  │
                       │  • /cache/*  控制台 JSON API            │
                       └───────┬─────────────────┬───────────────┘
                               │                 │
                     ┌─────────▼──────┐  ┌───────▼──────────────┐
                     │ RustXNG :29483 │  │ Obscura MCP HTTP     │
                     │ 元搜索 API     │  │ :3000 浏览器会话     │
                     └────────────────┘  │ :3100+ 渲染 worker   │
                                         └──────────────────────┘
                               │
                     ┌─────────▼──────────────────────────────┐
                     │ 存储后端                               │
                     │ 默认 SQLite，或通过 DATABASE_URL 使用  │
                     │ PostgreSQL                             │
                     └────────────────────────────────────────┘
```

容器由 `websearch-supervisor` 统一管理，负责启动、监控和自动重启：

| 进程 | 监听地址 | 作用 |
|---|---|---|
| RustXNG | `127.0.0.1:29483` | 元搜索与多引擎结果聚合 |
| Obscura 浏览器 MCP | `127.0.0.1:3000/mcp` | 供 `browser` 使用的常驻浏览器会话 |
| Obscura 渲染 worker | `127.0.0.1:3100/mcp` 起 | 供 `fetch_page` 使用的常驻 JS 渲染池 |
| websearch-mcp | `0.0.0.0:8000` | MCP 接口、控制台 API、健康检查和单文件控制台 |

容器对外只暴露服务端口 `8000`，Compose 将其映射为宿主机 `50053`。

## 工程目录

```text
.
├── Cargo.toml                    # Rust workspace
├── crates/
│   ├── core/                     # 配置、模型、运行时设置、排序、安全校验、日志
│   ├── storage/                  # SQLite 仓储：搜索/抓取缓存、日志、健康统计、备份
│   ├── search/                   # RustXNG 客户端与搜索缓存编排
│   ├── fetch/                    # 静态 HTTP 抓取、HTML→Markdown、Obscura 客户端与渲染池
│   ├── server/                   # Axum 应用：MCP JSON-RPC、控制台 API、健康检查、日志写入
│   ├── supervisor/               # 进程守护、RustXNG 配置生成与引擎重启
│   └── downloader/               # 构建期校验并下载 Obscura / RustXNG
├── frontend/                     # React + TypeScript + Tailwind 单文件控制台
├── deploy/
│   ├── Dockerfile                # 多阶段 Rust 构建 + 精简 Debian 运行时
│   ├── compose.yaml
│   ├── settings.yml              # RustXNG 基础配置
│   └── fetch-binary.sh           # 无 Python 的上游二进制下载与校验脚本
├── docs/screenshots/
├── .env.example
├── README.md
└── README_CN.md
```

### 各 crate 职责

- **`websearch-core`**：环境配置、领域模型、运行时设置持久化、URL 规范化、BM25/模糊匹配工具、SSRF/域名校验、结构化日志。
- **`websearch-storage`**：`Store` trait 与两套适配器：`sqlite.rs`（零依赖嵌入式默认实现）和 `postgres.rs`（基于 `tokio-postgres`，通过 `DATABASE_URL` / `PG*` 配置）。建表、CRUD、缓存统计、日志、健康指标和元数据均由同一接口抽象。
- **`websearch-search`**：RustXNG HTTP 客户端和搜索编排：精确/相似/过期缓存、TTL 策略、上游健康记录、多查询合并。
- **`websearch-fetch`**：带浏览器指纹模拟的静态 HTTP 抓取（`wreq` Chrome136 TLS/HTTP2 指纹模拟与代理轮换）、HTML/JS 空壳检测、Markdown 转换、常驻 Obscura JSON-RPC 客户端、渲染 worker 池。
- **`websearch-server`**：MCP Streamable HTTP（`/mcp`）、工具定义与分发、控制台 API、健康检查、CORS、单文件控制台、日志异步写库、SQLite 周期备份。
- **`websearch-supervisor`**：拉起并守护 RustXNG 与 Obscura 进程，解析稳定的 Obscura 代理，生成带引擎覆盖的 RustXNG 配置，处理引擎重启请求，收到 `SIGTERM` 时清理子进程。

## 快速开始

### 构建控制台

```bash
cd frontend
npm ci
npm run build        # 生成 frontend/dist/index.html
```

### 构建并启动一体化容器

```bash
cp .env.example .env    # 按需配置代理、CORS 等
cd deploy
docker compose up -d --build
```

启动后：

- 控制台与介绍页：`http://<host>:50053/`
- MCP 接口（Streamable HTTP）：`http://<host>:50053/mcp`
- 健康检查：`http://<host>:50053/healthz`

镜像阶段通过 `deploy/fetch-binary.sh` 下载并校验 Obscura 与 RustXNG 二进制，不依赖 Python。构建参数：

| 构建参数 | 默认值 | 说明 |
|---|---|---|
| `BINARY_DOWNLOAD_PROXY` | 空 | 构建阶段下载上游二进制的 HTTP 代理 |
| `OBSCURA_VERSION` | `0.2.9` | 固定的 Obscura 版本 |
| `RUSTXNG_VERSION` | `0.70.1` | 固定的 RustXNG 版本 |
| `OBSCURA_BASE_URL` | GitHub Releases | Obscura 下载镜像地址 |
| `RUSTXNG_BASE_URL` | GitHub Releases | RustXNG 下载镜像地址 |

示例：

```bash
docker compose build \
  --build-arg BINARY_DOWNLOAD_PROXY=http://<proxy>:<port> \
  --build-arg RUSTXNG_BASE_URL=https://<mirror>/RustXNG/RustXNG/releases/download
```

## 环境变量

| 变量 | 默认值 | 说明 |
|---|---|---|
| `DATABASE_URL` | 空 | PostgreSQL 连接串，例如 `postgres://root:root@192.168.1.30:5432/websearch`；留空时使用 SQLite。也可用 `PGHOST`、`PGPORT`、`PGUSER`、`PGPASSWORD`、`PGDATABASE` |
| `SEARCH_CACHE_DB` | `/data/mcp/search.sqlite3` | SQLite 数据库路径（同时作为设置/覆盖文件目录锚点） |
| `MCP_CONSOLE_HTML` | `/opt/websearch/index.html` | 单文件控制台路径 |
| `PORT` | `8000` | HTTP/MCP 监听端口 |
| `RUSTXNG_URL` | `http://127.0.0.1:29483` | RustXNG 地址 |
| `OBSCURA_BIN` | `/opt/obscura/obscura` | Obscura 可执行文件路径 |
| `OBSCURA_MCP_URL` | 空（supervisor 注入） | 常驻 Obscura 浏览器会话地址 |
| `OBSCURA_RENDER_URLS` | 空（supervisor 注入） | 渲染 worker MCP 地址，逗号分隔 |
| `OBSCURA_RENDER_PROXIES` | 空（supervisor 注入） | 与渲染 worker 对齐的代理标签 |
| `OUTBOUND_PROXY` | 空 | 默认出站代理，同时供 RustXNG 使用 |
| `FETCH_PROXIES` | 空 | 静态 HTTP 抓取代理轮换列表 |
| `OBSCURA_PROXY` | 空 | Obscura 代理或逗号分隔列表；默认使用 `OUTBOUND_PROXY`，否则从第一个抓取代理推导 HTTP `7890` |
| `FETCH_TIMEOUT` | `20` | 静态抓取超时（秒） |
| `FETCH_PROXY_TIMEOUT` | `2` | 单代理静态抓取超时（秒） |
| `FETCH_CONCURRENCY` | `8` | 最大并发抓取数 |
| `MAX_FETCH_BYTES` | `5000000` | 静态抓取响应体上限 |
| `MAX_TEXT_CHARS` | `20000` | 默认 Markdown 返回字符上限 |
| `RENDER_ENABLED` | `1` | 是否启用 Obscura 渲染 |
| `RENDER_TIMEOUT_MS` | `8000` | HTTP 内容无效/缺失后的独立渲染超时（毫秒） |
| `RENDER_CONCURRENCY` | `2` | 常驻 Obscura 渲染 worker 数量（1–4） |
| `MCP_CORS_ORIGINS` | localhost 列表 | 允许的 CORS 来源，逗号分隔 |
| `MCP_LOG_LEVEL` | `INFO` | 日志级别 |
| `MCP_LOG_RETENTION_DAYS` | `30` | 日志保留天数；`0` 关闭按时间清理 |
| `MCP_LOG_MAX_ROWS` | `100000` | 日志最大行数；`0` 关闭按行数清理 |
| `SEARCH_CACHE_BACKUP_HOURS` | `24` | SQLite 备份间隔（小时）；`0` 关闭 |
| `SEARCH_CACHE_BACKUP_KEEP` | `7` | 备份保留文件数 |

运行时设置（TTL 规则、过期兜底、抓取缓存时长、模糊阈值、代理和域名规则）保存在数据库同目录的 `runtime-settings.json`，可在控制台修改并立即生效。

## MCP 工具

MCP 接口为 `/mcp`（Streamable HTTP，无状态 JSON-RPC），支持 `initialize`、`ping`、`tools/list`、`tools/call`。单条 `web_search` 调用始终返回 SSE（`event: message` 的 JSON-RPC 帧）：可能先收到缓存预览通知（提供 `_meta.progressToken` 时为 `notifications/progress`，否则为 `notifications/web_search`），随后同一流返回最终 JSON-RPC 工具结果；其他 MCP 方法仍返回普通 JSON-RPC 响应。

### `web_search`

支持单条查询或最多 `MAX_CONCURRENT_QUERIES=5` 条并发查询（超过会截断并告警）。HTTP 搜索接口统一为 `POST /search`，只使用 SSE；旧 JSON 和备用搜索路径已移除。

统一最终响应（同时作为 SSE `done` 事件 payload）：

- 始终包含：`queries`、`requested_filters`、`applied_filters`、`unsupported_filters`、`per_query`、`results`、`page_size`、`has_more`、`total_available`、`engines`、`duplicates`、`diagnostics`、`timings`（`cache_ms`/`rustxng_ms`/`total_ms`）、`cache_status`、`stale`、`from_cache`、`warnings`。
- 每条结果始终包含 `query_index`、`rank`、`score`、`title`、`url`、`snippet`、`engine`、`engines`、`published_date`（`YYYY-MM-DD` 或 `null`）。结果按 `(query_index, rank)` 排序；每个查询的 `rank` 从 1 开始，score 仅在同一查询内可比。
- `per_query[i]` 包含 `query_index`、`query`、`result_count`、`timings`、`diagnostics`、`warnings`、`cache_status`、`stale`（及可选 `error`）。
- `diagnostics.code` 取值：`ok`、`no_match`、`filtered_out`、`all_engines_failed`、`rate_limited`、`unsupported_combination`、`empty_query`；结果为空时绝不为 `ok`。`diagnostics.dropped` 分别统计 `outside_time_range`、`unknown_date`、`duplicate`、`unsupported_filter`；`engines_failed` 列出失败引擎；`unsupported_filters` 对每个不支持的过滤条件给出说明。
- `engines` 包含 `requested`、`selected`、`succeeded`、`contributed` 和 `stats`（`name`、`status`=`ok|timeout|error|rate_limited|skipped`、`ms`、`returned`、`kept`）。
- 可选的 `max_tokens` 会按估算 Token 预算裁剪响应结果，超出部分从末尾移除并附带告警；若全部被裁剪则 diagnostics 置为 `filtered_out`。
- 去重时会规范化 URL（去 fragment、`www.`、尾部 `/`）和 arXiv 版本号（`1707.01378` 与 `1707.01378v1` 视为同一篇），保留分数最高的结果，合并数量计入 `duplicates`。
- `applied_filters` 只包含真正生效的过滤条件；不支持的条件只出现在 `unsupported_filters` 并在 diagnostics 中说明。`time_range` 会丢弃超范围和无日期结果并分别计数。
- 缓存条目连同 diagnostics、引擎统计和 warnings 一起存储，命中时原样返回（`cache_status: "hit"`、`from_cache: true`，不清空 warnings）。批量部分命中使用 `cache_status: "mixed"`，并在每个 `per_query[i]` 给出各自状态。
- 相似缓存命中先发 `partial` 增量缓存结果，再向后端搜索刷新并追加去重后的缓存补充结果（最多 20 条），最后发 `done`。

SSE 事件（每 15 秒发送 `: ping` 心跳）：

- `start`：`{"type":"start","queries":[...]}`
- `plan`：`{"type":"plan","query_index":0,"selected_engines":[...],"unsupported_filters":[...]}`
- `engine`：`{"type":"engine","query_index":0,"name":"bing","status":"ok","ms":812,"returned":10}`
- `partial`（可选）：`{"type":"partial","query_index":0,"results":[...]}`
- `error`：`{"type":"error","code":"...","message":"..."}`
- `done`：与非流式响应完全一致的统一最终响应。

MCP `POST /mcp` 的单条 `web_search` 始终返回 SSE（`event: message` JSON-RPC 帧）；其他 MCP 方法保持 JSON-RPC。`fetch_page` 返回结构化 JSON（见下）。

### `fetch_page`

`fetch_page` / `POST /fetch` 接收 `url`（字符串、数组或对象 `{url,max_chars,render}`）、`max_chars`（默认 `12000`，支持全局整数/数组/按 URL 覆盖，范围 500–50000）、可选 `max_tokens` 和 `render`。

返回结构化 JSON：

`{ "results": [ { "url", "status": "ok|error", "http_status", "title", "markdown", "method", "cache_status", "requires_js", "warning", "cached_at", "content_type", "proxy_port", "max_chars", "truncated", "ms", "error_code", "message" } ], "batch_total_ms": 0 }`

- 每个 URL 独立成功或失败；失败项返回 `status: "error"`、`error_code`、`message`、`ms`。
- 截断状态使用布尔字段 `truncated: true`。可选 `max_tokens`（全局整数、按 URL 数组或对象字段）按 URL 严格限制估算 Token 预算。
- HTML 转 Markdown 前会额外剥离 `script/style/noscript/nav/header/footer/aside/form/dialog/template/svg/canvas/iframe` 等常见站点杂码，减少导航栏和广告噪音。
- 抓取策略先 HTTP，拿不到有效正文才 render（`render_timeout_ms` 默认 `8000`），避免像 excalidraw 那样卡满 30 秒。
- 批量抓取并发执行（单次最多 10 个 URL，默认并发上限 `FETCH_CONCURRENCY=8`），返回每个 URL 的 `ms` 和 `batch_total_ms`。

### `browser`

通过常驻 `obscura mcp --http` 浏览器会话执行常用动作：

`navigate`、`snapshot`、`markdown`、`click`、`fill`、`type`、`press_key`、`select_option`、`evaluate`、`wait_for`、`wait_for_text`、`wait_for_function`、`links`、`interactive_elements`、`detect_forms`、`fill_form`、`scroll`、`extract`、`back`、`forward`、`reload`、`close`、`tab_new`、`tab_list`、`tab_switch`、`tab_close`、`get_cookies`、`set_cookie`、`clear_cookies`、`network_requests`、`console_messages`、`get_attribute`、`count`、`search`、`storage_state`、`set_storage_state`。

动作字段可直接传（`url`、`ref`、`selector`、`value`、`text`、`expression`、`key`、`timeout`、`max_chars`、`wait_until`、`name`、`direction`、`amount`、`fields`），也可通过 `arguments` 传入。浏览器会话跨调用保持，并由所有 MCP 客户端共享；调用 `close` 可重置。

## 控制台与 HTTP API

`GET /` 返回单文件控制台。API 路由：

- `GET /healthz`
- `GET /cache/data`、`GET /cache/data/{key}`、`PATCH|DELETE /cache/data/{key}`、`POST /cache/data/{key}/refresh`
- `POST /cache/actions`、`GET /cache/export?format=json|csv`
- `GET /cache/fetches`、`GET /cache/logs`、`GET /cache/health`
- `GET|PUT /cache/settings`
- `GET|PUT|DELETE /cache/searxng/engines`（兼容 RustXNG 引擎管理接口）
- `POST /search`、`POST /fetch`

修改类接口要求同源 `Origin` 请求头。引擎接口读取 RustXNG `/config`，并合并内置的 RustXNG 引擎目录（共 178 项，包含默认启用引擎和 Bing 等可选禁用引擎，位于 `websearch-core` crate），将覆盖写入 `searxng-engine-overrides.json`，通过标记文件通知 supervisor 重启 RustXNG，并报告应用状态。`deploy/settings.yml` 默认启用了 Bing。

## 存储后端与备份

存储层支持两个可切换后端，在启动时根据配置选择：

1. **PostgreSQL**：设置 `DATABASE_URL`（或 `PG*` 变量）时启用。目标数据库不存在时会自动连接 `postgres` 维护库创建数据库，再执行 `CREATE TABLE IF NOT EXISTS` 初始化表结构；多个实例可共享同一数据库。
2. **SQLite**：未设置 `DATABASE_URL` 时启用，零外部依赖、开启 WAL 模式，适合单容器自包含部署。

两套后端保存相同的表：`search_cache`、`cache_hit_events`、`cache_miss_events`、`fetch_cache`、`fetch_events`、`engine_health`、`service_logs` 和 `meta`；JSON 字段统一以 TEXT 序列化存储，保证行为一致。

备份：

- SQLite：通过 `VACUUM INTO` 定期写入数据库同目录的 `backups/`，保留策略由 `SEARCH_CACHE_BACKUP_HOURS` 和 `SEARCH_CACHE_BACKUP_KEEP` 控制。
- PostgreSQL：跳过自动文件备份，建议使用数据库原生备份（`pg_dump`、PITR 或托管 PostgreSQL 工具链）。

## 日志与健康检查

- 服务日志以 JSON 输出到 stdout，并异步写入 SQLite `service_logs` 表。
- 日志不记录完整搜索词和 URL，搜索/抓取使用短哈希关联。
- `GET /healthz` 检查 SQLite、RustXNG、Obscura 二进制、常驻 Obscura 端口和磁盘占用；数据库可用时返回 HTTP 200（`ok` 或 `degraded`），不可用时返回 503。
- 容器健康检查执行 `websearch-mcp --healthcheck`。

## 运维

```bash
cd deploy
docker compose ps
docker compose logs -f
docker compose down
```

- 控制台：`http://<host>:50053/`
- MCP：`http://<host>:50053/mcp`
- 健康检查：`http://<host>:50053/healthz`

数据卷为 `websearch-data`，挂载到容器 `/data`。旧 Python/DuckDB 实现已移除，现有 DuckDB 数据不会自动迁移；新服务首次启动会创建 `/data/mcp/search.sqlite3`，旧数据库文件可保留归档。

除非配置认证和可信反向代理，否则不要把 MCP 端口直接暴露到公网。

## 开发

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --workspace
cargo clippy --workspace --all-targets
cargo test --workspace

cd frontend
npm install
npm run build
```

本地源码运行需先启动 RustXNG 和 Obscura MCP 服务（浏览器会话 3000，渲染 worker 3100+），然后执行：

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

### 说明与后续方向

- 静态抓取使用 `wreq` 进行 Chrome136 的 TLS/JA3/JA4 与 HTTP/2 指纹模拟（包含浏览器请求头、GREASE 密码套件与扩展特征），已补齐原先 rustls/reqwest 的 TLS 指纹缺口。仍依赖 JavaScript 执行的页面才在静态内容缺失/无效时回退常驻 Obscura 浏览器，并受独立的 `RENDER_TIMEOUT_MS=8000` 预算限制。
- RustXNG 的引擎覆盖和结果排序与 SearXNG 存在差异，替换前需实测所需引擎和语言结果。
- 后续计划：更丰富的缓存分析与更多浏览器指纹配置。
- 上游二进制遵循各自许可证：Obscura（Apache-2.0）、RustXNG（AGPL-3.0-or-later）。
