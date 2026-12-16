# WebSearch

[English](README.md) | 简体中文

自托管的 AI 搜索与网页抓取层：一个 MCP 接口（`/mcp`）配合本地 DuckDB，集成 SearXNG 多引擎搜索、网页抓取、Markdown 提取、缓存复用与可观测控制台。

![WebSearch 介绍页](docs/screenshots/landing.png)

## 特性

- **一个 MCP 接口**：`web_search` 并行查询多个搜索引擎，`fetch_page` 抓取网页并转换为 Markdown；通过 Streamable HTTP 暴露在 `/mcp`。
- **本地优先缓存**：相同或相似查询直接命中 DuckDB 缓存；支持过期兜底、可调 TTL、抓取缓存和自动备份，上游故障时仍可返回最近结果并标注时效。
- **结果清洗与排序**：多查询 URL 去重、BM25 本地重排、时效加权，最多返回 20 条精选结果。
- **网页读取**：curl_cffi 代理轮换抓取、去除模板噪音、返回带来源的 Markdown；检测到空壳 SPA 时会明确提示需要 JavaScript 渲染。
- **引擎与代理可观测**：记录每个搜索引擎的成功率、耗时、失败次数和代理健康，控制台提供堆叠柱状图与饼图。
- **日志入库**：服务日志写入 DuckDB 的 `service_logs` 表，支持按级别和关键字筛选，随数据库一起备份。
- **一体化部署**：单个 Docker 镜像内置 MCP、SearXNG 与 Valkey，一条命令即可启动。

## 界面预览

| 介绍页 | 管理后台 |
| --- | --- |
| ![介绍页](docs/screenshots/landing.png) | ![管理后台](docs/screenshots/dashboard.png) |
| **缓存管理** | **抓取记录** |
| ![缓存管理](docs/screenshots/cache.png) | ![抓取记录](docs/screenshots/fetches.png) |
| **服务日志与引擎健康** | **设置** |
| ![服务日志](docs/screenshots/logs.png) | ![设置](docs/screenshots/settings.png) |

## 项目结构

```text
.
├── src/web_search_mcp/       # Python MCP 服务、缓存、抓取、日志与控制台 API
├── frontend/                 # React + Vite + Tailwind 控制台（构建到 frontend/dist/index.html）
├── deploy/                   # 一体化镜像：MCP + SearXNG + Valkey
│   ├── Dockerfile
│   ├── compose.yaml
│   ├── start.py
│   └── settings.yml
├── docs/screenshots/         # README 使用的界面截图
├── pyproject.toml
├── .env.example
├── README.md
└── README_CN.md
```

运行数据不提交到仓库：`data/` 保存 DuckDB 数据库，`frontend/dist/` 由前端构建生成；`.gitignore` 已排除它们以及 `.env` 和本地日志。

## 快速开始

先构建控制台。Docker 镜像会复制 `frontend/dist/index.html`；在源码目录本地运行时服务也会直接读取该文件。

```bash
cd frontend
npm ci
npm run build        # 输出 frontend/dist/index.html
```

### 一键部署

一体化镜像在同一个容器内运行 MCP、SearXNG 与 Valkey，数据持久化到 Docker 卷 `websearch-data`。构建镜像名为 `websearch:local`，容器名为 `websearch`。

```bash
cp .env.example .env    # 按需修改代理、CORS 等配置
cd deploy
docker compose up -d --build
```

启动后：

- 控制台与介绍页：`http://<host>:50053/`
- MCP 接口（Streamable HTTP）：`http://<host>:50053/mcp`
- 健康检查：`http://<host>:50053/healthz`

源码构建默认使用阿里云 PyPI 镜像，可通过 `docker compose build --build-arg PIP_INDEX_URL=https://pypi.mirrors.ustc.edu.cn/simple/` 覆盖。

## 控制台与路由

根路径 `/` 是 React + Tailwind CSS 单页应用：

- `/`：独立的 WebSearch 中文介绍页（`#overview`，不显示后台顶部导航），包含核心卖点、功能说明、三步接入 MCP 配置、FAQ 以及进入管理后台的按钮。
- `#admin`、`#cache`、`#fetches`、`#logs`、`#settings`：管理控制台。`/cache` 作为页面兼容别名保留。
- JSON API 位于 `/cache/...`，包括 `/cache/data`、`/cache/data/{cache_key}`、`/cache/health`、`/cache/fetches`、`/cache/logs`、`/cache/settings`、`/cache/searxng/engines`。

`npm run build` 会生成单文件 `frontend/dist/index.html`，不会写入 `src/`。服务按以下顺序查找页面文件：

1. 环境变量 `MCP_CONSOLE_HTML`（镜像中为 `/opt/websearch/index.html`）
2. 源码目录下的 `frontend/dist/index.html`
3. `/opt/websearch/index.html`

修改前端后需要重新构建并重启服务；构建产物有意不纳入 Git。

```bash
cd frontend
npm install
npm run dev    # Vite 开发服务器:5173，/cache 代理到 127.0.0.1:8000
npm run build  # 类型检查、打包并内联到 frontend/dist/index.html
```

设置页使用侧边标签管理搜索引擎、缓存有效期、抓取代理和域名规则，当前标签保存在 `settingsTab` 查询参数中。

## 日志

应用日志存储在 `SEARCH_CACHE_DB` 的 DuckDB `service_logs` 表中，不再使用轮转 JSONL 文件。

- Python 日志同时输出到控制台并进入后台写入队列，由独立线程写入 DuckDB，不阻塞搜索和抓取请求。
- `GET /cache/logs?q=&level=&limit=&offset=` 直接通过 SQL 过滤和分页查询日志，控制台日志页同时展示 `/cache/health` 的引擎健康数据。
- 保留策略由 `MCP_LOG_RETENTION_DAYS`（默认 `30`，`0` 关闭按时间清理）和 `MCP_LOG_MAX_ROWS`（默认 `100000`，`0` 关闭按行数清理）控制；`MCP_LOG_LEVEL` 控制日志级别。
- 启动时会从 `MCP_LEGACY_LOG_DIR`（回退到 `MCP_LOG_DIR`，再回退到 `/var/log/web-search-mcp`）导入旧的 `mcp.jsonl*` 文件到 `service_logs`，随后删除旧文件；迁移记录保存在 `log_imports` 表。
- 日志属于 DuckDB 数据库，随周期性备份一起保存。
- 设置 `MCP_LOG_DB_DISABLED=1` 可只保留控制台日志，便于排查问题。

日志不会记录完整搜索词和 URL，搜索请求使用短 SHA-256 哈希关联。

## 缓存

搜索缓存与 DuckDB 全文索引保存在 `SEARCH_CACHE_DB` 指定的位置（一体化部署为 `/data/mcp/search.duckdb`）。

- 精确查询使用规范化缓存键：NFKC/大小写/重音折叠、标点和空白清理，并剥离首尾时效修饰词（`最新`、`今天`、`最近`、`latest`、`today`、`recent`、`breaking`、`current` 等）；中间修饰词保留。命中时仍按原始查询重新排序时效性结果。
- 默认 TTL：普通搜索 30 天、按年 7 天、按月 1 天、按周 6 小时、按天 1 小时。
- 相似查询复用结合 BM25 候选和可调阈值（默认 Jaccard `0.55`、序列相似度 `0.68`，并带包含关系兜底）；每次写入缓存都会重建 FTS 索引，新内容立即可检索。
- 过期记录会保留宽限期（默认 168 小时），用于上游失败时的过期兜底。

## 搜索引擎管理

设置页与 `/cache/searxng/engines` 提供 SearXNG 引擎开关管理：

- `GET /cache/searxng/engines` 返回引擎、分类、启用状态、覆盖配置及最近一次应用状态。引擎状态来自 SearXNG `/config`；如果 SearXNG 正在重启或不可达，则返回上次快照并标记 `stale: true`。
- `PUT /cache/searxng/engines` 接受 `{"engines":[{"name":"360search","enabled":true}]}`，只接受 SearXNG `/config` 报告的引擎名；修改会合并进持久化覆盖配置并写入重启标记。
- `DELETE /cache/searxng/engines` 清空覆盖配置并请求重启，恢复 SearXNG 默认引擎集合。

写入返回 `202` 和 `pending` 状态。一体化启动脚本会监听重启标记，从持久化覆盖配置重写 SearXNG 引擎配置，只重启 SearXNG，并通过 GET 接口回报 `pending` / `restarting` / `applied`（或 `error`）。MCP 与 Valkey 保持运行。

## 可观测与抓取控制

- **过期兜底**：SearXNG 或全部引擎失败时，在宽限期内返回最近一次过期缓存，标记 `cache_status: "stale"`、`stale: true` 并附带提示；过期命中单独统计，不计入新鲜命中率。
- **健康指标**：`/cache/data` 提供 TTL 分布、24 小时到期数量、最近清理信息、节省的上游请求数和估算节省耗时；`/cache/health` 返回引擎健康（调用次数、成功率、平均耗时、失败数、被封数，最多 200 个引擎）和代理健康。日志页使用摘要条和可横向滚动的成功/失败堆叠柱状图展示引擎健康，支持按高频、失败最多、成功最多排序、搜索筛选和点击查看详情；概览页与抓取记录页使用自适应横向饼图展示代理健康。
- **健康检查**：`GET /healthz` 检查 DuckDB、SearXNG `/config`、Valkey（TCP PING）和磁盘占用。数据库正常时返回 HTTP 200（状态 `ok` 或 `degraded`），数据库不可用时返回 503；镜像内置 Docker `HEALTHCHECK`。
- **抓取缓存与 SPA 检测**：成功抓取的 HTML/文本默认缓存在 DuckDB 24 小时（`fetch_cache_hours`，`0` 关闭）。检测到空壳 JavaScript 页面时返回 `requires_js: true` 和明确提示，而不是空正文，且不写入缓存。
- **多查询合并与时效排序**：URL 归一化去重（移除跟踪参数、统一末尾斜杠与协议），命中多个查询的结果获得加权提升；`最新`、`today`、`latest` 或显式 `time_range` 会提升较新的 `published_date`。
- **热更新设置**：TTL 规则、`stale_grace_hours`、`fetch_cache_hours`、`fuzzy_min_jaccard`、`fuzzy_min_sequence`、代理和域名规则可在设置页修改，无需重启 MCP。
- **备份**：DuckDB 会周期性 checkpoint 并备份到数据库同目录的 `backups/`（`SEARCH_CACHE_BACKUP_HOURS` 默认 24，`0` 关闭；`SEARCH_CACHE_BACKUP_KEEP` 默认保留 7 个文件）。

## MCP 工具

- `web_search`：默认 `general` 分类下读取 SearXNG `/config` 中启用的通用引擎并并行分批查询，拿到首批结果后立即返回，同时保留稍后完成的批次结果。最多 50 条候选在本地按标题与摘要做 BM25 重排，最多返回 20 条；支持自定义分类/引擎、语言、时间范围、翻页和多查询。响应包含总耗时、引擎配置耗时、SearXNG 耗时与本地排序耗时。
- `fetch_page`：接受一个 URL 或最多 10 个 URL 列表，使用 curl_cffi 浏览器 TLS 指纹模拟，校验每个重定向目标，超时后按 `FETCH_PROXIES` 轮换代理，限制下载字节数并返回 Markdown 正文。不会执行 JavaScript。

## 代理

`FETCH_PROXIES` 是逗号分隔的 HTTP 代理 URL 列表，按顺序逐个尝试。最近一次返回 HTTP 响应的代理会在下次请求中优先使用；如果超时或失败则轮换到下一个代理，单次尝试超时由 `FETCH_PROXY_TIMEOUT` 控制（默认 2 秒）。如果所有代理都失败，下次请求从下一个代理开始。未设置 `FETCH_PROXIES` 时使用 `OUTBOUND_PROXY`。HTTPX 使用 `OUTBOUND_PROXY`，访问内部 SearXNG 时通过 `NO_PROXY` 直连。

## 常用运维

```bash
cd deploy
docker compose ps
docker compose logs -f
docker compose down
```

抓取仅支持 HTTP，不执行页面 JavaScript；如遇强反爬、浏览器挑战或纯客户端渲染页面，返回内容可能不完整。除非配置了认证和可信反向代理，否则不要把 MCP 端口直接暴露到公网。
