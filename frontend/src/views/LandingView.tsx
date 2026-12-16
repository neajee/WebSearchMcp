import { useState } from 'react'
import {
  ArrowRight,
  Check,
  ChevronDown,
  Copy,
  LayoutDashboard,
  Radar,
  Search,
} from 'lucide-react'
import type { OverviewData, ViewName } from '../types'
import { copyToClipboard } from '../lib/dom'
import { count } from '../lib/format'

const ENGINES = [
  { name: 'google', ok: true },
  { name: 'bing', ok: true },
  { name: 'duckduckgo', ok: true },
  { name: 'brave', ok: false },
  { name: 'wikipedia', ok: true },
]

const CACHE_STAGES = [
  { title: '相同查询', action: '直接命中', desc: '规范化查询键命中缓存，立即返回。' },
  { title: '相似查询', action: '智能复用', desc: '词面召回并结合可调的相似度阈值。' },
  { title: '内容过期', action: '重新检索', desc: '下次查询时向上游刷新并写入新的有效期。' },
  { title: '上游故障', action: '降级兜底', desc: '宽限期内返回最近缓存，并标注可能过时。' },
]

const SIGNAL_BARS = [
  { height: 68, fail: 0 },
  { height: 88, fail: 0 },
  { height: 62, fail: 0.06 },
  { height: 94, fail: 0 },
  { height: 52, fail: 0.16 },
  { height: 80, fail: 0 },
  { height: 96, fail: 0.04 },
  { height: 70, fail: 0 },
  { height: 76, fail: 0.1 },
  { height: 86, fail: 0 },
  { height: 58, fail: 0.24 },
  { height: 82, fail: 0 },
  { height: 72, fail: 0 },
  { height: 84, fail: 0.07 },
]

const STEPS = [
  {
    title: '获取访问地址',
    desc: '部署完成后，MCP 地址为 http://<你的主机>:50053/mcp，控制台位于根地址 /。',
  },
  {
    title: '配置 MCP 客户端',
    desc: '把下面的配置加入 Claude、ChatGPT、Cursor 或其他支持 MCP 的客户端。',
  },
  {
    title: '让 AI 开始联网',
    desc: '直接提问，模型会按需调用 web_search 与 fetch_page。',
  },
]

const AUDIENCES = [
  {
    title: 'AI 应用开发者',
    desc: '不想自己维护搜索和抓取，只想要一个可靠、可观测的接口。',
  },
  {
    title: '使用 Agent 的团队',
    desc: '希望联网能力可控、可审计，调用与失败都有记录可查。',
  },
  {
    title: '注重隐私的团队',
    desc: '需要完全私有部署，缓存、日志与密钥都留在自己的机器。',
  },
]

const DEPLOYMENT = [
  {
    title: '一体化镜像',
    desc: '一条 Docker 命令启动 MCP、SearXNG 与 Valkey，无需额外托管缓存。',
  },
  {
    title: '数据本地化',
    desc: '缓存、日志、引擎快照与备份都保存在自己的 data 目录。',
  },
  {
    title: '透明可审计',
    desc: '每次命中、抓取、引擎与代理状态都有记录，并提供 /healthz 健康检查。',
  },
]

const FAQS = [
  {
    question: '我的数据存在哪里？',
    answer:
      '搜索缓存、运行设置、引擎快照与抓取缓存都保存在本机的 data 目录。DuckDB 文件会定期 checkpoint 并备份，不依赖外部缓存服务。',
  },
  {
    question: '怎么接入我的模型？',
    answer:
      '部署完成后，把 MCP 地址填入任何支持 Streamable HTTP 的 MCP 客户端即可。当前提供 web_search 与 fetch_page 两个工具，不需要额外安装插件。',
  },
  {
    question: '上游搜索挂了会怎样？',
    answer:
      '当所有搜索引擎都失败或 SearXNG 不可用时，服务会在宽限期内返回最近一次的缓存结果，并标注“可能已过时”，同时单独记录过期兜底次数，不会假装成正常命中。',
  },
  {
    question: '搜索结果可以引用来源吗？',
    answer:
      '可以。web_search 返回每条结果的标题、链接与摘要；fetch_page 返回带来源地址的 Markdown，模型可以按需附上引用。',
  },
  {
    question: '能私有部署吗？',
    answer:
      '可以。整个服务运行在自己的 Docker 环境中，无需外部账号；所有缓存、日志与数据都留在自己的机器上，适合内网或私有环境。',
  },
  {
    question: '会执行网页 JavaScript 吗？',
    answer:
      '默认不执行 JavaScript，只抓取服务端返回的 HTML 并转为 Markdown。检测到空壳 SPA 页面时，会明确提示该页面可能需要 JavaScript 渲染，而不是返回空白正文。',
  },
]

const SECTION = 'border-t border-white/10 px-2 py-20 md:py-28'
const GRID = 'mx-auto grid max-w-[1120px] items-center gap-12 lg:grid-cols-[minmax(0,1fr)_minmax(0,0.92fr)] lg:gap-20'
const EYEBROW = 'font-mono text-[11px] font-medium tracking-[0.14em] text-accent'
const HEADING =
  'mt-4 mb-0 text-[clamp(2rem,4.1vw,3.4rem)] leading-[1.1] font-semibold tracking-[-0.04em] text-fg'
const ACCENT =
  'bg-gradient-to-r from-[#ff7a2f] via-[#ff9b5b] to-[#ffd5b6] bg-clip-text text-transparent'
const LEAD = 'mt-5 mb-0 max-w-[540px] text-[15px] leading-[1.85] text-fg-2'
const TAG =
  'inline-flex items-center rounded-full border border-white/12 px-3 py-1 text-[11.5px] leading-normal text-fg-3'

function TagRow({ items }: { items: string[] }) {
  return (
    <div className="mt-6 flex flex-wrap gap-2">
      {items.map((tag) => (
        <span className={TAG} key={tag}>
          {tag}
        </span>
      ))}
    </div>
  )
}

function CtaRow({
  onEnterAdmin,
  onConnect,
}: {
  onEnterAdmin: () => void
  onConnect: () => void
}) {
  return (
    <div className="mt-8 flex flex-col items-center justify-center gap-3 sm:flex-row sm:gap-7">
      <button
        type="button"
        className="group inline-flex h-12 cursor-pointer items-center gap-2.5 rounded-full bg-gradient-to-r from-[#ff7a2f] to-[#ff9852] px-7 text-sm font-semibold text-on-accent shadow-[0_0_46px_rgba(255,122,47,0.25)] transition duration-200 ease-smooth hover:brightness-110 focus-visible:ring-2 focus-visible:ring-accent/80 focus-visible:ring-offset-2 focus-visible:ring-offset-bg focus-visible:outline-none active:scale-[0.98]"
        onClick={onEnterAdmin}
      >
        <LayoutDashboard size={17} aria-hidden="true" />
        打开管理后台
        <ArrowRight
          size={16}
          aria-hidden="true"
          className="transition-transform duration-200 group-hover:translate-x-0.5"
        />
      </button>
      <button
        type="button"
        className="group inline-flex h-12 cursor-pointer items-center gap-1.5 rounded-full border-0 bg-transparent px-2 text-sm font-medium text-[#ffb48a] transition-colors hover:text-[#ffd5bd]"
        onClick={onConnect}
      >
        查看接入方式
        <ArrowRight
          size={15}
          aria-hidden="true"
          className="transition-transform duration-200 group-hover:translate-x-0.5"
        />
      </button>
    </div>
  )
}

function FooterLink({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button
      type="button"
      className="w-fit cursor-pointer border-0 bg-transparent p-0 text-left text-[12.5px] leading-[1.9] text-fg-3 transition-colors hover:text-fg"
      onClick={onClick}
    >
      {label}
    </button>
  )
}

export function LandingView({
  data,
  onNavigate,
}: {
  data: OverviewData | null
  onNavigate: (view: ViewName) => void
}) {
  const [copied, setCopied] = useState<'config' | 'deploy' | null>(null)
  const enterAdmin = () => onNavigate('admin')
  const openStatus = () => onNavigate('logs')
  const connect = () => document.getElementById('connect')?.scrollIntoView({ behavior: 'smooth', block: 'start' })

  const apiBase = window.location.pathname.startsWith('/web-search/') ? '/web-search' : ''
  const mcpUrl = `${window.location.origin}${apiBase}/mcp`
  const mcpConfig = `{\n  "mcpServers": {\n    "WebSearch": {\n      "url": "${mcpUrl}"\n    }\n  }\n}`
  const deployCommand = 'docker compose up -d --build'
  const savedRequests = data?.saved_requests ?? 0
  const savingsLine =
    savedRequests > 0
      ? `重复与相似查询直接复用缓存，目前已节省 ${count(savedRequests)} 次上游请求。`
      : '重复与相似查询直接走缓存，不必每次都调用上游。'

  const copy = async (kind: 'config' | 'deploy', text: string) => {
    try {
      await copyToClipboard(text)
      setCopied(kind)
      window.setTimeout(() => setCopied((current) => (current === kind ? null : current)), 1600)
    } catch {
      setCopied(null)
    }
  }

  return (
    <div className="animate-view-in">
      <section className="relative isolate -mt-8 flex min-h-[calc(100vh-72px)] flex-col items-center justify-center overflow-hidden px-2 pt-10 pb-4 text-center max-md:-mt-6 max-md:min-h-[calc(100vh-56px)] max-md:pt-6">
        <div
          aria-hidden="true"
          className="pointer-events-none absolute top-[40%] left-1/2 -z-10 h-[560px] w-screen -translate-x-1/2 -translate-y-1/2 bg-[radial-gradient(ellipse_at_center,rgba(255,122,47,0.11),transparent_62%)]"
        />

        <div className="inline-flex max-w-full items-center gap-2.5 rounded-full border border-white/12 px-4 py-1.5 text-xs leading-none text-fg-2">
          <span
            className="size-1.5 shrink-0 rounded-full bg-accent shadow-[0_0_0_3px_rgba(255,122,47,0.16)]"
            aria-hidden="true"
          />
          <span className="font-semibold tracking-[-0.01em] text-fg">WebSearch</span>
          <span className="h-3 w-px shrink-0 bg-white/15" aria-hidden="true" />
          <span>为 AI 应用而建的搜索基础设施</span>
        </div>

        <h1 className="mt-7 mb-0 text-[clamp(2.25rem,6.2vw,5.5rem)] leading-[1.08] font-semibold tracking-[-0.045em] text-fg">
          <span className="block">让你的 AI</span>
          <span className={`mt-1 block ${ACCENT}`}>
            <span className="inline-block">搜得快、</span>
            <span className="inline-block">读得懂、</span>
            <span className="inline-block">花得少。</span>
          </span>
        </h1>

        <p className="mx-auto mt-7 mb-0 max-w-[700px] text-pretty text-[15px] leading-[1.85] text-fg-2 sm:text-[17px]">
          一个 MCP 接口，接入多引擎实时搜索与网页抓取。结果自动去重、排序，并转成干净的 Markdown；重复查询直接复用缓存，毫秒级返回。
        </p>

        <CtaRow onEnterAdmin={enterAdmin} onConnect={connect} />

        <p className="mt-6 text-xs leading-[1.9] text-fg-3">
          <span className="inline-block">兼容 Claude、ChatGPT、Cursor 等支持 MCP 的客户端</span>
          <span className="inline-block"> · 5 分钟接入</span>
          <span className="inline-block"> · 数据留在自己的机器</span>
        </p>

        <div className="relative z-10 mt-12 w-full max-w-[1000px] border-t border-white/10 pt-6 text-left max-sm:mt-10">
          <div className="grid grid-cols-1 gap-7 sm:grid-cols-3">
            <div>
              <div className="text-[15px] leading-normal font-semibold text-fg">更快</div>
              <p className="mt-1.5 mb-0 text-xs leading-[1.75] text-fg-3">
                命中缓存直接返回，不用每次都等待上游搜索。
              </p>
            </div>
            <div>
              <div className="text-[15px] leading-normal font-semibold text-fg">更省</div>
              <p className="mt-1.5 mb-0 text-xs leading-[1.75] text-fg-3">{savingsLine}</p>
            </div>
            <div>
              <div className="text-[15px] leading-normal font-semibold text-fg">更稳</div>
              <p className="mt-1.5 mb-0 text-xs leading-[1.75] text-fg-3">
                引擎或网络故障时，自动返回最近一次结果并标注时效。
              </p>
            </div>
          </div>
          <div className="mt-7 text-center font-mono text-[10px] tracking-[0.16em] text-fg-4">
            自托管 · MCP /mcp · 数据留在本地
          </div>
        </div>
      </section>

      <section className={SECTION}>
        <div className={GRID}>
          <div className="min-w-0">
            <span className={EYEBROW}>01 / 搜索</span>
            <h2 className={HEADING}>
              多个引擎并行搜，
              <br />
              <span className={ACCENT}>只给你最相关的 20 条。</span>
            </h2>
            <p className={LEAD}>
              同一个问题同时查询多个搜索引擎，自动合并重复链接，并按相关度重新排序。你的模型拿到的是精选结果，而不是一堆噪音。
            </p>
            <TagRow items={['多引擎聚合', '智能去重', '相关度排序', '按时间筛选']} />
          </div>

          <div className="min-w-0 border-y border-white/10 py-7" aria-hidden="true">
            <div className="flex flex-col items-center">
              <div className="inline-flex items-center gap-2 rounded-full border border-white/12 px-3.5 py-1.5 font-mono text-[11.5px] text-fg-2">
                <Search size={12} className="text-accent" />
                本地搜索缓存 最佳实践
              </div>
              <div className="h-6 w-px bg-white/12" />
              <div className="flex flex-wrap justify-center gap-2">
                {ENGINES.map((engine) => (
                  <span
                    className="inline-flex items-center gap-1.5 rounded-md border border-white/10 px-2.5 py-1 font-mono text-[10.5px] text-fg-3"
                    key={engine.name}
                  >
                    <i className={engine.ok ? 'block size-1.5 rounded-full bg-ok' : 'block size-1.5 rounded-full bg-danger'} />
                    {engine.name}
                  </span>
                ))}
              </div>
              <div className="h-6 w-px bg-white/12" />
              <div className="grid w-full grid-cols-3 divide-x divide-white/10 border-y border-white/10 text-center">
                {[
                  ['本地重排', '相关度优先'],
                  ['URL 合并', '过滤重复链接'],
                  ['返回 20 条', '交给你的模型'],
                ].map(([label, hint]) => (
                  <div className="px-2 py-4" key={label}>
                    <div className="text-[12.5px] font-medium text-fg">{label}</div>
                    <div className="mt-1 text-[11px] text-fg-4">{hint}</div>
                  </div>
                ))}
              </div>
            </div>
          </div>
        </div>
      </section>

      <section className={SECTION}>
        <div className="mx-auto grid max-w-[1120px] items-center gap-12 lg:grid-cols-[minmax(0,0.92fr)_minmax(0,1fr)] lg:gap-20">
          <div className="order-2 min-w-0 lg:order-1">
            <div className="border-y border-white/10">
              {CACHE_STAGES.map((stage, index) => (
                <div
                  className="grid grid-cols-[30px_minmax(0,1fr)] items-start gap-3 border-b border-white/10 py-4 last:border-b-0"
                  key={stage.title}
                >
                  <span className="pt-0.5 font-mono text-[10.5px] text-fg-4">0{index + 1}</span>
                  <div className="min-w-0">
                    <div className="text-[13.5px] leading-normal">
                      <span className="text-fg-2">{stage.title}</span>
                      <span className="mx-2 text-fg-4" aria-hidden="true">
                        →
                      </span>
                      <span className="font-medium text-fg">{stage.action}</span>
                    </div>
                    <div className="mt-1 text-[11.5px] leading-[1.65] text-fg-3">{stage.desc}</div>
                  </div>
                </div>
              ))}
            </div>
          </div>

          <div className="order-1 min-w-0 lg:order-2">
            <span className={EYEBROW}>02 / 缓存</span>
            <h2 className={HEADING}>
              问过的，
              <br />
              <span className={ACCENT}>不用再等。</span>
            </h2>
            <p className={LEAD}>
              相同问题秒回，相似问题也能命中。时效性强的内容自动缩短有效期；上游不可用时先返回旧结果并明确标注“可能已过时”，服务不中断。
            </p>
            <TagRow items={['过期兜底', '阈值可调', '自动备份', 'TTL 分级']} />
          </div>
        </div>
      </section>

      <section className={SECTION}>
        <div className={GRID}>
          <div className="min-w-0">
            <span className={EYEBROW}>03 / 可观测</span>
            <h2 className={HEADING}>
              出问题之前，
              <br />
              <span className={ACCENT}>你就已经知道。</span>
            </h2>
            <p className={LEAD}>
              每个搜索引擎、每个代理、每次命中与未命中都有记录。用一张图看清成功率、耗时和缓存节省了多少请求，不再靠猜。
            </p>
            <TagRow items={['引擎健康', '代理健康', '缓存节省', '健康检查 /healthz']} />
          </div>

          <div className="min-w-0" aria-hidden="true">
            <div className="border-y border-white/10 py-6">
              <div className="flex flex-wrap items-center justify-between gap-2 font-mono text-[10.5px] tracking-[0.08em] text-fg-4">
                <span>引擎健康 · 近 14 天</span>
                <span className="inline-flex items-center gap-3">
                  <span className="inline-flex items-center gap-1.5">
                    <i className="block size-1.5 rounded-full bg-ok" /> 成功
                  </span>
                  <span className="inline-flex items-center gap-1.5">
                    <i className="block size-1.5 rounded-full bg-danger" /> 失败
                  </span>
                </span>
              </div>
              <div className="relative mt-5 h-40 border-b border-white/10">
                <div className="pointer-events-none absolute inset-0 flex flex-col justify-between">
                  <span className="border-t border-white/[0.055]" />
                  <span className="border-t border-white/[0.055]" />
                  <span className="border-t border-white/[0.055]" />
                </div>
                <div className="relative flex h-full items-end gap-1.5">
                  {SIGNAL_BARS.map((bar, index) => (
                    <div className="flex h-full min-w-0 flex-1 items-end" key={index}>
                      <div
                        className="flex w-full flex-col justify-end overflow-hidden rounded-t-[3px]"
                        style={{ height: `${bar.height}%` }}
                      >
                        {bar.fail > 0 ? (
                          <i className="block w-full bg-danger/75" style={{ height: `${bar.fail * 100}%` }} />
                        ) : null}
                        <i className="block w-full bg-ok/75" style={{ height: `${(1 - bar.fail) * 100}%` }} />
                      </div>
                    </div>
                  ))}
                </div>
              </div>
              <div className="mt-2.5 flex items-center justify-between text-[10.5px] text-fg-4">
                <span>14 天前</span>
                <span>今天</span>
              </div>
            </div>
          </div>
        </div>
      </section>

      <section className={SECTION}>
        <div className="mx-auto grid max-w-[1120px] items-center gap-12 lg:grid-cols-[minmax(0,0.92fr)_minmax(0,1fr)] lg:gap-20">
          <div className="order-2 min-w-0 lg:order-1">
            <div className="border-y border-white/10 py-6 font-mono text-[12px] leading-[1.9]">
              <div className="flex flex-wrap items-center justify-between gap-2 text-[10.5px] tracking-[0.08em] text-fg-4">
                <span>MCP 工具</span>
                <span>Streamable HTTP · /mcp</span>
              </div>
              <div className="mt-4 space-y-1">
                <div className="break-words">
                  <span className="text-accent">web_search</span>
                  <span className="text-fg-4">(</span>
                  <span className="text-fg-2">"本地搜索缓存 最佳实践"</span>
                  <span className="text-fg-4">)</span>
                </div>
                <div className="break-words">
                  <span className="text-accent">fetch_page</span>
                  <span className="text-fg-4">(</span>
                  <span className="text-fg-2">"https://example.com/guide"</span>
                  <span className="text-fg-4">)</span>
                </div>
              </div>
              <div className="mt-5 space-y-1 border-t border-white/10 pt-4 font-sans text-[11.5px] text-fg-3">
                <div>→ 返回干净 Markdown，并缓存抓取结果</div>
                <div>→ 上游不可用时返回过期兜底，标明时效</div>
                <div>→ 纯 JavaScript 页面明确提示需要渲染</div>
              </div>
            </div>
          </div>

          <div className="order-1 min-w-0 lg:order-2">
            <span className={EYEBROW}>04 / 抓取</span>
            <h2 className={HEADING}>
              读网页，
              <br />
              <span className={ACCENT}>而不是读 HTML。</span>
            </h2>
            <p className={LEAD}>
              自动抓取网页并转成干净的 Markdown，减少标签噪音与 token 消耗，并缓存结果。遇到需要 JavaScript 渲染的页面，会明确告诉模型，而不是返回一片空白。
            </p>
            <TagRow items={['代理轮换', 'Markdown', '抓取缓存', 'JS 空壳检测']} />
          </div>
        </div>
      </section>

      <section id="connect" className={`${SECTION} scroll-mt-4`}>
        <div className="mx-auto max-w-[1120px]">
          <div className="max-w-[720px]">
            <span className={EYEBROW}>05 / 三步接入</span>
            <h2 className={HEADING}>
              三步接入，
              <br />
              <span className={ACCENT}>让 AI 开始联网。</span>
            </h2>
            <p className={LEAD}>
              没有账号与 API Key。部署在自己的机器上，把 MCP 地址填进客户端即可。
            </p>
          </div>

          <div className="mt-12 grid gap-12 lg:grid-cols-[minmax(0,0.85fr)_minmax(0,1.15fr)] lg:gap-20">
            <div className="min-w-0 border-t border-white/10">
              {STEPS.map((step, index) => (
                <div className="grid grid-cols-[34px_minmax(0,1fr)] gap-3 border-b border-white/10 py-5" key={step.title}>
                  <span className="pt-0.5 font-mono text-[11px] text-fg-4">0{index + 1}</span>
                  <div className="min-w-0">
                    <h3 className="m-0 text-[14.5px] leading-normal font-medium text-fg">{step.title}</h3>
                    <p className="mt-1.5 mb-0 text-[13px] leading-[1.75] text-fg-3">{step.desc}</p>
                  </div>
                </div>
              ))}
            </div>

            <div className="min-w-0">
              <div className="border-t border-white/10 pt-5">
                <div className="flex items-center justify-between gap-3">
                  <span className="font-mono text-[10.5px] tracking-[0.08em] text-fg-4">MCP 客户端配置</span>
                  <button
                    type="button"
                    className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border-0 bg-white/[0.055] px-2.5 text-xs text-fg-2 transition-colors hover:bg-white/[0.09] hover:text-fg"
                    onClick={() => void copy('config', mcpConfig)}
                  >
                    {copied === 'config' ? <Check size={13} aria-hidden="true" /> : <Copy size={13} aria-hidden="true" />}
                    {copied === 'config' ? '已复制' : '复制配置'}
                  </button>
                </div>
                <pre className="mt-3 mb-0 overflow-x-auto border-y border-white/10 py-4 font-mono text-[12px] leading-[1.8] text-fg-2">
                  {mcpConfig}
                </pre>
              </div>

              <div className="mt-6">
                <div className="flex items-center justify-between gap-3">
                  <span className="font-mono text-[10.5px] tracking-[0.08em] text-fg-4">部署命令（在仓库根目录执行）</span>
                  <button
                    type="button"
                    className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border-0 bg-white/[0.055] px-2.5 text-xs text-fg-2 transition-colors hover:bg-white/[0.09] hover:text-fg"
                    onClick={() => void copy('deploy', deployCommand)}
                  >
                    {copied === 'deploy' ? <Check size={13} aria-hidden="true" /> : <Copy size={13} aria-hidden="true" />}
                    {copied === 'deploy' ? '已复制' : '复制命令'}
                  </button>
                </div>
                <pre className="mt-3 mb-0 overflow-x-auto border-y border-white/10 py-3.5 font-mono text-[12px] leading-[1.8] text-fg-2">
                  {deployCommand}
                </pre>
              </div>

              <p className="mt-4 mb-0 text-xs leading-[1.75] text-fg-3">
                当前版本为自托管部署，无需账号与 API Key；接入地址会自动使用当前访问的主机名。
              </p>
            </div>
          </div>
        </div>
      </section>

      <section className={SECTION}>
        <div className="mx-auto max-w-[1120px]">
          <div className="max-w-[680px]">
            <span className={EYEBROW}>06 / 适合谁</span>
            <h2 className={HEADING}>
              为这些场景，
              <br />
              <span className={ACCENT}>把搜索变成基础设施。</span>
            </h2>
          </div>
          <div className="mt-10 grid gap-x-10 gap-y-9 border-t border-white/10 pt-8 sm:grid-cols-3">
            {AUDIENCES.map((item, index) => (
              <div className="min-w-0" key={item.title}>
                <div className="font-mono text-[10.5px] text-fg-4">0{index + 1}</div>
                <h3 className="mt-2 mb-0 text-[15px] leading-normal font-medium text-fg">{item.title}</h3>
                <p className="mt-2 mb-0 text-[13px] leading-[1.8] text-fg-3">{item.desc}</p>
              </div>
            ))}
          </div>
        </div>
      </section>

      <section className={SECTION}>
        <div className="mx-auto max-w-[1120px]">
          <div className="max-w-[720px]">
            <span className={EYEBROW}>07 / 部署方式</span>
            <h2 className={HEADING}>
              自托管，
              <br />
              <span className={ACCENT}>数据留在自己手里。</span>
            </h2>
            <p className={LEAD}>
              当前版本是一套完整的自托管服务，而不是云端 SaaS：没有账号、API Key 与按次计费，部署一次即可长期使用。
            </p>
          </div>
          <div className="mt-10 grid gap-x-10 gap-y-9 border-t border-white/10 pt-8 sm:grid-cols-3">
            {DEPLOYMENT.map((item, index) => (
              <div className="min-w-0" key={item.title}>
                <div className="font-mono text-[10.5px] text-fg-4">0{index + 1}</div>
                <h3 className="mt-2 mb-0 text-[15px] leading-normal font-medium text-fg">{item.title}</h3>
                <p className="mt-2 mb-0 text-[13px] leading-[1.8] text-fg-3">{item.desc}</p>
              </div>
            ))}
          </div>
          <p className="mt-8 mb-0 max-w-[760px] text-xs leading-[1.8] text-fg-4">
            如果未来需要面向公网提供多租户 SaaS，需要额外接入账号体系、API Key、计费与缓存隔离；当前介绍页不承诺这些能力。
          </p>
        </div>
      </section>

      <section className={SECTION}>
        <div className="mx-auto max-w-[780px]">
          <div className="text-center">
            <span className={EYEBROW}>常见问题</span>
            <h2 className={HEADING}>你可能还想知道</h2>
          </div>
          <div className="mt-9 border-t border-white/10">
            {FAQS.map((item) => (
              <details className="group border-b border-white/10 py-5" key={item.question}>
                <summary className="flex cursor-pointer list-none items-center justify-between gap-6 text-left text-[15px] leading-normal font-medium text-fg [&::-webkit-details-marker]:hidden">
                  <span>{item.question}</span>
                  <ChevronDown
                    size={16}
                    className="shrink-0 text-fg-3 transition-transform duration-200 group-open:rotate-180"
                    aria-hidden="true"
                  />
                </summary>
                <p className="mt-3 mb-0 max-w-[680px] text-sm leading-[1.85] text-fg-2">{item.answer}</p>
              </details>
            ))}
          </div>
        </div>
      </section>

      <section className="relative isolate overflow-hidden border-t border-white/10 px-2 py-24 text-center md:py-32">
        <div
          aria-hidden="true"
          className="pointer-events-none absolute top-1/2 left-1/2 -z-10 h-[420px] w-screen -translate-x-1/2 -translate-y-1/2 bg-[radial-gradient(ellipse_at_center,rgba(255,122,47,0.1),transparent_66%)]"
        />
        <span className="font-mono text-[11px] tracking-[0.14em] text-fg-4">准备好就开始</span>
        <h2 className="mx-auto mt-4 mb-0 max-w-[760px] text-[clamp(2rem,4.8vw,4rem)] leading-[1.08] font-semibold tracking-[-0.045em] text-fg">
          现在，
          <br />
          <span className={ACCENT}>让你的 AI 联网。</span>
        </h2>
        <p className="mx-auto mt-5 mb-0 max-w-[540px] text-[15px] leading-[1.8] text-fg-2">
          部署在自己的机器上，无账号与按次计费，5 分钟完成接入。
        </p>
        <CtaRow onEnterAdmin={enterAdmin} onConnect={connect} />
      </section>

      <footer className="border-t border-white/10 px-2 pt-10 pb-2">
        <div className="mx-auto grid max-w-[1120px] grid-cols-2 gap-x-8 gap-y-9 sm:grid-cols-[1.5fr_1fr_1fr_1fr]">
          <div className="col-span-2 min-w-0 sm:col-span-1">
            <div className="flex items-center gap-2.5">
              <span className="grid size-7 place-items-center rounded-lg bg-white/6 text-accent" aria-hidden="true">
                <Radar size={15} />
              </span>
              <span className="text-[13.5px] font-semibold tracking-[-0.01em] text-fg">WebSearch</span>
            </div>
            <p className="mt-3 max-w-[250px] text-xs leading-[1.75] text-fg-3">
              为你的 AI 提供干净、可引用、可观测的实时网页内容，数据留在自己的机器。
            </p>
          </div>

          <div className="flex min-w-0 flex-col gap-1.5">
            <span className="mb-1 font-mono text-[10px] tracking-[0.12em] text-fg-4">控制台</span>
            <FooterLink label="管理后台" onClick={enterAdmin} />
            <FooterLink label="缓存管理" onClick={() => onNavigate('cache')} />
            <FooterLink label="抓取记录" onClick={() => onNavigate('fetches')} />
          </div>

          <div className="flex min-w-0 flex-col gap-1.5">
            <span className="mb-1 font-mono text-[10px] tracking-[0.12em] text-fg-4">系统</span>
            <FooterLink label="系统日志" onClick={openStatus} />
            <FooterLink label="设置" onClick={() => onNavigate('settings')} />
            <FooterLink label="接入方式" onClick={connect} />
          </div>

          <div className="flex min-w-0 flex-col gap-1.5">
            <span className="mb-1 font-mono text-[10px] tracking-[0.12em] text-fg-4">接口</span>
            <span className="font-mono text-[12px] leading-[1.9] text-fg-3">/ &nbsp;控制台</span>
            <span className="font-mono text-[12px] leading-[1.9] text-fg-3">/mcp &nbsp;MCP 接口</span>
            <span className="font-mono text-[12px] leading-[1.9] text-fg-3">/healthz &nbsp;健康检查</span>
          </div>
        </div>
        <div className="mx-auto mt-10 flex max-w-[1120px] flex-wrap items-center justify-between gap-2 border-t border-white/10 pt-5 text-[11px] leading-normal text-fg-4">
          <span>© 2026 WebSearch</span>
          <span className="font-mono text-[10px] tracking-[0.12em]">MCP /mcp · 数据留在本地</span>
        </div>
      </footer>
    </div>
  )
}
