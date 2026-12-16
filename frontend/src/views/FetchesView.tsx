import { useEffect, useState } from 'react'
import { Globe, Inbox, RefreshCw, RotateCcw, Search, SearchX, TriangleAlert } from 'lucide-react'
import { cacheApi } from '../api'
import { PageHeader } from '../components/PageHeader'
import { EmptyState, ErrorState, SkeletonRows } from '../components/EmptyState'
import { ProxyHealthPanel } from '../components/HealthPanels'
import type { CacheHealthResponse, FetchResponse, ViewName } from '../types'
import { cx } from '../lib/dom'
import { count, formatDateTime, formatShortDate } from '../lib/format'

interface FetchesViewProps {
  onNavigate: (view: ViewName) => void
}

interface AppliedFilters {
  q: string
  status: string
}

export function FetchesView({ onNavigate }: FetchesViewProps) {
  const [queryInput, setQueryInput] = useState('')
  const [statusInput, setStatusInput] = useState('all')
  const [applied, setApplied] = useState<AppliedFilters>({ q: '', status: 'all' })
  const [data, setData] = useState<FetchResponse | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [reloadTick, setReloadTick] = useState(0)
  const [proxyHealth, setProxyHealth] = useState<CacheHealthResponse['proxies'] | null>(null)
  const [healthLoading, setHealthLoading] = useState(true)
  const [healthError, setHealthError] = useState('')

  useEffect(() => {
    let active = true
    setHealthLoading(true)
    setHealthError('')
    cacheApi
      .health()
      .then((response) => {
        if (active) setProxyHealth(response.proxies ?? [])
      })
      .catch((err: unknown) => {
        if (active) setHealthError(err instanceof Error ? err.message : '读取代理健康失败')
      })
      .finally(() => {
        if (active) setHealthLoading(false)
      })
    return () => {
      active = false
    }
  }, [reloadTick])

  useEffect(() => {
    let active = true
    setLoading(true)
    setError('')
    const params = new URLSearchParams({ q: applied.q, status: applied.status, limit: '100' })
    cacheApi
      .fetches(params)
      .then((response) => {
        if (active) setData(response)
      })
      .catch((err: unknown) => {
        if (active) setError(err instanceof Error ? err.message : '读取抓取记录失败')
      })
      .finally(() => {
        if (active) setLoading(false)
      })
    return () => {
      active = false
    }
  }, [applied, reloadTick])

  const hasFilters = Boolean(applied.q) || applied.status !== 'all'

  const resetFilters = () => {
    setQueryInput('')
    setStatusInput('all')
    setApplied({ q: '', status: 'all' })
  }

  const resetDisabled = !hasFilters && !queryInput && statusInput === 'all'

  return (
    <div className="animate-view-in">
      <PageHeader
        eyebrow="FETCH HISTORY"
        title="抓取记录"
        description="查看网页抓取请求的状态、耗时、代理路由与失败原因。"
      >
        <span className="inline-flex h-[25px] items-center rounded-full bg-white/6 px-2.5 text-xs leading-none font-medium tabular-nums whitespace-nowrap text-fg-2">
          {data ? `${count(data.total)} 条记录` : '—'}
        </span>
        <button
          type="button"
          className="btn btn-secondary"
          onClick={() => setReloadTick((value) => value + 1)}
          disabled={loading}
        >
          <RefreshCw size={15} className={loading ? 'animate-spin' : undefined} aria-hidden="true" />
          刷新
        </button>
      </PageHeader>

      {healthLoading && !proxyHealth ? (
        <ProxyHealthPanel items={null} loading />
      ) : proxyHealth && proxyHealth.length ? (
        <ProxyHealthPanel items={proxyHealth} loading={healthLoading} error={healthError} />
      ) : healthError && !proxyHealth ? (
        <ProxyHealthPanel items={null} loading={false} error={healthError} />
      ) : null}

      <form
        className="mb-5"
        onSubmit={(event) => {
          event.preventDefault()
          setApplied({ q: queryInput.trim(), status: statusInput })
        }}
      >
        <div className="flex flex-wrap items-center gap-2.5">
          <div className="relative flex min-w-[200px] flex-1 items-center max-md:basis-full">
            <Search size={15} className="pointer-events-none absolute left-3 z-[1] text-fg-3" aria-hidden="true" />
            <input
              type="search"
              className="field-control pr-8 pl-9 [&::-webkit-search-cancel-button]:hidden"
              value={queryInput}
              onChange={(event) => setQueryInput(event.target.value)}
              placeholder="按 URL 筛选"
              aria-label="按 URL 筛选"
            />
          </div>
          <select
            className="select field-control w-[150px] shrink-0 max-md:w-auto max-md:min-w-[130px] max-md:flex-1"
            value={statusInput}
            onChange={(event) => setStatusInput(event.target.value)}
            aria-label="抓取状态"
          >
            <option value="all">全部状态</option>
            <option value="success">成功</option>
            <option value="failed">失败</option>
          </select>
          <button type="submit" className="btn btn-primary h-10 min-w-[76px] max-md:flex-1 max-md:basis-[92px]">
            筛选
          </button>
          <button
            type="button"
            className="btn btn-secondary h-10 min-w-[76px] gap-1.5 max-md:flex-1 max-md:basis-[92px]"
            onClick={resetFilters}
            disabled={resetDisabled}
          >
            <RotateCcw size={14} aria-hidden="true" />
            重置
          </button>
        </div>
      </form>

      <section className="border-t border-line pt-1">
        {error && data ? (
          <div
            className="my-3 flex items-center gap-2.5 rounded-[10px] bg-danger/10 px-3.5 py-2.5 text-[13px] leading-normal text-[#f3b0b0]"
            role="alert"
          >
            <span>刷新失败：{error}。当前显示的是上一次的数据。</span>
          </div>
        ) : null}

        {error && !data ? (
          <ErrorState message={error} onRetry={() => setReloadTick((value) => value + 1)} />
        ) : data === null ? (
          <SkeletonRows rows={5} variant="table" />
        ) : data.items.length === 0 ? (
          <EmptyState
            icon={hasFilters ? <SearchX size={20} /> : <Inbox size={20} />}
            title={hasFilters ? '没有符合条件的抓取记录' : '暂无抓取记录'}
            description={
              hasFilters
                ? '换一个 URL 关键词或状态试试，或清除当前筛选。'
                : '在在线测试台抓取网页后，请求状态与耗时会显示在这里。'
            }
            action={
              hasFilters ? (
                <button type="button" className="btn btn-secondary h-8 rounded-lg px-2.5 text-xs" onClick={resetFilters}>
                  清除筛选条件
                </button>
              ) : (
                <button
                  type="button"
                  className="btn btn-secondary h-8 gap-1.5 rounded-lg px-2.5 text-xs"
                  onClick={() => onNavigate('test')}
                >
                  <Globe size={14} aria-hidden="true" />
                  前往在线测试台
                </button>
              )
            }
          />
        ) : (
          <div
            className={cx(
              'overflow-x-auto transition-opacity duration-150',
              loading && 'opacity-60',
            )}
          >
            <table className="w-full min-w-[860px] border-collapse text-[13px]">
              <thead>
                <tr>
                  {['URL', '状态', '耗时', '代理', '失败原因', '时间'].map((head) => (
                    <th
                      key={head}
                      className="table-head px-3.5 py-3 text-left text-xs leading-[1.4] font-medium whitespace-nowrap text-fg-3 first:pl-[18px] last:pr-[18px]"
                    >
                      {head}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody className="[&>tr:last-child>td]:border-b-0">
                {data.items.map((item, index) => {
                  const failed = Boolean(item.error_type) || item.status === null || item.status >= 400
                  return (
                    <tr key={`${item.created_at}-${index}`} className="transition-colors duration-150 hover:bg-white/[0.028]">
                      <td className="table-cell w-[34%] max-w-[440px] px-3.5 py-3.5 align-middle leading-[1.55] text-fg-2 first:pl-[18px] last:pr-[18px]">
                        <span className="block overflow-hidden text-[13px] text-ellipsis whitespace-nowrap text-fg" title={item.url}>
                          {item.url}
                        </span>
                      </td>
                      <td className="table-cell px-3.5 py-3.5 align-middle leading-[1.55] text-fg-2 first:pl-[18px] last:pr-[18px]">
                        <span
                          className={cx(
                            'inline-flex h-6 items-center gap-1.5 rounded-[7px] px-2 font-mono text-[11.5px] font-medium whitespace-nowrap',
                            failed ? 'bg-danger/10 text-[#f2a4a4]' : 'bg-ok/8 text-[#a2ddc0]',
                          )}
                        >
                          <i className={cx('inline-block size-[7px] shrink-0 rounded-full', failed ? 'bg-danger' : 'bg-ok')} aria-hidden="true" />
                          {item.status !== null ? `HTTP ${item.status}` : '失败'}
                        </span>
                      </td>
                      <td className="table-cell px-3.5 py-3.5 align-middle font-mono text-xs leading-[1.55] whitespace-nowrap text-fg-2 first:pl-[18px] last:pr-[18px]">
                        {count(item.elapsed_ms)} ms
                      </td>
                      <td className="table-cell px-3.5 py-3.5 align-middle text-xs leading-[1.55] whitespace-nowrap text-fg-2 first:pl-[18px] last:pr-[18px]">
                        {item.proxy_port ? (
                          <span className="font-mono text-fg-3">:{item.proxy_port}</span>
                        ) : (
                          <span className="text-fg-3">直连</span>
                        )}
                      </td>
                      <td className="table-cell px-3.5 py-3.5 align-middle leading-[1.55] text-fg-2 first:pl-[18px] last:pr-[18px]">
                        {item.error_type ? (
                          <span className="inline-flex items-center gap-1.5 font-mono text-xs whitespace-nowrap text-[#f1a0a0]">
                            <TriangleAlert size={13} aria-hidden="true" />
                            {item.error_type}
                          </span>
                        ) : (
                          <span className="text-fg-3">—</span>
                        )}
                      </td>
                      <td
                        className="table-cell px-3.5 py-3.5 align-middle font-mono text-xs leading-[1.55] whitespace-nowrap text-fg-3 first:pl-[18px] last:pr-[18px]"
                        title={formatDateTime(item.created_at)}
                      >
                        {formatShortDate(item.created_at)}
                      </td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </div>
        )}
      </section>
    </div>
  )
}
