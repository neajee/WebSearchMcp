import { useState, type FormEvent } from 'react'
import { Check, ClipboardCopy, Eraser, Globe2, Loader2, Search, Terminal } from 'lucide-react'
import { cacheApi } from '../api'
import { PageHeader } from '../components/PageHeader'
import type { ToastTone } from '../components/Toasts'
import { copyToClipboard, cx, dotClass, type DotTone } from '../lib/dom'

interface PlaygroundViewProps {
  onToast: (message: string, tone?: ToastTone) => void
  onMutated: () => void
}

type OutputTone = 'idle' | 'loading' | 'success' | 'error'

interface OutputState {
  text: string
  status: string
  tone: OutputTone
}

const IDLE_OUTPUT: OutputState = {
  text: '等待测试。提交一次搜索或抓取后，结果会显示在这里。',
  status: '等待测试',
  tone: 'idle',
}

const FIELD_LABEL = 'flex items-center justify-between gap-2.5 text-xs leading-[1.4] font-medium text-fg-2'
const FIELD_HINT = 'text-xs font-normal text-fg-3'
const SMALL_BTN = 'btn btn-secondary h-8 gap-1.5 rounded-lg px-2.5 text-xs'

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : '请求失败，请稍后重试'
}

export function PlaygroundView({ onToast, onMutated }: PlaygroundViewProps) {
  const [queryText, setQueryText] = useState('')
  const [timeRange, setTimeRange] = useState('')
  const [language, setLanguage] = useState('zh-CN')
  const [searchMode, setSearchMode] = useState('search')
  const [url, setUrl] = useState('')
  const [maxChars, setMaxChars] = useState('12000')
  const [fetchMethod, setFetchMethod] = useState('auto')
  const [searching, setSearching] = useState(false)
  const [fetching, setFetching] = useState(false)
  const [output, setOutput] = useState<OutputState>(IDLE_OUTPUT)
  const [justCopied, setJustCopied] = useState(false)

  const busy = searching || fetching

  const handleSearch = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault()
    const queries = queryText
      .split('\n')
      .map((line) => line.trim())
      .filter(Boolean)
      .slice(0, 5)
    if (!queries.length) {
      setOutput({ text: '请至少输入一条查询词。', status: '参数缺失', tone: 'error' })
      return
    }
    setSearching(true)
    setOutput({ text: '正在搜索，请稍候…', status: '请求中', tone: 'loading' })
    try {
      const result = await cacheApi.testSearch(
        {
          query: queries,
          time_range: searchMode === 'research' ? undefined : timeRange || undefined,
          language: searchMode === 'research' ? undefined : language.trim() || undefined,
          mode: searchMode,
        },
        (event, data) => {
          if (event === 'cached') {
            const count = Array.isArray(data.results) ? data.results.length : 0
            setOutput({
              text: JSON.stringify(data, null, 2),
              status: `相似缓存预览 · ${count} 条 · 正在补充新鲜结果…`,
              tone: 'loading',
            })
          }
        },
      )
      const timingTotal = (result as { timings?: { total_ms?: number } }).timings?.total_ms
      const elapsed = typeof timingTotal === 'number' ? ` · ${timingTotal} ms` : ''
      const resultCount = Array.isArray(result.results) ? result.results.length : null
      setOutput({
        text: JSON.stringify(result, null, 2),
        status: resultCount !== null && resultCount === 0 ? `无结果${elapsed}` : `完成${elapsed}`,
        tone: 'success',
      })
      onMutated()
    } catch (error) {
      setOutput({ text: `失败：${messageOf(error)}`, status: '请求失败', tone: 'error' })
    } finally {
      setSearching(false)
    }
  }

  const handleFetch = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault()
    const target = url.trim()
    if (!target) {
      setOutput({ text: '请输入需要抓取的网页 URL。', status: '参数缺失', tone: 'error' })
      return
    }
    setFetching(true)
    setOutput({ text: '正在抓取网页并转换为 Markdown…', status: '请求中', tone: 'loading' })
    try {
      const parsedMaxChars = Number(maxChars)
      const result = await cacheApi.testFetch({
        url: target,
        method: fetchMethod,
        max_chars:
          Number.isFinite(parsedMaxChars) && parsedMaxChars >= 500
            ? Math.min(50000, Math.floor(parsedMaxChars))
            : undefined,
      })
      const item = result.results[0]
      if (!item || item.status === 'error') {
        setOutput({
          text: JSON.stringify(result, null, 2),
          status: item?.error_code ? `抓取失败 · ${item.error_code}` : '抓取失败',
          tone: 'error',
        })
      } else {
        const elapsed = ` · ${item.ms} ms`
        const cached = item.cache_status === 'hit' ? ' · 缓存命中' : ''
        const requiresJs = Boolean(item.requires_js)
        const rendered = item.method === 'obscura'
        const truncated = item.truncated ? ' · 已截断' : ''
        setOutput({
          text: JSON.stringify(result, null, 2),
          status: requiresJs
            ? `需要 JavaScript 渲染${cached}${truncated}`
            : rendered
              ? `已由 Obscura 渲染${elapsed}${cached}${truncated}`
              : `完成${elapsed}${cached}${truncated}`,
          tone: requiresJs ? 'error' : 'success',
        })
      }
      onMutated()
    } catch (error) {
      setOutput({ text: `失败：${messageOf(error)}`, status: '请求失败', tone: 'error' })
    } finally {
      setFetching(false)
    }
  }

  const handleCopy = async () => {
    try {
      await copyToClipboard(output.text)
      setJustCopied(true)
      onToast('已复制响应结果', 'success')
      window.setTimeout(() => setJustCopied(false), 1600)
    } catch (error) {
      onToast(messageOf(error), 'error')
    }
  }

  const dotTone: DotTone =
    output.tone === 'success' ? 'ok' : output.tone === 'error' ? 'error' : 'muted'
  const badgeTone =
    output.tone === 'success'
      ? 'bg-ok/8 text-[#a6dcc0]'
      : output.tone === 'error'
        ? 'bg-danger/10 text-[#f2a4a4]'
        : 'bg-white/5 text-fg-2'

  return (
    <div className="animate-view-in">
      <PageHeader
        eyebrow="PLAYGROUND"
        title="在线测试台"
        description="直接调用搜索与网页抓取，查看原始响应结果。"
      />

      <div className="grid grid-cols-[minmax(0,1.2fr)_minmax(0,1fr)] items-stretch gap-4 max-[1000px]:grid-cols-1">
        <form
          className="flex min-w-0 flex-col gap-4 border-t border-line pt-4"
          onSubmit={(event) => void handleSearch(event)}
        >
          <div className="mb-0.5 flex items-start gap-3">
            <span className="grid size-[38px] shrink-0 place-items-center rounded-[11px] bg-white/6 text-fg-2" aria-hidden="true">
              <Search size={18} />
            </span>
            <div>
              <h2 className="m-0 text-[15.5px] leading-[1.4] font-semibold tracking-[-0.015em]">网页搜索</h2>
              <p className="mt-1 mb-0 text-[12.5px] leading-[1.55] text-fg-3">
                实时调用搜索服务，适合验证查询词与筛选参数。
              </p>
            </div>
          </div>

          <label className="flex min-w-0 flex-col gap-[7px]">
            <span className={FIELD_LABEL}>
              查询词
              <span className={FIELD_HINT}>每行一条，最多 5 条</span>
            </span>
            <textarea
              className="field-control textarea min-h-[132px]"
              rows={5}
              value={queryText}
              onChange={(event) => setQueryText(event.target.value)}
              onKeyDown={(event) => {
                if ((event.metaKey || event.ctrlKey) && event.key === 'Enter') {
                  event.preventDefault()
                  event.currentTarget.form?.requestSubmit()
                }
              }}
              placeholder={'输入查询词，每行一条\n例如：DuckDB full-text search'}
              disabled={searching}
            />
          </label>

          <div className="grid grid-cols-3 gap-3 max-[560px]:grid-cols-1">
            <label className="flex min-w-0 flex-col gap-[7px]">
              <span className={FIELD_LABEL}>搜索模式</span>
              <select
                className="select field-control"
                value={searchMode}
                onChange={(event) => setSearchMode(event.target.value)}
                disabled={searching}
              >
                <option value="search">search（增强检索）</option>
                <option value="research">research（深度检索）</option>
              </select>
            </label>
            <label className="flex min-w-0 flex-col gap-[7px]">
              <span className={FIELD_LABEL}>时间范围</span>
              <select
                className="select field-control"
                value={timeRange}
                onChange={(event) => setTimeRange(event.target.value)}
                disabled={searching}
              >
                <option value="">不限</option>
                <option value="day">最近一天</option>
                <option value="week">最近一周</option>
                <option value="month">最近一月</option>
                <option value="year">最近一年</option>
              </select>
            </label>
            <label className="flex min-w-0 flex-col gap-[7px]">
              <span className={FIELD_LABEL}>语言</span>
              <input
                className="field-control"
                value={language}
                onChange={(event) => setLanguage(event.target.value)}
                placeholder="zh-CN"
                disabled={searching}
              />
            </label>
          </div>

          <div className="mt-auto flex flex-wrap items-center justify-between gap-3 pt-0.5">
            <button type="submit" className="btn btn-primary" disabled={searching || fetching}>
              {searching ? <Loader2 size={15} className="animate-spin" aria-hidden="true" /> : <Search size={15} aria-hidden="true" />}
              {searching ? '搜索中…' : '搜索'}
            </button>
            <span className="inline-flex items-center gap-1 text-xs whitespace-nowrap text-fg-3">
              <kbd className="rounded-[5px] bg-white/6 px-1.5 py-0.5 font-mono text-[10.5px] leading-[1.4] text-fg-2">Ctrl</kbd>
              /
              <kbd className="rounded-[5px] bg-white/6 px-1.5 py-0.5 font-mono text-[10.5px] leading-[1.4] text-fg-2">⌘</kbd>
              +
              <kbd className="rounded-[5px] bg-white/6 px-1.5 py-0.5 font-mono text-[10.5px] leading-[1.4] text-fg-2">Enter</kbd>
            </span>
          </div>
        </form>

        <form
          className="flex min-w-0 flex-col gap-4 border-t border-line pt-4"
          onSubmit={(event) => void handleFetch(event)}
        >
          <div className="mb-0.5 flex items-start gap-3">
            <span className="grid size-[38px] shrink-0 place-items-center rounded-[11px] bg-white/6 text-fg-2" aria-hidden="true">
              <Globe2 size={18} />
            </span>
            <div>
              <h2 className="m-0 text-[15.5px] leading-[1.4] font-semibold tracking-[-0.015em]">网页抓取</h2>
              <p className="mt-1 mb-0 text-[12.5px] leading-[1.55] text-fg-3">
                获取网页正文并转换为干净的 Markdown，JavaScript 页面自动由 Obscura 渲染。
              </p>
            </div>
          </div>

          <label className="flex min-w-0 flex-col gap-[7px]">
            <span className={FIELD_LABEL}>URL</span>
            <input
              className="field-control"
              type="url"
              value={url}
              onChange={(event) => setUrl(event.target.value)}
              placeholder="https://example.com"
              disabled={fetching}
            />
          </label>

          <label className="flex min-w-0 flex-col gap-[7px]">
            <span className={FIELD_LABEL}>
              最大字符数
              <span className={FIELD_HINT}>默认 12,000，范围 500–50,000</span>
            </span>
            <input
              className="field-control"
              type="number"
              min={500}
              max={50000}
              step={500}
              value={maxChars}
              onChange={(event) => setMaxChars(event.target.value)}
              disabled={fetching}
            />
          </label>

          <label className="flex min-w-0 flex-col gap-[7px]">
            <span className={FIELD_LABEL}>
              抓取方式
              <span className={FIELD_HINT}>原生 RustXNG / Obscura / MCP</span>
            </span>
            <select
              className="select field-control"
              value={fetchMethod}
              onChange={(event) => setFetchMethod(event.target.value)}
              disabled={fetching}
            >
              <option value="auto">auto（HTTP → Obscura 回退）</option>
              <option value="http">http（仅静态 HTTP）</option>
              <option value="obscura">obscura（强制浏览器渲染）</option>
              <option value="read_page">read_page（RustXNG 正文抽取）</option>
              <option value="scrape_page">scrape_page（RustXNG Markdown）</option>
              <option value="parallel">parallel（Parallel MCP）</option>
              <option value="firecrawl">firecrawl（Firecrawl MCP）</option>
              <option value="context">context（Context.dev MCP）</option>
            </select>
          </label>

          <div className="flex flex-col gap-2.5 border-y border-line py-4">
            {[
              '原生 RustXNG read_page / scrape_page、Obscura 与 MCP 抓取可选',
              'auto 先静态 HTTP，正文不足时自动回退 Obscura 渲染',
              '单批最多 20 个 URL 并发，按方式独立缓存并记录实际线路',
            ].map((text) => (
              <div className="flex items-start gap-2.5 text-xs leading-[1.55] text-fg-2" key={text}>
                <Check size={15} className="mt-[3px] shrink-0 text-ok" aria-hidden="true" />
                <span>{text}</span>
              </div>
            ))}
            <div className="mt-1 flex flex-wrap gap-1.5">
              {['20 路并发', 'read_page', 'scrape_page', 'Obscura'].map((chip) => (
                <span className="inline-flex h-6 items-center rounded-md bg-white/[0.055] px-2 font-mono text-[11px] whitespace-nowrap text-fg-3" key={chip}>
                  {chip}
                </span>
              ))}
            </div>
          </div>

          <div className="mt-auto flex flex-wrap items-center justify-between gap-3 pt-0.5">
            <button type="submit" className="btn btn-primary" disabled={fetching || searching}>
              {fetching ? <Loader2 size={15} className="animate-spin" aria-hidden="true" /> : <Globe2 size={15} aria-hidden="true" />}
              {fetching ? '抓取中…' : '抓取为 Markdown'}
            </button>
          </div>
        </form>
      </div>

      <section className="mt-6 border-t border-line pt-4">
        <div className="mb-3.5 flex flex-wrap items-center justify-between gap-3.5">
          <div className="flex items-center gap-2.5">
            <span className="grid size-8 shrink-0 place-items-center rounded-[9px] bg-white/6 text-fg-2" aria-hidden="true">
              <Terminal size={16} />
            </span>
            <div>
              <span className="eyebrow text-[10px]">OUTPUT</span>
              <h2 className="mt-0.5 mb-0 text-[15px] leading-[1.35] font-semibold tracking-[-0.015em]">响应结果</h2>
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-2 max-[460px]:w-full">
            <span className={cx('inline-flex h-[26px] items-center gap-1.5 rounded-full px-2.5 text-xs leading-none tabular-nums whitespace-nowrap', badgeTone)}>
              <i className={dotClass(dotTone)} aria-hidden="true" />
              {output.status}
            </span>
            <button
              type="button"
              className="btn btn-ghost h-8 gap-1.5 rounded-lg px-2.5 text-xs"
              onClick={() => {
                setOutput(IDLE_OUTPUT)
                setJustCopied(false)
              }}
              disabled={output.tone === 'idle' || output.tone === 'loading'}
            >
              <Eraser size={14} aria-hidden="true" />
              清空
            </button>
            <button
              type="button"
              className={SMALL_BTN}
              onClick={() => void handleCopy()}
              disabled={output.tone === 'idle' || output.tone === 'loading' || busy}
            >
              {justCopied ? <Check size={14} aria-hidden="true" /> : <ClipboardCopy size={14} aria-hidden="true" />}
              {justCopied ? '已复制' : '复制'}
            </button>
          </div>
        </div>
        <pre
          id="testOutput"
          className={cx(
            'm-0 min-h-[200px] max-h-[480px] overflow-auto rounded-xl bg-[#0d0d0f] p-[18px] font-mono text-xs leading-[1.7] break-words whitespace-pre-wrap tab-size-2 text-[#d7d7dd] shadow-[inset_0_0_0_1px_rgba(255,255,255,0.035)] focus-visible:ring-2 focus-visible:ring-accent/85 focus-visible:ring-offset-2 focus-visible:ring-offset-surface focus-visible:outline-none max-md:min-h-[170px] max-md:p-3.5',
            output.tone === 'idle' && 'text-fg-3',
            output.tone === 'error' && 'text-[#efb0b0]',
          )}
          tabIndex={0}
        >
          {output.text}
        </pre>
      </section>
    </div>
  )
}
