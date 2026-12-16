import type { ReactNode } from 'react'
import {
  Activity,
  ArrowRight,
  ArrowUpRight,
  Clock3,
  Inbox,
  RefreshCw,
  TriangleAlert,
} from 'lucide-react'
import type { CacheEntry, OverviewData, ViewName } from '../types'
import type { EntryActions } from '../components/EntryRow'
import { EntryRow } from '../components/EntryRow'
import { PageHeader, SectionHeading } from '../components/PageHeader'
import { EmptyState, SkeletonRows } from '../components/EmptyState'
import {
  ActivityTrendCard,
  CacheHealthCard,
  HitRateCard,
  TopQueriesCard,
} from '../components/OverviewCharts'
import { ProxyHealthPanel } from '../components/HealthPanels'
import {
  count,
  entryMeta,
  entryStatus,
  formatClock,
  formatShortDate,
  safeUrl,
} from '../lib/format'
import { cx, dotClass } from '../lib/dom'

interface OverviewViewProps extends EntryActions {
  data: OverviewData | null
  loading: boolean
  error: string
  updatedAt: Date | null
  onReload: () => void
  onNavigate: (view: ViewName) => void
}

interface SidePanelProps {
  children: ReactNode
  className?: string
}

function SidePanel({ children, className }: SidePanelProps) {
  return (
    <section className={cx('min-w-0 border-t border-line pt-4', className)}>
      {children}
    </section>
  )
}

interface LatestPanelProps {
  entry?: CacheEntry
  loading: boolean
  unavailable: boolean
  onOpenDetail: (key: string) => void
}

function LatestPanel({ entry, loading, unavailable, onOpenDetail }: LatestPanelProps) {
  if (loading && !entry) {
    return (
      <SidePanel>
        <SectionHeading eyebrow="LATEST CACHE" title="最新缓存" />
        <div className="flex flex-col gap-2.5" aria-hidden="true">
          <span className="skeleton h-3.5 w-[85%]" />
          <span className="skeleton h-3.5 w-[55%]" />
          <span className="skeleton h-2.5 w-[45%]" />
          <span className="skeleton mt-2 h-2.5 w-[90%]" />
        </div>
      </SidePanel>
    )
  }

  if (!entry) {
    return (
      <SidePanel>
        <SectionHeading eyebrow="LATEST CACHE" title="最新缓存" />
        <EmptyState
          compact
          icon={unavailable ? <TriangleAlert size={18} /> : <Inbox size={18} />}
          title={unavailable ? '暂时无法读取最新缓存' : '还没有缓存记录'}
          description={
            unavailable ? '请检查服务状态后刷新重试。' : '运行一次搜索后，最新缓存会显示在这里。'
          }
        />
      </SidePanel>
    )
  }

  const status = entryStatus(entry)
  const lead = entry.results?.[0]
  const leadUrl = safeUrl(lead?.url)

  return (
    <SidePanel>
      <SectionHeading
        eyebrow="LATEST CACHE"
        title="最新缓存"
        aside={
          <span className="inline-flex items-center gap-1.5 text-[11.5px] whitespace-nowrap text-fg-2">
            <i className={dotClass(status.tone)} aria-hidden="true" />
            {status.label}
          </span>
        }
      />

      <h3 className="m-0">
        <button
          type="button"
          className="line-clamp-2 block w-full cursor-pointer border-0 bg-transparent p-0 text-left text-[15px] leading-[1.5] font-semibold tracking-[-0.012em] break-words text-fg hover:underline hover:underline-offset-[3px] hover:decoration-white/30"
          onClick={() => onOpenDetail(entry.cache_key)}
          title={entry.query}
        >
          {entry.query}
        </button>
      </h3>

      <p className="mt-2 mb-0 flex flex-wrap items-center gap-x-1.5 gap-y-1 text-xs leading-normal text-fg-3">
        {entryMeta(entry)}
        <span className="text-fg-4" aria-hidden="true">·</span>
        {count(entry.result_count)} 条结果
      </p>

      {lead ? (
        <div className="mt-3.5 border-t border-line pt-3.5">
          <span className="text-[11.5px] text-fg-3">首条结果</span>
          <div className="mt-1.5">
            {leadUrl ? (
              <a
                href={leadUrl}
                target="_blank"
                rel="noreferrer"
                className="group/link inline-flex items-start gap-1.5 text-[13px] leading-normal font-medium break-words text-fg no-underline hover:underline hover:underline-offset-[3px] hover:decoration-white/35"
              >
                {lead.title || leadUrl}
                <ArrowUpRight
                  size={13}
                  className="mt-0.5 shrink-0 text-fg-3 transition-transform duration-150 group-hover/link:-translate-y-px group-hover/link:translate-x-px"
                  aria-hidden="true"
                />
              </a>
            ) : (
              <strong className="text-[13px] leading-normal font-medium text-fg">
                {lead.title || '首条搜索结果'}
              </strong>
            )}
            {lead.snippet ? (
              <p className="mt-1.5 mb-0 line-clamp-2 text-xs leading-[1.65] text-fg-2">{lead.snippet}</p>
            ) : null}
          </div>
        </div>
      ) : null}

      <div className="mt-3.5 flex items-center justify-between gap-3 border-t border-line pt-3">
        <span className="text-xs whitespace-nowrap text-fg-3">缓存于 {formatShortDate(entry.cached_at)}</span>
        <button
          type="button"
          className="btn btn-secondary h-8 shrink-0 gap-1.5 rounded-lg px-2.5 text-xs"
          onClick={() => onOpenDetail(entry.cache_key)}
        >
          查看详情
          <ArrowUpRight size={13} aria-hidden="true" />
        </button>
      </div>
    </SidePanel>
  )
}

interface ExpiringPanelProps {
  items: OverviewData['expiring_soon']
  onOpenDetail: (key: string) => void
}

function ExpiringPanel({ items, onOpenDetail }: ExpiringPanelProps) {
  if (!items.length) return null
  return (
    <SidePanel>
      <SectionHeading
        eyebrow="EXPIRING / 24H"
        title="即将过期"
        aside={
          <span className="inline-flex h-[25px] items-center rounded-full bg-white/6 px-2.5 text-xs leading-none font-medium tabular-nums whitespace-nowrap text-fg-2">
            {items.length}
          </span>
        }
      />
      <div className="-mx-2 flex flex-col gap-0.5">
        {items.slice(0, 5).map((item) => (
          <button
            type="button"
            className="flex w-full cursor-pointer items-center justify-between gap-3 rounded-lg p-2 text-left text-fg-2 transition-colors duration-150 hover:bg-white/5 hover:text-fg"
            key={item.cache_key}
            onClick={() => onOpenDetail(item.cache_key)}
          >
            <span className="line-clamp-2 text-[13px] leading-normal break-words">{item.query}</span>
            <span className="inline-flex shrink-0 items-center gap-1.5 font-mono text-[11.5px] whitespace-nowrap text-fg-3">
              <Clock3 size={12} aria-hidden="true" />
              {formatShortDate(item.expires_at)}
            </span>
          </button>
        ))}
      </div>
    </SidePanel>
  )
}

export function OverviewView({
  data,
  loading,
  error,
  updatedAt,
  onReload,
  onNavigate,
  ...entryActions
}: OverviewViewProps) {
  const entries = (data?.entries ?? []).slice(1, 6)
  const pending = loading && !data
  const unavailable = Boolean(error) && !data

  return (
    <div className="animate-view-in">
      <PageHeader
        eyebrow="ADMIN CONSOLE"
        title="管理后台"
        description="以命中趋势、查询构成、缓存健康度与代理状态为核心，快速判断搜索服务的表现。"
      >
        <span className="font-mono text-[11.5px] tabular-nums whitespace-nowrap text-fg-3 max-[640px]:flex-1">
          {loading ? '正在同步…' : updatedAt ? `更新于 ${formatClock(updatedAt)}` : ''}
        </span>
        <button
          type="button"
          className="btn btn-secondary size-[38px] shrink-0 px-0"
          onClick={onReload}
          disabled={loading}
          aria-label="刷新数据"
          title="刷新数据"
        >
          <RefreshCw size={16} className={loading ? 'animate-spin' : undefined} aria-hidden="true" />
        </button>
      </PageHeader>

      {error ? (
        <div
          className="mb-4 flex items-center gap-2.5 rounded-[10px] bg-danger/10 px-3.5 py-2.5 text-[13px] leading-normal text-[#f3b0b0]"
          role="alert"
        >
          <TriangleAlert size={16} className="shrink-0" aria-hidden="true" />
          <span>
            刷新概览失败：{error}。{data ? '当前显示的是上一次的数据。' : ''}
          </span>
        </div>
      ) : null}

      {unavailable && !loading ? (
        <section className="border-t border-line pt-4">
          <EmptyState
            icon={<TriangleAlert size={20} />}
            title="暂时无法读取可视化数据"
            description="请检查服务连接后重试。"
            action={
              <button type="button" className="btn btn-secondary h-8 rounded-lg px-2.5 text-xs" onClick={onReload}>
                重新加载
              </button>
            }
          />
        </section>
      ) : (
        <>
          <section
            aria-label="缓存可视化分析"
            className="grid grid-cols-12 gap-5 max-[1180px]:gap-4 max-md:gap-3.5"
          >
            <div className="col-span-12 lg:col-span-8">
              <ActivityTrendCard data={data} />
            </div>
            <div className="col-span-12 lg:col-span-4">
              <HitRateCard data={data} />
            </div>
            <div className="col-span-12 lg:col-span-4">
              <CacheHealthCard data={data} />
            </div>
            <div className="col-span-12 lg:col-span-8 xl:col-span-4">
              <TopQueriesCard data={data} onOpenDetail={entryActions.onOpenDetail} />
            </div>
            <div className="col-span-12 xl:col-span-4">
              <ProxyHealthPanel
                embedded
                items={data ? (data.proxy_health ?? []) : null}
                loading={loading}
              />
            </div>
          </section>

          <div className="mt-5 grid grid-cols-[minmax(0,1.85fr)_minmax(0,1fr)] items-start gap-5 max-[1000px]:grid-cols-1 max-md:mt-3.5 max-md:gap-3.5">
            <section className="min-w-0 border-t border-line pt-4" id="activity">
              <SectionHeading
                eyebrow="RECENT ACTIVITY"
                title="缓存动态"
                aside={
                  <span className="text-xs whitespace-nowrap text-fg-3">
                    {data ? `${count(data.matched)} 条记录` : '—'}
                  </span>
                }
              />

              <div className="entry-list flex min-h-20 flex-col">
                {pending ? (
                  <SkeletonRows rows={5} />
                ) : unavailable ? (
                  <EmptyState
                    icon={<TriangleAlert size={20} />}
                    title="暂时无法读取缓存动态"
                    description="请检查服务连接后重试。"
                    action={
                      <button
                        type="button"
                        className="btn btn-secondary h-8 rounded-lg px-2.5 text-xs"
                        onClick={onReload}
                      >
                        重新加载
                      </button>
                    }
                  />
                ) : entries.length ? (
                  entries.map((entry) => <EntryRow key={entry.cache_key} entry={entry} {...entryActions} />)
                ) : (
                  <EmptyState
                    compact
                    icon={<Activity size={18} />}
                    title="暂无更多缓存动态"
                    description="新的搜索缓存会按时间顺序出现在这里。"
                  />
                )}
              </div>

              <button
                type="button"
                className="btn btn-ghost mt-1 h-10 w-full justify-between rounded-none border-t border-line px-0 text-xs text-fg-2 hover:bg-transparent hover:text-fg"
                onClick={() => onNavigate('cache')}
              >
                打开缓存管理
                <ArrowRight size={15} aria-hidden="true" />
              </button>
            </section>

            <aside className="grid min-w-0 gap-4">
              <LatestPanel
                entry={data?.entries[0]}
                loading={loading}
                unavailable={unavailable}
                onOpenDetail={entryActions.onOpenDetail}
              />
              <ExpiringPanel items={data?.expiring_soon ?? []} onOpenDetail={entryActions.onOpenDetail} />
            </aside>
          </div>
        </>
      )}
    </div>
  )
}
