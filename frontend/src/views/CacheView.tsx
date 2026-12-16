import { useEffect, useMemo, useRef, useState } from 'react'
import {
  ChevronLeft,
  ChevronRight,
  Download,
  Eraser,
  Filter,
  Inbox,
  RefreshCw,
  Search,
  SearchX,
  Trash2,
  X,
} from 'lucide-react'
import { apiPath, cacheApi } from '../api'
import type { EntryActions } from '../components/EntryRow'
import { EntryRow } from '../components/EntryRow'
import { PageHeader } from '../components/PageHeader'
import { EmptyState, ErrorState, SkeletonRows } from '../components/EmptyState'
import type { OverviewData } from '../types'
import { cx, useInterval } from '../lib/dom'
import { count } from '../lib/format'

interface Filters {
  q: string
  category: string
  engine: string
  language: string
  timeRange: string
  hitType: string
  sort: string
  status: string
}

const DEFAULT_FILTERS: Filters = {
  q: '',
  category: '',
  engine: '',
  language: '',
  timeRange: '',
  hitType: '',
  sort: 'recent',
  status: 'all',
}

const PAGE_SIZES = [10, 20, 50]
const COL2 = 'col-span-2 min-w-0 max-[1000px]:col-span-4 max-md:col-span-6'
const COMPACT_SELECT = 'select field-control h-[34px] w-auto rounded-[9px] pr-7 pl-2.5 text-xs'

function buildParams(filters: Filters, page: number, limit: number): URLSearchParams {
  const params = new URLSearchParams({
    limit: String(limit),
    offset: String(page * limit),
    q: filters.q.trim(),
    status: filters.status || 'all',
    category: filters.category,
    engine: filters.engine.trim(),
    language: filters.language.trim(),
    time_range: filters.timeRange,
    hit_type: filters.hitType,
    sort: filters.sort || 'recent',
  })
  for (const [key, value] of [...params]) {
    if (!value) params.delete(key)
  }
  return params
}

function readInitialState(): { filters: Filters; page: number; limit: number } {
  const params = new URLSearchParams(window.location.search)
  const rawLimit = Number(params.get('limit') || 10)
  const limit = PAGE_SIZES.includes(rawLimit) ? rawLimit : 10
  const rawOffset = Math.max(0, Number(params.get('offset') || 0))
  const page = Number.isFinite(rawOffset) ? Math.floor(rawOffset / limit) : 0
  return {
    filters: {
      q: params.get('q') ?? '',
      category: params.get('category') ?? '',
      engine: params.get('engine') ?? '',
      language: params.get('language') ?? '',
      timeRange: params.get('time_range') ?? '',
      hitType: params.get('hit_type') ?? '',
      sort: params.get('sort') || 'recent',
      status: params.get('status') || 'all',
    },
    page: Number.isFinite(page) ? page : 0,
    limit,
  }
}

interface CacheViewProps extends EntryActions {
  dataVersion: number
  onBulkDelete: (keys: string[]) => void
  onClearExpired: () => void
  onClearAll: () => void
}

export function CacheView({
  dataVersion,
  onBulkDelete,
  onClearExpired,
  onClearAll,
  ...entryActions
}: CacheViewProps) {
  const initial = useMemo(readInitialState, [])
  const [filters, setFilters] = useState<Filters>(initial.filters)
  const [debounced, setDebounced] = useState<Filters>(initial.filters)
  const [page, setPage] = useState(initial.page)
  const [limit, setLimit] = useState(initial.limit)
  const [data, setData] = useState<OverviewData | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [reloadTick, setReloadTick] = useState(0)
  const [selected, setSelected] = useState<Set<string>>(() => new Set())
  const [autoRefresh, setAutoRefresh] = useState(false)
  const [refreshRate, setRefreshRate] = useState('10')
  const selectAllRef = useRef<HTMLInputElement>(null)

  useEffect(() => {
    const timer = window.setTimeout(() => setDebounced(filters), 260)
    return () => window.clearTimeout(timer)
  }, [filters])

  useEffect(() => {
    const params = buildParams(debounced, page, limit)
    const url = new URL(window.location.href)
    url.hash = 'cache'
    url.search = params.toString()
    window.history.replaceState(null, '', url)
  }, [debounced, page, limit])

  useEffect(() => {
    let active = true
    setLoading(true)
    setError('')
    const params = buildParams(debounced, page, limit)
    cacheApi
      .list(params)
      .then((response) => {
        if (!active) return
        setData(response)
        setSelected(new Set())
      })
      .catch((err: unknown) => {
        if (!active) return
        setError(err instanceof Error ? err.message : '读取缓存列表失败')
      })
      .finally(() => {
        if (active) setLoading(false)
      })
    return () => {
      active = false
    }
  }, [debounced, page, limit, reloadTick, dataVersion])

  useInterval(
    () => setReloadTick((value) => value + 1),
    autoRefresh ? Number(refreshRate) * 1000 : null,
  )

  const entries = data?.entries ?? null
  const matched = data?.matched ?? 0
  const totalPages = Math.max(1, Math.ceil(matched / limit))
  const allSelected = Boolean(entries?.length) && entries!.every((entry) => selected.has(entry.cache_key))
  const someSelected = Boolean(entries?.some((entry) => selected.has(entry.cache_key)))

  useEffect(() => {
    if (selectAllRef.current) {
      selectAllRef.current.indeterminate = someSelected && !allSelected
    }
  }, [someSelected, allSelected])

  const hasActiveFilters =
    Boolean(filters.q || filters.category || filters.engine || filters.language || filters.timeRange || filters.hitType) ||
    filters.sort !== 'recent' ||
    filters.status !== 'all'

  const patchFilter = <K extends keyof Filters>(key: K, value: Filters[K]) => {
    setFilters((current) => ({ ...current, [key]: value }))
    setPage(0)
  }

  const resetFilters = () => {
    setFilters({ ...DEFAULT_FILTERS })
    setPage(0)
  }

  const toggleSelect = (key: string, checked: boolean) => {
    setSelected((current) => {
      const next = new Set(current)
      if (checked) next.add(key)
      else next.delete(key)
      return next
    })
  }

  const toggleSelectAll = (checked: boolean) => {
    setSelected(checked && entries ? new Set(entries.map((entry) => entry.cache_key)) : new Set())
  }

  const exportData = (format: 'json' | 'csv') => {
    window.location.href = apiPath(`/cache/export?format=${format}`)
  }

  const changeLimit = (value: number) => {
    setLimit(value)
    setPage(0)
  }

  const startIndex = matched ? page * limit + 1 : 0
  const endIndex = Math.min((page + 1) * limit, matched)

  return (
    <div className="animate-view-in">
      <PageHeader eyebrow="CACHE" title="缓存管理" description="检索、筛选并维护本地缓存记录。">
        <label className="inline-flex cursor-pointer items-center gap-2 text-xs whitespace-nowrap text-fg-2 select-none" title="按固定间隔自动刷新当前列表">
          <input
            type="checkbox"
            className="peer sr-only"
            checked={autoRefresh}
            onChange={(event) => setAutoRefresh(event.target.checked)}
          />
          <span
            className="relative inline-block h-[19px] w-8 shrink-0 rounded-full bg-white/12 transition-colors duration-150 after:absolute after:top-0.5 after:left-0.5 after:size-[15px] after:rounded-full after:bg-[#c9c9d0] after:transition-[transform,background-color] after:duration-150 peer-checked:bg-accent peer-checked:after:translate-x-[13px] peer-checked:after:bg-[#fff7f0] peer-focus-visible:ring-2 peer-focus-visible:ring-accent/85 peer-focus-visible:ring-offset-2 peer-focus-visible:ring-offset-bg peer-focus-visible:outline-none"
            aria-hidden="true"
          />
          <span>自动刷新</span>
        </label>
        <select
          className={COMPACT_SELECT}
          value={refreshRate}
          onChange={(event) => setRefreshRate(event.target.value)}
          aria-label="自动刷新间隔"
        >
          <option value="5">5 秒</option>
          <option value="10">10 秒</option>
        </select>
        <button type="button" className="btn btn-secondary" onClick={() => exportData('json')}>
          <Download size={15} aria-hidden="true" />
          JSON
        </button>
        <button type="button" className="btn btn-secondary" onClick={() => exportData('csv')}>
          <Download size={15} aria-hidden="true" />
          CSV
        </button>
      </PageHeader>

      <form
        className="mb-5"
        onSubmit={(event) => {
          event.preventDefault()
          setDebounced(filters)
          setPage(0)
          setReloadTick((value) => value + 1)
        }}
      >
        <div className="grid grid-cols-12 items-center gap-2.5">
          <div className="relative col-span-6 flex min-w-0 items-center max-[1000px]:col-span-12">
            <Search size={15} className="pointer-events-none absolute left-3 z-[1] text-fg-3" aria-hidden="true" />
            <input
              type="search"
              className="field-control pr-8 pl-9 [&::-webkit-search-cancel-button]:hidden"
              value={filters.q}
              onChange={(event) => patchFilter('q', event.target.value)}
              placeholder="搜索查询词、标题或摘要"
              aria-label="搜索查询词、标题或摘要"
            />
            {filters.q ? (
              <button
                type="button"
                className="absolute top-1/2 right-[7px] grid size-[26px] -translate-y-1/2 cursor-pointer place-items-center rounded-[7px] bg-transparent text-fg-3 hover:bg-white/8 hover:text-fg"
                onClick={() => patchFilter('q', '')}
                aria-label="清空搜索词"
              >
                <X size={14} aria-hidden="true" />
              </button>
            ) : null}
          </div>

          <select
            className={cx('select field-control', COL2)}
            value={filters.category}
            onChange={(event) => patchFilter('category', event.target.value)}
            aria-label="分类"
          >
            <option value="">全部分类</option>
            <option value="general">general</option>
            <option value="news">news</option>
            <option value="it">it</option>
            <option value="science">science</option>
            <option value="images">images</option>
            <option value="videos">videos</option>
          </select>

          <select
            className={cx('select field-control', COL2)}
            value={filters.status}
            onChange={(event) => patchFilter('status', event.target.value)}
            aria-label="状态"
          >
            <option value="all">全部状态</option>
            <option value="fresh">有效</option>
            <option value="expired">已过期</option>
            <option value="hit">已命中</option>
            <option value="pinned">已固定</option>
          </select>

          <button
            type="submit"
            className="btn btn-primary col-span-2 h-10 gap-1.5 px-2.5 max-[1000px]:col-span-4 max-md:col-span-12"
          >
            <Filter size={15} aria-hidden="true" />
            筛选
          </button>

          <input
            className={cx('field-control', COL2)}
            value={filters.engine}
            onChange={(event) => patchFilter('engine', event.target.value)}
            placeholder="引擎"
            aria-label="引擎"
          />
          <input
            className={cx('field-control', COL2)}
            value={filters.language}
            onChange={(event) => patchFilter('language', event.target.value)}
            placeholder="语言"
            aria-label="语言"
          />
          <select
            className={cx('select field-control', COL2)}
            value={filters.timeRange}
            onChange={(event) => patchFilter('timeRange', event.target.value)}
            aria-label="时间范围"
          >
            <option value="">全部时间范围</option>
            <option value="day">日</option>
            <option value="week">周</option>
            <option value="month">月</option>
            <option value="year">年</option>
          </select>
          <select
            className={cx('select field-control', COL2)}
            value={filters.hitType}
            onChange={(event) => patchFilter('hitType', event.target.value)}
            aria-label="命中类型"
          >
            <option value="">全部命中类型</option>
            <option value="exact">精确命中</option>
            <option value="similar">相似命中</option>
            <option value="miss">未命中</option>
          </select>
          <select
            className={cx('select field-control', COL2)}
            value={filters.sort}
            onChange={(event) => patchFilter('sort', event.target.value)}
            aria-label="排序方式"
          >
            <option value="recent">最近更新</option>
            <option value="hits">命中最多</option>
            <option value="expiring">即将过期</option>
          </select>
          <button
            type="button"
            className={cx('btn btn-secondary h-10 gap-1.5 px-2.5', COL2)}
            onClick={resetFilters}
            disabled={!hasActiveFilters}
          >
            <RefreshCw size={14} aria-hidden="true" />
            重置
          </button>
        </div>
      </form>

      <section className="relative border-t border-line">
        <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1.5 border-b border-line py-3 max-md:gap-x-2">
          <label className="relative inline-flex cursor-pointer items-center gap-2 text-xs whitespace-nowrap text-fg-2 select-none">
            <input
              ref={selectAllRef}
              type="checkbox"
              className="check-input absolute top-1/2 left-0 size-[18px] -translate-y-1/2 cursor-pointer opacity-0"
              checked={allSelected}
              onChange={(event) => toggleSelectAll(event.target.checked)}
              disabled={!entries?.length}
            />
            <span className="checkbox-box" aria-hidden="true">
              <svg viewBox="0 0 12 12" width="12" height="12" aria-hidden="true">
                <path
                  d="M2.5 6.2 5 8.6 9.5 3.6"
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="2.2"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                />
              </svg>
            </span>
            <span>全选当前页</span>
          </label>
          <span className="text-xs tabular-nums whitespace-nowrap text-fg-3">已选 {selected.size} 项</span>
          <div className="min-w-2 flex-1 max-md:hidden" />
          <button
            type="button"
            className="btn btn-ghost h-8 gap-1.5 rounded-lg px-2.5 text-xs max-md:ml-auto"
            onClick={() => onBulkDelete([...selected])}
            disabled={!selected.size}
          >
            <Trash2 size={14} aria-hidden="true" />
            删除选中
          </button>
          <button type="button" className="btn btn-ghost h-8 gap-1.5 rounded-lg px-2.5 text-xs" onClick={onClearExpired}>
            <Eraser size={14} aria-hidden="true" />
            清理过期
          </button>
          <button
            type="button"
            className="btn btn-ghost h-8 gap-1.5 rounded-lg px-2.5 text-xs text-[#ef8f8f] hover:bg-danger/9 hover:text-[#ffb3b3]"
            onClick={onClearAll}
          >
            <Trash2 size={14} aria-hidden="true" />
            清空缓存
          </button>
        </div>

        <div
          className={cx(
            'h-0.5 overflow-hidden rounded-full transition-opacity duration-200',
            loading && data ? 'opacity-100' : 'opacity-0',
          )}
          aria-hidden="true"
        >
          <span className="relative block h-full overflow-hidden rounded-full">
            <span className="absolute top-0 left-0 h-full w-[34%] animate-progress rounded-full bg-white/50" />
          </span>
        </div>

        {error && data ? (
          <div
            className="my-3 flex items-center gap-2.5 rounded-[10px] bg-danger/10 px-3.5 py-2.5 text-[13px] leading-normal text-[#f3b0b0]"
            role="alert"
          >
            <span>刷新列表失败：{error}。当前显示的是上一次的数据。</span>
          </div>
        ) : null}

        <div
          className={cx(
            'entry-list flex flex-col py-1',
            loading && entries && entries.length > 0 && 'pointer-events-none opacity-55',
          )}
        >
          {error && !data ? (
            <ErrorState message={error} onRetry={() => setReloadTick((value) => value + 1)} />
          ) : entries === null ? (
            <SkeletonRows rows={6} />
          ) : entries.length === 0 ? (
            <EmptyState
              icon={hasActiveFilters ? <SearchX size={20} /> : <Inbox size={20} />}
              title={hasActiveFilters ? '没有匹配的缓存记录' : '缓存还是空的'}
              description={
                hasActiveFilters
                  ? '试试调整关键词，或清除筛选条件后重新查看。'
                  : '运行一次搜索后，结果会自动缓存并显示在这里。'
              }
              action={
                hasActiveFilters ? (
                  <button type="button" className="btn btn-secondary h-8 rounded-lg px-2.5 text-xs" onClick={resetFilters}>
                    清除筛选条件
                  </button>
                ) : (
                  <button
                    type="button"
                    className="btn btn-secondary h-8 rounded-lg px-2.5 text-xs"
                    onClick={() => setReloadTick((value) => value + 1)}
                  >
                    <RefreshCw size={14} aria-hidden="true" />
                    刷新
                  </button>
                )
              }
            />
          ) : (
            entries.map((entry) => (
              <EntryRow
                key={entry.cache_key}
                entry={entry}
                selectable
                selected={selected.has(entry.cache_key)}
                onSelect={toggleSelect}
                highlight={filters.q}
                {...entryActions}
              />
            ))
          )}
        </div>

        <footer className="flex flex-wrap items-center justify-between gap-3 border-t border-line py-3.5 text-xs text-fg-3 max-md:flex-col max-md:items-stretch max-md:gap-2.5 max-md:py-3">
          <div className="flex flex-wrap items-center gap-2 text-xs">
            <span className="font-mono tabular-nums">
              {matched ? `${startIndex}–${endIndex}` : '0'} / {count(matched)}
            </span>
            <span className="text-fg-4" aria-hidden="true">·</span>
            <label className="inline-flex items-center gap-1.5 whitespace-nowrap">
              每页
              <select
                className={COMPACT_SELECT}
                value={limit}
                onChange={(event) => changeLimit(Number(event.target.value))}
                aria-label="每页条数"
              >
                {PAGE_SIZES.map((size) => (
                  <option value={size} key={size}>
                    {size} 条
                  </option>
                ))}
              </select>
            </label>
          </div>
          <div className="flex flex-wrap items-center gap-2 max-md:justify-between">
            <button
              type="button"
              className="btn btn-secondary h-8 gap-1.5 rounded-lg px-2.5 text-xs max-md:flex-1"
              onClick={() => setPage((value) => Math.max(0, value - 1))}
              disabled={page <= 0 || loading}
            >
              <ChevronLeft size={15} aria-hidden="true" />
              上一页
            </button>
            <span className="min-w-[74px] text-center text-xs whitespace-nowrap text-fg-3 max-md:flex-none">
              第 <b className="font-mono font-medium text-fg-2">{page + 1}</b> / {totalPages} 页
            </span>
            <button
              type="button"
              className="btn btn-secondary h-8 gap-1.5 rounded-lg px-2.5 text-xs max-md:flex-1"
              onClick={() => setPage((value) => value + 1)}
              disabled={(page + 1) * limit >= matched || loading}
            >
              下一页
              <ChevronRight size={15} aria-hidden="true" />
            </button>
          </div>
        </footer>
      </section>
    </div>
  )
}
