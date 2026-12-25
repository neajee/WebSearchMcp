import type { ReactNode } from 'react'
import { Activity, Database, Flame } from 'lucide-react'
import type { DailyPoint, HotHit, OverviewData } from '../types'
import { EmptyState } from './EmptyState'
import { cx, dotClass } from '../lib/dom'
import { count, formatBytes, formatDurationMs, formatMs, formatShortDate, formatRate } from '../lib/format'

const CARD = 'flex min-w-0 flex-col border-t border-line pt-4'

function CardHeader({ eyebrow, title, aside }: { eyebrow: string; title: string; aside?: ReactNode }) {
  return (
    <div className="mb-4 flex flex-wrap items-start justify-between gap-x-3 gap-y-2">
      <div>
        <span className="eyebrow">{eyebrow}</span>
        <h2 className="mt-1 mb-0 text-base leading-[1.35] font-semibold tracking-[-0.015em]">{title}</h2>
      </div>
      {aside ? <div className="flex shrink-0 flex-wrap items-center gap-2 pt-0.5">{aside}</div> : null}
    </div>
  )
}

function CardSkeleton({ height }: { height: number }) {
  return (
    <section className={CARD} aria-hidden="true">
      <div className="mb-4 flex flex-col gap-2">
        <span className="skeleton h-2.5 w-24" />
        <span className="skeleton h-4 w-32" />
      </div>
      <span className="skeleton w-full rounded-xl" style={{ height }} />
    </section>
  )
}

function Legend({ tone, label }: { tone: 'exact' | 'similar' | 'miss'; label: string }) {
  return (
    <span className="inline-flex items-center gap-1.5 text-xs whitespace-nowrap text-fg-3">
      <i className={dotClass(tone)} aria-hidden="true" />
      {label}
    </span>
  )
}

function Kpi({ label, value }: { label: string; value: string }) {
  return (
    <div className="min-w-0">
      <div className="text-xs leading-[1.4] text-fg-3">{label}</div>
      <div className="mt-1 font-mono text-2xl leading-[1.2] font-medium tracking-[-0.04em] tabular-nums text-fg max-sm:text-[22px]">
        {value}
      </div>
    </div>
  )
}

const SEGMENT_CLASS: Record<string, string> = {
  exact: 'bg-accent',
  similar: 'bg-violet-hit',
  miss: 'bg-[#55555e]',
}
const SEGMENT_COLOR: Record<string, string> = {
  exact: 'var(--color-accent)',
  similar: 'var(--color-violet-hit)',
  miss: '#55555e',
}

function dayTotal(day: DailyPoint): number {
  return day.exact + day.similar + day.misses
}

function shortDay(day: string): string {
  return day.slice(5).replace('-', '/')
}

function dayTitle(day: DailyPoint): string {
  return `${day.day} · 精确 ${day.exact} · 相似 ${day.similar} · 未命中 ${day.misses}`
}

function cellColor(day: DailyPoint): string | undefined {
  if (!dayTotal(day)) return undefined
  if (day.exact > 0) return 'var(--color-accent)'
  if (day.similar > 0) return 'var(--color-violet-hit)'
  return '#55555e'
}

function activeRows(days: DailyPoint[], active: DailyPoint[], today: string) {
  const max = Math.max(1, ...active.map(dayTotal))
  return (
    <div className="flex h-[200px] flex-col">
      <div className="flex min-h-0 flex-1 flex-col justify-center gap-4 border-y border-line px-1 py-4">
        {active.map((item) => {
          const total = dayTotal(item)
          const isToday = item.day === today
          return (
            <div
              className="grid grid-cols-[48px_minmax(0,1fr)_auto] items-center gap-3 max-sm:grid-cols-[40px_minmax(0,1fr)_auto] max-sm:gap-2"
              key={item.day}
              title={dayTitle(item)}
            >
              <span
                className={cx(
                  'font-mono text-xs whitespace-nowrap',
                  isToday ? 'font-semibold text-fg' : 'text-fg-3',
                )}
              >
                {isToday ? '今天' : shortDay(item.day)}
              </span>
              <div className="h-5 overflow-hidden rounded-full bg-white/[0.06] max-sm:h-4">
                <div
                  className="flex h-full min-w-3 overflow-hidden rounded-full"
                  style={{ width: `${Math.max(6, (total / max) * 100)}%` }}
                >
                  {(
                    [
                      ['exact', item.exact],
                      ['similar', item.similar],
                      ['miss', item.misses],
                    ] as const
                  ).map(([kind, value]) =>
                    value > 0 ? (
                      <i
                        key={kind}
                        className={cx('block h-full min-w-[2px]', SEGMENT_CLASS[kind])}
                        style={{ flexGrow: value }}
                      />
                    ) : null,
                  )}
                </div>
              </div>
              <span className="font-mono text-[13px] tabular-nums whitespace-nowrap text-fg-2">
                {count(total)}
                <small className="font-sans text-[11.5px] text-fg-3"> 次</small>
              </span>
            </div>
          )
        })}
      </div>
      <div className="mt-4 flex items-center gap-3">
        <span className="font-mono text-[10.5px] whitespace-nowrap text-fg-4">14 天前</span>
        <div className="grid flex-1 grid-cols-[repeat(14,minmax(0,1fr))] gap-1.5">
          {days.map((item) => {
            const total = dayTotal(item)
            const isToday = item.day === today
            return (
              <span
                key={item.day}
                className={cx('h-2 rounded-full bg-white/[0.055]', isToday && 'ring-1 ring-white/35')}
                style={{ backgroundColor: cellColor(item) }}
                title={dayTitle(item)}
                aria-label={total ? dayTitle(item) : `${item.day} 无查询`}
              />
            )
          })}
        </div>
        <span className="font-mono text-[10.5px] whitespace-nowrap text-fg-4">今天</span>
      </div>
    </div>
  )
}

function denseBars(days: DailyPoint[], today: string) {
  const max = Math.max(1, ...days.map(dayTotal))
  const BAR_HEIGHT = 156
  const heightFor = (value: number) => (value > 0 ? Math.max(4, (value / max) * BAR_HEIGHT) : 0)
  return (
    <div className="flex flex-col">
      <div className="grid grid-cols-[28px_minmax(0,1fr)] gap-2">
        <div
          className="flex h-[156px] flex-col justify-between text-right font-mono text-[10.5px] leading-none text-fg-4"
          aria-hidden="true"
        >
          <span>{max}</span>
          <span>{Math.ceil(max / 2)}</span>
          <span>0</span>
        </div>
        <div className="relative h-[156px]">
          <div className="pointer-events-none absolute inset-0 flex flex-col justify-between" aria-hidden="true">
            <span className="border-t border-white/[0.055]" />
            <span className="border-t border-white/[0.055]" />
            <span className="border-t border-white/[0.055]" />
          </div>
          <div className="absolute inset-0 flex items-end gap-1.5 max-sm:gap-1">
            {days.map((item) => {
              const total = dayTotal(item)
              const isToday = item.day === today
              return (
                <div
                  className="flex h-full min-w-0 flex-1 flex-col items-center justify-end"
                  key={item.day}
                  title={dayTitle(item)}
                >
                  <div
                    className={cx(
                      'flex h-full w-full max-w-[24px] flex-col justify-end overflow-hidden rounded-[5px] bg-white/[0.025] max-sm:max-w-none',
                      isToday && 'bg-white/[0.05]',
                    )}
                  >
                    {total === 0 ? (
                      <span className="mx-auto mb-1.5 block size-1 rounded-full bg-white/15" aria-hidden="true" />
                    ) : (
                      <>
                        {item.misses > 0 ? (
                          <i className="block w-full bg-[#55555e]" style={{ height: `${heightFor(item.misses)}px` }} />
                        ) : null}
                        {item.similar > 0 ? (
                          <i className="block w-full bg-violet-hit" style={{ height: `${heightFor(item.similar)}px` }} />
                        ) : null}
                        {item.exact > 0 ? (
                          <i className="block w-full bg-accent" style={{ height: `${heightFor(item.exact)}px` }} />
                        ) : null}
                      </>
                    )}
                  </div>
                </div>
              )
            })}
          </div>
        </div>
      </div>
      <div className="mt-2.5 grid grid-cols-[28px_minmax(0,1fr)] gap-2" aria-hidden="true">
        <span />
        <div className="grid grid-cols-[repeat(14,minmax(0,1fr))] gap-1.5">
          {days.map((item, index) => {
            const isToday = item.day === today
            const showLabel = (index % 2 === 0 && index < days.length - 2) || isToday
            return (
              <span
                className={cx(
                  'text-center font-mono text-[10.5px] whitespace-nowrap',
                  isToday ? 'font-semibold text-fg-2' : 'text-fg-4',
                )}
                key={item.day}
              >
                {isToday ? '今天' : showLabel ? shortDay(item.day) : ''}
              </span>
            )
          })}
        </div>
      </div>
    </div>
  )
}

export function ActivityTrendCard({ data }: { data: OverviewData | null }) {
  if (!data) return <CardSkeleton height={196} />
  const days = data.daily ?? []
  const exact = days.reduce((sum, item) => sum + item.exact, 0)
  const similar = days.reduce((sum, item) => sum + item.similar, 0)
  const misses = days.reduce((sum, item) => sum + item.misses, 0)
  const active = days.filter((item) => dayTotal(item) > 0)
  const sparse = active.length > 0 && active.length < 4
  const today = new Date().toISOString().slice(0, 10)
  const hitRate = formatRate(data.hit_rate_14d)

  return (
    <section className={cx(CARD, 'h-full')}>
      <CardHeader
        eyebrow="ACTIVITY / 14 DAYS"
        title="查询与命中趋势"
        aside={
          <>
            {sparse ? <span className="text-xs whitespace-nowrap text-fg-3">活跃日视图</span> : null}
            <Legend tone="exact" label="精确" />
            <Legend tone="similar" label="相似" />
            <Legend tone="miss" label="未命中" />
          </>
        }
      />

      <div className="grid grid-cols-4 gap-3 border-b border-line pb-4 max-sm:grid-cols-2 max-sm:gap-y-3.5">
        <Kpi label="查询次数" value={count(data.total_lookups_14d)} />
        <Kpi label="命中次数" value={count(exact + similar)} />
        <Kpi label="命中率" value={hitRate} />
        <Kpi label="未命中" value={count(misses)} />
      </div>

      <div className="pt-5">
        {active.length === 0 ? (
          <div className="flex h-[200px] flex-col items-center justify-center gap-1.5 border-y border-line px-4 text-center">
            <span
              className="mb-1 grid size-9 place-items-center rounded-[10px] bg-white/5 text-fg-3"
              aria-hidden="true"
            >
              <Activity size={18} />
            </span>
            <strong className="text-[13px] leading-normal font-medium text-fg-2">近 14 天暂无查询记录</strong>
            <p className="m-0 max-w-[260px] text-xs leading-[1.55] text-fg-3">
              产生搜索命中或未命中后，趋势会显示在这里。
            </p>
          </div>
        ) : sparse ? (
          activeRows(days, active, today)
        ) : (
          denseBars(days, today)
        )}
      </div>
    </section>
  )
}

interface DonutSegment {
  value: number
  color: string
}

function DonutRing({
  segments,
  size = 168,
  stroke = 15,
  label,
  children,
}: {
  segments: DonutSegment[]
  size?: number
  stroke?: number
  label: string
  children: ReactNode
}) {
  const radius = (size - stroke) / 2
  const circumference = 2 * Math.PI * radius
  const total = segments.reduce((sum, segment) => sum + Math.max(0, segment.value), 0)
  const visible = segments.filter((segment) => segment.value > 0)
  const gap = visible.length > 1 ? 2 : 0
  let offset = 0

  return (
    <div className="relative shrink-0" style={{ width: size, height: size }} role="img" aria-label={label}>
      <svg viewBox={`0 0 ${size} ${size}`} className="size-full -rotate-90">
        <circle
          cx={size / 2}
          cy={size / 2}
          r={radius}
          fill="none"
          stroke="rgba(255,255,255,0.065)"
          strokeWidth={stroke}
        />
        {total > 0
          ? segments.map((segment, index) => {
              const fraction = Math.max(0, segment.value) / total
              if (fraction <= 0) return null
              const length = Math.max(0.5, fraction * circumference - gap)
              const element = (
                <circle
                  key={index}
                  cx={size / 2}
                  cy={size / 2}
                  r={radius}
                  fill="none"
                  stroke={segment.color}
                  strokeWidth={stroke}
                  strokeDasharray={`${length} ${circumference - length}`}
                  strokeDashoffset={-offset}
                />
              )
              offset += fraction * circumference
              return element
            })
          : null}
      </svg>
      <div className="absolute inset-0 flex flex-col items-center justify-center text-center">{children}</div>
    </div>
  )
}

export function HitRateCard({ data }: { data: OverviewData | null }) {
  if (!data) return <CardSkeleton height={264} />
  const days = data.daily ?? []
  const exact = days.reduce((sum, item) => sum + item.exact, 0)
  const similar = days.reduce((sum, item) => sum + item.similar, 0)
  const misses = days.reduce((sum, item) => sum + item.misses, 0)
  const total = exact + similar + misses
  const rate = data.total_lookups_14d > 0 || total > 0 ? data.hit_rate_14d : 0

  const segments: DonutSegment[] = [
    { value: exact, color: SEGMENT_COLOR.exact },
    { value: similar, color: SEGMENT_COLOR.similar },
    { value: misses, color: SEGMENT_COLOR.miss },
  ]

  return (
    <section className={cx(CARD, 'h-full')}>
      <CardHeader
        eyebrow="HIT RATE / 14 DAYS"
        title="查询构成"
        aside={<span className="text-xs whitespace-nowrap text-fg-3">近 14 天</span>}
      />

      <div className="flex flex-1 flex-col items-center justify-center gap-5 py-1">
        <DonutRing
          segments={segments}
          size={172}
          stroke={15}
          label={`精确命中 ${exact}，相似命中 ${similar}，未命中 ${misses}`}
        >
          <span className="font-mono text-[30px] leading-none font-medium tracking-[-0.05em] tabular-nums text-fg">
            {formatRate(rate)}
          </span>
          <span className="mt-1.5 text-xs text-fg-3">14 日命中率</span>
          <span className="mt-1 font-mono text-[11px] text-fg-4">
            {count(exact + similar)} / {count(total)}
          </span>
        </DonutRing>

        <div className="grid w-full grid-cols-3 gap-2">
          {(
            [
              ['精确命中', exact, 'exact'],
              ['相似命中', similar, 'similar'],
              ['未命中', misses, 'miss'],
            ] as const
          ).map(([label, value, tone]) => (
            <div
              className="flex min-w-0 flex-col items-center gap-1.5 px-2 py-1.5 text-center"
              key={tone}
            >
              <span className="flex items-center gap-1.5 text-[11.5px] leading-normal whitespace-nowrap text-fg-3">
                <i className={dotClass(tone)} aria-hidden="true" />
                {label}
              </span>
              <strong className="font-mono text-lg leading-none font-medium tabular-nums text-fg">
                {count(value)}
              </strong>
            </div>
          ))}
        </div>
      </div>

      <div className="mt-4 flex flex-wrap items-center justify-between gap-x-4 gap-y-1.5 border-t border-line pt-3.5 text-xs text-fg-3">
        <span>
          累计命中{' '}
          <b className="font-mono font-medium text-fg-2">{count(data.exact_hits + data.similar_hits)}</b> 次
        </span>
        <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
          <Database size={12} aria-hidden="true" />
          数据库缓存{' '}
          <b className="font-mono font-medium text-fg-2" title="当前数据库缓存占用空间">
            {formatBytes(data.database_bytes)}
          </b>
        </span>
        <span className="font-mono text-[11.5px]">
          精确 {count(data.exact_hits)} · 相似 {count(data.similar_hits)}
        </span>
      </div>
    </section>
  )
}

const TTL_BUCKET_COLORS = ['bg-ok', 'bg-ok/65', 'bg-ok/40', 'bg-white/18']

export function CacheHealthCard({ data }: { data: OverviewData | null }) {
  if (!data) return <CardSkeleton height={380} />
  const total = data.total ?? 0
  const fresh = data.fresh ?? 0
  const expired = data.expired ?? 0
  const rate = total > 0 ? Math.round((fresh / total) * 1000) / 10 : 0
  const segments: DonutSegment[] = [
    { value: fresh, color: 'var(--color-ok)' },
    { value: expired, color: '#3a3a42' },
  ]
  const buckets = data.ttl_buckets ?? []
  const expiring24h = data.expiring_24h_count ?? 0
  const lastCleanup = data.last_cleanup_at ? formatShortDate(data.last_cleanup_at) : '暂无记录'
  const lastCleanupCount = data.last_cleanup_count ?? 0
  const graceRaw = data.cleanup_grace_hours ?? 168
  const graceLabel = (Number.isInteger(graceRaw) ? String(graceRaw) : graceRaw.toFixed(1)) + ' 小时'
  const savedRequests = data.saved_requests ?? 0
  const savedMs = data.estimated_saved_ms ?? 0
  const samples = data.upstream_calls_sampled ?? 0
  const avgUpstream = data.avg_upstream_ms ?? 0

  return (
    <section className={cx(CARD, 'h-full')}>
      <CardHeader
        eyebrow="CACHE HEALTH"
        title="缓存健康度"
        aside={<span className="text-xs whitespace-nowrap text-fg-3">实时</span>}
      />

      <div className="flex flex-1 flex-col items-center justify-center gap-5 py-1">
        <DonutRing
          segments={segments}
          size={152}
          stroke={14}
          label={`有效缓存 ${fresh}，已过期 ${expired}，总计 ${total}`}
        >
          <span className="font-mono text-[27px] leading-none font-medium tracking-[-0.05em] tabular-nums text-fg">
            {rate}%
          </span>
          <span className="mt-1.5 text-xs text-fg-3">有效缓存</span>
        </DonutRing>

        <div className="grid w-full grid-cols-3 gap-2">
          {(
            [
              ['有效', fresh, 'ok'],
              ['已过期', expired, 'muted'],
              ['总记录', total, null],
            ] as const
          ).map(([label, value, tone]) => (
            <div
              className="flex min-w-0 flex-col items-center gap-1.5 px-2 py-1.5 text-center"
              key={label}
            >
              <span className="flex items-center gap-1.5 text-[11.5px] leading-normal whitespace-nowrap text-fg-3">
                {tone ? <i className={dotClass(tone)} aria-hidden="true" /> : null}
                {label}
              </span>
              <strong className="font-mono text-lg leading-none font-medium tabular-nums text-fg">
                {count(value)}
              </strong>
            </div>
          ))}
        </div>

        {buckets.length ? (
          <div className="w-full">
            <div className="mb-2 flex items-center justify-between gap-2 text-[11.5px] leading-normal text-fg-3">
              <span>TTL 分布</span>
              <span className="font-mono text-[11px]">有效 {count(fresh)} 条</span>
            </div>
            <div className="flex h-2 w-full overflow-hidden rounded-full bg-white/[0.05]" aria-hidden="true">
              {buckets.map((bucket, index) =>
                bucket.count > 0 ? (
                  <i
                    key={bucket.key}
                    className={cx('block h-full min-w-[3px]', TTL_BUCKET_COLORS[index % TTL_BUCKET_COLORS.length])}
                    style={{ flexGrow: bucket.count }}
                    title={`${bucket.label}：${bucket.count} 条`}
                  />
                ) : null,
              )}
            </div>
            <div className="mt-2.5 grid grid-cols-4 gap-2 max-sm:grid-cols-2">
              {buckets.map((bucket, index) => (
                <div className="flex min-w-0 flex-col gap-0.5" key={bucket.key}>
                  <span className="flex items-center gap-1.5 text-[10.5px] leading-[1.35] whitespace-nowrap text-fg-3">
                    <i
                      className={cx(
                        'size-1.5 shrink-0 rounded-full',
                        TTL_BUCKET_COLORS[index % TTL_BUCKET_COLORS.length],
                      )}
                      aria-hidden="true"
                    />
                    {bucket.label}
                  </span>
                  <strong className="font-mono text-[13px] leading-normal font-medium tabular-nums text-fg-2">
                    {count(bucket.count)}
                  </strong>
                </div>
              ))}
            </div>
          </div>
        ) : null}
      </div>

      <div className="mt-4 grid w-full grid-cols-2 gap-x-5 gap-y-2.5 border-t border-line pt-3.5 text-xs">
        <div className="flex items-center justify-between gap-2">
          <span className="text-fg-3">24 小时内到期</span>
          <span className="font-mono tabular-nums text-fg-2">{count(expiring24h)}</span>
        </div>
        <div className="flex items-center justify-between gap-2">
          <span className="text-fg-3">上次清理</span>
          <span
            className="font-mono tabular-nums whitespace-nowrap text-fg-2"
            title={
              data.last_cleanup_trigger
                ? `${data.last_cleanup_trigger === 'manual' ? '手动清理' : '自动清理'}，清理 ${lastCleanupCount} 条`
                : '尚未执行过期清理'
            }
          >
            {lastCleanup}
            {lastCleanupCount > 0 ? ` · ${count(lastCleanupCount)}` : ''}
          </span>
        </div>
        <div
          className="flex items-center justify-between gap-2"
          title="缓存命中累计节省的上游搜索请求数"
        >
          <span className="text-fg-3">节省上游请求</span>
          <span className="font-mono tabular-nums text-fg-2">{count(savedRequests)} 次</span>
        </div>
        <div
          className="flex items-center justify-between gap-2"
          title={
            samples
              ? `按 ${samples} 次上游搜索的平均耗时 ${formatMs(avgUpstream)} 估算`
              : '暂无上游耗时样本，有新的搜索写入后开始估算'
          }
        >
          <span className="text-fg-3">估算节省耗时</span>
          <span className="font-mono tabular-nums whitespace-nowrap text-fg-2">
            {samples ? formatDurationMs(savedMs) : '—'}
          </span>
        </div>
      </div>

      <div className="mt-4 flex items-center justify-between gap-3 border-t border-line pt-3.5 text-xs text-fg-3">
        <span className="inline-flex items-center gap-2 whitespace-nowrap">
          <Database size={13} aria-hidden="true" />
          过期保留 {graceRaw > 0 ? graceLabel : '关闭'}
        </span>
      </div>
    </section>
  )
}

function topRows(items: HotHit[], onOpenDetail: (key: string) => void) {
  const max = Math.max(1, ...items.map((item) => item.total_hits))
  return (
    <ol className="m-0 flex list-none flex-col gap-0 p-0">
      {items.map((item, index) => (
        <li
          className={cx('flex flex-col gap-2', index > 0 && 'mt-3.5 border-t border-line pt-3.5')}
          key={item.cache_key}
        >
          <div className="flex items-center gap-2.5">
            <span
              className={cx(
                'inline-flex size-6 shrink-0 items-center justify-center rounded-[7px] font-mono text-[10.5px] font-medium',
                index === 0 ? 'bg-white/12 text-fg' : 'bg-white/[0.055] text-fg-3',
              )}
            >
              {String(index + 1).padStart(2, '0')}
            </span>
            <button
              type="button"
              className="line-clamp-1 min-w-0 flex-1 cursor-pointer border-0 bg-transparent p-0 text-left text-[13.5px] leading-[1.55] font-medium break-words text-fg hover:underline hover:underline-offset-[3px] hover:decoration-white/35"
              onClick={() => onOpenDetail(item.cache_key)}
              title={item.query}
            >
              {item.query}
            </button>
            <span className="shrink-0 font-mono text-xs tabular-nums whitespace-nowrap text-fg-2">
              {count(item.total_hits)}
              <small className="font-sans text-[11.5px] text-fg-3"> 次</small>
            </span>
          </div>
          <div className="flex items-center gap-3 pl-[34px] max-sm:gap-2 max-sm:pl-0">
            <div className="h-2 min-w-0 flex-1 overflow-hidden rounded-full bg-white/[0.05]">
              <div
                className="flex h-full min-w-2 overflow-hidden rounded-full"
                style={{ width: `${Math.max(5, (item.total_hits / max) * 100)}%` }}
              >
                {item.exact_hits > 0 ? (
                  <i className="block h-full bg-accent" style={{ flexGrow: item.exact_hits }} />
                ) : null}
                {item.similar_hits > 0 ? (
                  <i className="block h-full bg-violet-hit" style={{ flexGrow: item.similar_hits }} />
                ) : null}
              </div>
            </div>
            <span className="shrink-0 font-mono text-[11.5px] whitespace-nowrap text-fg-3">
              精确 {count(item.exact_hits)} · 相似 {count(item.similar_hits)}
            </span>
          </div>
        </li>
      ))}
    </ol>
  )
}

export function TopQueriesCard({
  data,
  onOpenDetail,
}: {
  data: OverviewData | null
  onOpenDetail: (key: string) => void
}) {
  if (!data) return <CardSkeleton height={190} />
  const active = (data.hot_hits ?? []).filter((item) => item.total_hits > 0).slice(0, 6)

  return (
    <section className={cx(CARD, 'h-full')}>
      <CardHeader
        eyebrow="TOP QUERIES"
        title="高命中缓存"
        aside={<span className="text-xs whitespace-nowrap text-fg-3">TOP 6</span>}
      />
      {active.length ? (
        <>
          {topRows(active, onOpenDetail)}
          <div className="mt-auto flex items-center justify-between gap-2 border-t border-line pt-3.5 text-xs text-fg-3">
            <span>按累计命中次数排序</span>
            <span className="font-mono text-[11.5px]">
              {count(active.length)} 个查询产生命中
            </span>
          </div>
        </>
      ) : (
        <EmptyState
          compact
          icon={<Flame size={18} />}
          title="暂无命中记录"
          description="缓存被再次命中后，会按热度排列在这里。"
        />
      )}
    </section>
  )
}
