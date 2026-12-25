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
| RustXNG | `127.0.0.1:29483` | 元搜索与多引擎结果聚合（经 meow-rs 代理） |
| RustXNG 直连抓取池 | `127.0.0.1:29486`–`29490` | 5 个无代理直连实例，供原生 `read_page`/`scrape_page` 使用（每实例 4 并发，共 20） |
| RustXNG 直连 research | `127.0.0.1:29491` | 无代理直连实例，供 `mode="research"` 多步检索与网页读取 |
| Obscura 浏览器 MCP | `127.0.0.1:3000/mcp` | 供 `browser` 使用的常驻浏览器会话 |
| Obscura 渲染 worker | `127.0.0.1:3100/mcp` 起（共 20 个） | 供 `fetch_page` 使用的常驻 JS 渲染池，支持 20 路并发 |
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
| `RUSTXNG_VERSION` | `1.4.1` | 固定的 RustXNG 版本 |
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
| `OUTBOUND_PROXY` | 空 | 手动/旧式出站代理；配置 `PROXY_SUBSCRIPTIONS` 后由 supervisor 自动覆盖为本地 Rust 代理核心端口 |
| `FETCH_PROXIES` | 空 | 静态 HTTP 抓取代理列表；配置 `PROXY_SUBSCRIPTIONS` 后自动覆盖为本地 Rust 代理核心端口 |
| `OBSCURA_PROXY` | 空 | Obscura 代理或逗号分隔列表；默认使用 `OUTBOUND_PROXY`，否则从第一个抓取代理推导 HTTP `7890` |
| `PROXY_SUBSCRIPTIONS` | 空 | 独立导入的机场订阅列表（`名称=URL` 或裸 URL，逗号/换行分隔）；设置后启用内置 Rust 代理核心 |
| `PROXY_CORE_BIN` | `/opt/meow/meow` | Rust 代理核心可执行文件（meow-rs）路径 |
| `PROXY_CORE_PORT` | `29484` | 本地 Rust 代理核心监听端口（仅绑定 127.0.0.1） |
| `PROXY_CORE_DATA_DIR` | `/data/mcp/proxy-core` | 代理核心生成配置、订阅缓存与 provider 数据目录 |
| `EXA_ENABLED` | `true` | 是否启用 Exa 下游搜索；默认使用 Exa 免费无 Key MCP（`web_search_exa`），结果作为 `engine: "exa"` 合并排序 |
| `EXA_MCP_URL` | `https://mcp.exa.ai/mcp` | Exa hosted MCP 地址（免费限速；可替换为 EU 端点） |
| `EXA_PROXY` | 空 | 可选 Exa MCP 请求代理（如 `http://127.0.0.1:29484`）；默认直接连接官方 API 端点 |
| `EXA_API_KEY` | 空 | 可选 Exa API Key；设置后以 `x-api-key` 转发以使用账户额度 |
| `EXA_NUM_RESULTS` | `8` | 每次 Exa 搜索返回结果数（1–20） |
| `EXA_TIMEOUT_MS` | `8000` | Exa MCP 单次请求超时（毫秒） |
| `EXA_MIN_INTERVAL_MS` | `2000` | 两次 Exa 请求的最小间隔（毫秒），避免触发免费限速 |
| `PARALLEL_ENABLED` / `FIRECRAWL_ENABLED` / `CONTEXT_ENABLED` | `true` | 是否启用免 Key 的 Parallel、Firecrawl、Context.dev 下游 MCP（同时作为搜索虚拟引擎 `parallel`/`firecrawl`/`context` 与抓取 method） |
| `PARALLEL_MCP_URL` / `FIRECRAWL_MCP_URL` / `CONTEXT_MCP_URL` | 官方 hosted MCP 地址 | 分别为 `https://mcp.parallel.ai/mcp`、`https://mcp.firecrawl.dev/v2/mcp`、`https://mcp.context.dev/mcp` |
| `PARALLEL_PROXY` / `FIRECRAWL_PROXY` / `CONTEXT_PROXY` | 空 | 可选独立 MCP 请求代理；默认直连 |
| `PARALLEL_NUM_RESULTS` / `FIRECRAWL_NUM_RESULTS` / `CONTEXT_NUM_RESULTS` | `8` | 每个下游 MCP 每次搜索最多返回结果数（1–20） |
| `PARALLEL_TIMEOUT_MS` / `FIRECRAWL_TIMEOUT_MS` / `CONTEXT_TIMEOUT_MS` | `8000` / `10000` / `10000` | 下游 MCP 搜索请求超时（毫秒） |
| `PARALLEL_MIN_INTERVAL_MS` / `FIRECRAWL_MIN_INTERVAL_MS` / `CONTEXT_MIN_INTERVAL_MS` | `2000` | 同一 MCP 两次请求的最小间隔（毫秒）；429/额度限制会冷却 60 秒 |
| `RUSTXNG_FETCH_URLS` | 5 个直连实例 `29486`–`29490` | 原生 `read_page`/`scrape_page` 使用的 RustXNG 直连实例（supervisor 自动注入） |
| `RUSTXNG_RESEARCH_URL` | `http://127.0.0.1:29491` | 原生 `research` 使用的 RustXNG 直连实例（supervisor 自动注入） |
| `RESEARCH_TIMEOUT_MS` | `135000` | 服务端等待 RustXNG research 的超时（毫秒） |
| `FETCH_TIMEOUT` | `20` | 静态抓取、原生 RustXNG 与 MCP 抓取请求超时（秒） |
| `FETCH_PROXY_TIMEOUT` | `2` | 单代理静态抓取超时（秒） |
| `FETCH_CONCURRENCY` | `20` | 最大并发抓取数（含 Obscura、RustXNG read/scrape、MCP 抓取） |
| `MAX_FETCH_BYTES` | `5000000` | 静态抓取响应体上限 |
| `MAX_TEXT_CHARS` | `20000` | 默认 Markdown 返回字符上限 |
| `RENDER_ENABLED` | `1` | 是否启用 Obscura 渲染 |
| `RENDER_TIMEOUT_MS` | `8000` | HTTP 内容无效/缺失后的独立渲染超时（毫秒） |
| `RENDER_CONCURRENCY` | `20` | 常驻 Obscura 渲染 worker 数量（1–20） |
| `SEARCH_CONCURRENCY` | `2` | 同时发往 RustXNG 的上游搜索并发上限（1–5），压低批量查询突发 |
| `SEARCH_MIN_INTERVAL_MS` | `1000` | 两次上游搜索启动的最小间隔（毫秒），配合 RustXNG host spacing 降低触发封禁概率 |
| `MCP_CORS_ORIGINS` | localhost 列表 | 允许的 CORS 来源，逗号分隔 |
| `MCP_LOG_LEVEL` | `INFO` | 日志级别 |
| `MCP_LOG_RETENTION_DAYS` | `30` | 日志保留天数；`0` 关闭按时间清理 |
| `MCP_LOG_MAX_ROWS` | `100000` | 日志最大行数；`0` 关闭按行数清理 |
| `SEARCH_CACHE_BACKUP_HOURS` | `24` | SQLite 备份间隔（小时）；`0` 关闭 |
| `SEARCH_CACHE_BACKUP_KEEP` | `7` | 备份保留文件数 |

运行时设置（TTL 规则、过期兜底、抓取缓存时长、模糊阈值、代理和域名规则）保存在数据库同目录的 `runtime-settings.json`，可在控制台修改并立即生效。

## 独立 Rust 代理核心（meow-rs）

WebSearch 不再依赖 mihomo 容器或其规则端口，而是在 supervisor 内直接管理一个独立的 Rust 代理核心 [meow-rs 0.33.3](https://github.com/meow-rs/meow-rs)（Clash/mihomo 兼容的 Rust 实现，支持 VLESS/REALITY、Hysteria2、Trojan、Shadowsocks、VMess 等订阅协议）：

- 在 `.env` 用 `PROXY_SUBSCRIPTIONS` 单独导入多个机场订阅，格式：逗号分隔的 `名称=订阅URL` 或裸 `订阅URL`（例如 `sub1=https://...,sub2=https://...`）；订阅地址只保存在 `.env`，不提交仓库。
- supervisor 启动时生成 `/data/mcp/proxy-core/config.yaml`，由 meow 自行下载/定时刷新订阅节点，并监听本地 `127.0.0.1:29484`（`PROXY_CORE_PORT`）。`OUTBOUND_PROXY`、`FETCH_PROXIES`、Obscura 代理全部由 supervisor 覆盖为这个本地核心端口，不保留本地代理兜底；核心启动失败时服务拒绝启动，避免回退直连。
- 生成的规则按域名做粘性分流，把不同引擎分到不同地区 `load-balance + consistent-hashing` 组（节点自动来自全部已导入订阅，新增订阅节点自动加入）：
  - `duckduckgo.com` → `search-sg`
  - `brave.com` / `search.brave.com` / `api.github.com` / `githubusercontent.com` → `search-jp`
  - `mojeek.com` / `qwant.com` / `crossref.org` / `crates.io` / `packagist.org` → `search-eu`
  - `yandex.com` / `startpage.com` / `stackoverflow.com` / `stackexchange.com` / `arxiv.org` / `semanticscholar.org` / `pubmed.ncbi.nlm.nih.gov` / `pypi.org` → `search-us`
  - `npmjs.com` / `npmjs.org` → `search-sg`
  - 中文引擎和国内站点（`cn.bing.com`、`so.com`、`sogou.com`、`baidu.com`、`*.cn` 等）走 `DIRECT`；其余抓取域名走 `search-default` 哈希负载均衡组。
- 订阅持久化在 `/data/mcp/proxy-core/subscriptions.json`，控制台「设置 → 抓取代理」支持订阅增删改/启停、节点数与更新时间查看、手动刷新，以及按分组查看各 IP 组的节点、存活状态、延迟、所属订阅和当前命中节点；保存后写入 `reload.request` 由 supervisor 自动重载 meow。meow 的只读控制 API 监听 `127.0.0.1:29485`（`PROXY_CORE_API_PORT`）。
- 同一域名固定哈希到同一节点以保持会话稳定，不同引擎分散到不同节点/订阅；`meow` 维护节点健康状态和订阅更新。`meow` 进程由 supervisor 拉起并在异常退出时自动重启，服务停止时一并清理。

## MCP 工具

MCP 接口为 `/mcp`（Streamable HTTP，无状态 JSON-RPC），支持 `initialize`、`ping`、`tools/list`、`tools/call`。单条 `web_search` 调用始终返回 SSE（`event: message` 的 JSON-RPC 帧）：可能先收到缓存预览通知（提供 `_meta.progressToken` 时为 `notifications/progress`，否则为 `notifications/web_search`），随后同一流返回最终 JSON-RPC 工具结果；其他 MCP 方法仍返回普通 JSON-RPC 响应。

### `web_search`

支持单条查询或最多 `MAX_CONCURRENT_QUERIES=5` 条并发查询（超过会截断并告警）。HTTP 搜索接口统一为 `POST /search`，只使用 SSE；旧 JSON 和备用搜索路径已移除。

统一最终响应（同时作为 SSE `done` 事件 payload）：

- 始终包含：`queries`、`requested_filters`、`applied_filters`、`unsupported_filters`、`per_query`、`results`、`page_size`、`has_more`、`total_available`、`engines`、`duplicates`、`diagnostics`、`timings`（`cache_ms`/`rustxng_ms`/`total_ms`）、`cache_status`、`stale`、`from_cache`、`warnings`；`mode="research"` 时额外包含可选 `research` 报告字段。
- 每条结果始终包含 `query_index`、`rank`、`score`、`title`、`url`、`snippet`、`engine`、`engines`、`published_date`（`YYYY-MM-DD` 或 `null`）。结果按 `(query_index, rank)` 排序；每个查询的 `rank` 从 1 开始，score 仅在同一查询内可比。
- `per_query[i]` 包含 `query_index`、`query`、`result_count`、`timings`、`diagnostics`、`warnings`、`cache_status`、`stale`（及可选 `error`）。
- `diagnostics.code` 取值：`ok`、`no_match`、`filtered_out`、`all_engines_failed`、`rate_limited`、`unsupported_combination`、`empty_query`；结果为空时绝不为 `ok`。`diagnostics.dropped` 分别统计 `outside_time_range`、`unknown_date`、`duplicate`、`unsupported_filter`、`low_relevance`、`adult`、`ad`；`engines_failed` 列出失败引擎；`unsupported_filters` 对每个不支持的过滤条件给出说明。
- `engines` 包含 `requested`、`selected`、`succeeded`、`contributed` 和 `stats`（`name`、`status`=`ok|timeout|error|rate_limited|skipped`、`ms`、`returned`、`kept`）。
- 可选的 `max_tokens` 会按估算 Token 预算裁剪响应结果，超出部分从末尾移除并附带告警；若全部被裁剪则 diagnostics 置为 `filtered_out`。
- 下游搜索模式：默认通过免 Key hosted MCP 接入 Exa（`web_search_exa`）、Parallel（`web_search`）、Firecrawl（`firecrawl_search`）、Context.dev（`search`），作为虚拟引擎 `exa`、`parallel`、`firecrawl`、`context` 与 RustXNG 并发检索后统一去重、相关度重排与缓存；各自有超时/最小间隔/结果数/启用开关，遇到 429 或额度限制会冷却 60 秒并自动跳过，不影响其他引擎。Context.dev 免 Key 搜索与默认参数抓取可用，部分额外抓取参数可能要求 OAuth/Key。
- `mode` 搜索模式：默认 `search` 使用上述增强管线；`mode="research"` 调用 RustXNG 原生 research（多子查询检索 + 网页读取），结果映射到统一的 `results`（每条带 `content`），并在 `research` 字段返回 `queries`、`report`、`llm_used`、`status`、`budget_usage` 等；可用 `research_depth`（1–3）、`research_max_queries`（1–10）、`research_max_sources`（1–50）调整。research 忽略 `categories`/`engines`/`time_range`/`language` 并给出 warning，仍执行服务端安全过滤；research 模式/参数参与缓存键。
- 查询建议：硬件/技术问题优先使用简洁英文关键词（如 `MI50 amber LED Instinct`、`X99 Q-code b4`）并配合 `categories=["it"]` 或 `["general","it"]` 限定引擎；中文社区问题可直接用中文关键词。`cnbing` 与 `360search` 同时归入 `general`、`it` 分类，`categories=["it"]` 也会包含这两个中文引擎以及 GitHub/Stack Overflow 等技术引擎。
- 可选两段式内容增强：`content="none"|"highlight"|"full"`（默认 `none`）、`content_chars`、`content_top_k`。`highlight` 对前 N 条结果（默认 5 条）走静态 HTTP 抓取 + readability 正文抽取/清洗，并截断到 `content_chars`（默认 800）；`full` 对前 N 条（默认 3 条）返回清洗后的整页 Markdown（默认上限 12000 字），仅当静态 HTTP 缺失/JS 壳时才回退 Obscura 渲染。启用后每个命中结果的 `SearchResult` 增加可选 `content` 字段，默认 `none` 时响应结构不变；内容模式与字数/条数参与缓存键。
- 去重时会规范化 URL（去 fragment、`www.`、尾部 `/`）和 arXiv 版本号（`1707.01378` 与 `1707.01378v1` 视为同一篇），保留分数最高的结果，合并数量计入 `duplicates`。
- 相关度使用 BM25（标题词频加权，结合 snippet/URL）叠加查询词覆盖率、完整短语奖励和型号/品牌等 ASCII 特征词奖励重新排序；没有任何有效查询词匹配的结果会被过滤并计入 `diagnostics.dropped.low_relevance`。中文查询按 CJK bigram 分词，型号词（如 `MI50`、`X99`、`rb`）权重更高。
- 缓存 payload 带质量版本标记，排序/引擎策略升级后旧缓存自动失效并重新检索。
- 安全过滤会移除色情/成人站点与关键词、赌博刷单等垃圾信息（`dropped.adult`）以及带广告/赞助标识或广告跳转域名的结果（`dropped.ad`）；`safesearch` 默认值为 `2`（严格）。主动查询此类内容时传 `safesearch: 0` 可关闭成人/垃圾过滤（Bing 的 `adlt` 也会随 `0/1/2` 变为关闭/适中/严格），`safesearch: 1` 仅过滤成人/垃圾内容；广告过滤在所有级别保持开启。
- 结果缺少有效查询词匹配或缺少 `MI50`、`X99` 等特征型号时会被丢弃并计入 `dropped.low_relevance`。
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

`fetch_page` / `POST /fetch` 接收 `url`（字符串、数组或对象 `{url,max_chars,max_tokens,method,render}`）、`max_chars`（默认 `12000`，支持全局整数/数组/按 URL 覆盖，范围 500–50000）、可选 `max_tokens`、`method` 和 `mode`（method 别名）。`method` 支持：`auto`（默认，先静态 HTTP，正文缺失/JS 壳时回退 Obscura）、`http`（仅静态 HTTP）、`obscura`（强制常驻 Obscura 渲染；`render=true` 为兼容别名）、`read_page`（RustXNG 原生正文抽取）、`scrape_page`（RustXNG 原生结构保留 Markdown）、`parallel`/`firecrawl`/`context`（Parallel/Firecrawl/Context.dev MCP 抓取）。不同 method 的缓存互不混用。

返回结构化 JSON：

`{ "results": [ { "url", "status": "ok|error", "http_status", "title", "markdown", "method", "cache_status", "requires_js", "warning", "cached_at", "content_type", "proxy_port", "proxy_route", "max_chars", "truncated", "ms", "error_code", "message" } ], "batch_total_ms": 0 }`

- 每个 URL 独立成功或失败；失败项返回 `status: "error"`、`error_code`、`message`、`ms`。`proxy_route` 记录实际线路：native RustXNG 显示 `RustXNG 直连`，MCP 抓取显示对应 `Parallel MCP`/`Firecrawl MCP`/`Context.dev MCP`。
- 截断状态使用布尔字段 `truncated: true`。可选 `max_tokens`（全局整数、按 URL 数组或对象字段）按 URL 严格限制估算 Token 预算。
- `read_page`/`scrape_page` 分别对应 RustXNG 原生 `read_page`（可读纯文本）与 `scrape_page`（Markdown 正文 + title/metadata）管线，通过 5 个无代理 RustXNG 直连实例（每实例 4 并发）提供 20 路并发抓取；RustXNG 在配置代理时出于 SSRF 校验会拒绝页面读取，因此与经 meow-rs 的搜索实例隔离。
- HTML 转 Markdown 前会额外剥离 `script/style/noscript/nav/header/footer/aside/form/dialog/template/svg/canvas/iframe` 等常见站点杂码，减少导航栏和广告噪音。
- `auto` 抓取先 HTTP，拿不到有效正文才 render（`render_timeout_ms` 默认 `8000`），避免像 excalidraw 那样卡满 30 秒；`obscura` 使用 20 个常驻渲染 worker 支持 20 路并发。
- 批量抓取并发执行（单次最多 20 个 URL，默认并发上限 `FETCH_CONCURRENCY=20`，覆盖 Obscura、scrape、read 及 MCP 抓取），返回每个 URL 的 `ms` 和 `batch_total_ms`。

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
- `GET|PUT /cache/proxy/subscriptions`、`POST /cache/proxy/subscriptions/refresh`、`GET /cache/proxy/groups`
- `POST /search`、`POST /fetch`

修改类接口要求同源 `Origin` 请求头。引擎接口读取 RustXNG `/config`，并合并内置的 RustXNG 引擎目录（共 178 项，包含默认启用引擎和 Bing 等可选禁用引擎，位于 `websearch-core` crate），将覆盖写入 `searxng-engine-overrides.json`，通过标记文件通知 supervisor 重启 RustXNG，并报告应用状态。`deploy/settings.yml` 采用低 QPS、防封导向配置：

- 默认 `general` 使用 `cnbing`、`xpath` 版 `360search`、`wikipedia`、`doc catalog`（RustXNG 1.4.1 新增官方文档目录引擎）以及 Exa/Parallel/Firecrawl/Context 下游 MCP；`categories=["it"]` 为 `cnbing`、`360search`、`github`、`stack overflow`、`doc catalog`（5 个，另含 4 个下游 MCP）；`categories=["science"]` 为 `arxiv`、`crossref`、`semantic scholar`、`pubmed`（4 个）；`categories=["packages"]` 为 `crates.io`、`npm`、`pypi`、`packagist`（4 个）。
- 被当前出口 IP 拦截/限流的 `duckduckgo`、`brave`、`mojeek`、`yandex`、`qwant`、`quark` 保持启用但移入 `web` 分类，不再参与每次默认查询；显式传 `categories=["web"]` 或 `engines=[...]` 时才访问，避免反复触发验证码。
- `mdn`、`wiby`、`mwmbl`、`wikipedia entities/any words`、`wikidata`、`wikispecies`、`repology`、`europepmc`、`hex`、`rubygems`、`e-gov laws`、`www.bing.com` 已禁用；RustXNG 1.4.1 移除了旧内置 `baidu`/`sogou`/`360search` 类型，因此 `360search` 改为自定义 XPath 引擎，`baidu`/`sogou` 不再配置。
- 防封参数：`search.timeout_limit=3.0`；`ban_time_on_fail=300`、`max_ban_time_on_fail=3600`；`suspended_times` 对 CAPTCHA/Access denied 挂起 7200s、Too many requests 1800s、Timeout 300s；`outgoing.host_spacing_ms=1200` 并对 Bing/360/Sogou 设 1800ms、对敏感站点设 3000ms；`outgoing.retries=0` 失败后不自动重试。服务层 `SEARCH_CONCURRENCY=2` 限制并发、`SEARCH_MIN_INTERVAL_MS=1000` 限制全局启动间隔，熔断器按失败原因冷却（CAPTCHA/拒绝 1 小时起、超时 180 秒起，最长 6 小时，并尊重 RustXNG 返回的剩余挂起时间）。
- 缓存默认长时间复用（默认 TTL 720h），相同查询优先命中缓存不重复打上游。若后续配置 Brave Search API key，可优先启用官方 API 源以进一步避免消耗 IP 信誉。
- RustXNG 1.4.1 未提供 Google/Startpage/Reddit/YouTube/ArchWiki 可用引擎类型，且这些页面经当前代理需要 JS 或触发反爬验证。`safesearch` 由服务端内容过滤对所有结果统一执行。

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
