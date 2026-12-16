import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  AlertCircle,
  Info,
  Loader2,
  RefreshCw,
  RotateCcw,
  Save,
  Search,
  SearchX,
  Undo2,
  X,
} from 'lucide-react'
import { cacheApi } from '../api'
import type { SearxngEngine, SearxngEnginesResponse } from '../types'
import type { ToastTone } from './Toasts'
import { ConfirmDialog } from './Modals'
import { EmptyState, ErrorState, SkeletonRows } from './EmptyState'
import { cx, dotClass } from '../lib/dom'
import { count, formatDateTime } from '../lib/format'

interface SearxngEnginesPanelProps {
  onToast: (message: string, tone?: ToastTone) => void
}

type StatusFilter = 'all' | 'enabled' | 'disabled' | 'overridden'

const SMALL_BTN = 'btn h-8 gap-1.5 rounded-lg px-2.5 text-xs'

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : '操作失败，请稍后重试'
}

export function SearxngEnginesPanel({ onToast }: SearxngEnginesPanelProps) {
  const [data, setData] = useState<SearxngEnginesResponse | null>(null)
  const [loading, setLoading] = useState(true)
  const [refreshing, setRefreshing] = useState(false)
  const [error, setError] = useState('')
  const [query, setQuery] = useState('')
  const [category, setCategory] = useState('')
  const [statusFilter, setStatusFilter] = useState<StatusFilter>('all')
  const [draft, setDraft] = useState<Record<string, boolean>>({})
  const [saving, setSaving] = useState(false)
  const [actionError, setActionError] = useState('')
  const [pollStopped, setPollStopped] = useState(false)
  const [confirmReset, setConfirmReset] = useState(false)
  const startedApplyRef = useRef(false)

  const loadEngines = useCallback(
    async (initial = false) => {
      if (initial) setLoading(true)
      else setRefreshing(true)
      setError('')
      setPollStopped(false)
      try {
        const response = await cacheApi.searxngEngines()
        setData(response)
      } catch (err) {
        setError(messageOf(err))
      } finally {
        setLoading(false)
        setRefreshing(false)
      }
    },
    [],
  )

  useEffect(() => {
    void loadEngines(true)
  }, [loadEngines])

  const applyStatus = data?.apply?.status ?? 'applied'
  const applying = applyStatus === 'pending' || applyStatus === 'restarting'
  const applyFailed = applyStatus === 'error'
  const locked = applying || saving

  useEffect(() => {
    if (!applying || pollStopped) return
    let cancelled = false
    let timer = 0
    let failures = 0

    const tick = async () => {
      try {
        const fresh = await cacheApi.searxngEngines()
        if (cancelled) return
        failures = 0
        const nextStatus = fresh.apply?.status
        setData(fresh)
        if (nextStatus === 'applied') {
          setDraft({})
          setPollStopped(false)
          if (startedApplyRef.current) {
            onToast('SearXNG 引擎配置已生效', 'success')
            startedApplyRef.current = false
          }
          return
        }
        if (nextStatus === 'error') {
          setPollStopped(false)
          if (startedApplyRef.current) {
            onToast(`引擎配置应用失败：${fresh.apply.error || '未知错误'}`, 'error')
            startedApplyRef.current = false
          }
          return
        }
      } catch {
        failures += 1
        if (failures >= 45) {
          setPollStopped(true)
          return
        }
      }
      if (!cancelled) timer = window.setTimeout(() => void tick(), 1000)
    }

    timer = window.setTimeout(() => void tick(), 900)
    return () => {
      cancelled = true
      window.clearTimeout(timer)
    }
  }, [applying, pollStopped, onToast])

  const enabledOf = useCallback(
    (engine: SearxngEngine) => (engine.name in draft ? draft[engine.name] : engine.enabled),
    [draft],
  )

  const changedList = useMemo(() => {
    if (!data) return []
    const base = new Map(data.engines.map((engine) => [engine.name, engine.enabled]))
    return Object.entries(draft).filter(([name, enabled]) => base.has(name) && base.get(name) !== enabled)
  }, [data, draft])

  const changedCount = changedList.length
  const overrideCount = data ? Object.keys(data.overrides ?? {}).length : 0

  const enabledCount = useMemo(() => {
    if (!data) return 0
    return data.engines.reduce((total, engine) => total + (enabledOf(engine) ? 1 : 0), 0)
  }, [data, enabledOf])

  const filtered = useMemo(() => {
    if (!data) return []
    const needle = query.trim().toLocaleLowerCase()
    return data.engines.filter((engine) => {
      const enabled = enabledOf(engine)
      if (category && !engine.categories.includes(category)) return false
      if (statusFilter === 'enabled' && !enabled) return false
      if (statusFilter === 'disabled' && enabled) return false
      if (statusFilter === 'overridden' && !engine.overridden && !(engine.name in draft)) return false
      if (needle) {
        const haystack = `${engine.name} ${engine.shortcut} ${engine.categories.join(' ')}`.toLocaleLowerCase()
        if (!haystack.includes(needle)) return false
      }
      return true
    })
  }, [data, draft, enabledOf, query, category, statusFilter])

  const hasFilters = Boolean(query.trim() || category || statusFilter !== 'all')

  const clearFilters = () => {
    setQuery('')
    setCategory('')
    setStatusFilter('all')
  }

  const toggleEngine = (name: string, next: boolean) => {
    const baseline = data?.engines.find((engine) => engine.name === name)?.enabled
    setDraft((current) => {
      const updated = { ...current }
      if (next === baseline) delete updated[name]
      else updated[name] = next
      return updated
    })
    setActionError('')
  }

  const refresh = () => {
    if (changedCount > 0) return
    void loadEngines(false)
  }

  const handleSave = async () => {
    const changes = changedList.map(([name, enabled]) => ({ name, enabled }))
    if (!changes.length) return
    setSaving(true)
    setActionError('')
    setPollStopped(false)
    try {
      await cacheApi.saveSearxngEngines(changes)
      startedApplyRef.current = true
      const changedNames = new Set(changes.map((item) => item.name))
      setData((current) =>
        current
          ? {
              ...current,
              stale: false,
              overrides: {
                ...current.overrides,
                ...Object.fromEntries(changes.map((item) => [item.name, item.enabled])),
              },
              engines: current.engines.map((engine) =>
                changedNames.has(engine.name) ? { ...engine, overridden: true } : engine,
              ),
              apply: { status: 'pending', updated_at: new Date().toISOString(), error: null },
            }
          : current,
      )
      onToast(`已提交 ${changes.length} 项引擎变更，SearXNG 正在重启`, 'info')
    } catch (err) {
      startedApplyRef.current = false
      const message = messageOf(err)
      setActionError(`保存失败：${message}`)
      onToast(`保存引擎配置失败：${message}`, 'error')
    } finally {
      setSaving(false)
    }
  }

  const handleReset = async () => {
    setActionError('')
    setPollStopped(false)
    try {
      await cacheApi.resetSearxngEngines()
      startedApplyRef.current = true
      setDraft({})
      setData((current) =>
        current
          ? {
              ...current,
              stale: false,
              overrides: {},
              engines: current.engines.map((engine) => ({ ...engine, overridden: false })),
              apply: { status: 'pending', updated_at: new Date().toISOString(), error: null },
            }
          : current,
      )
      onToast('已恢复默认配置，SearXNG 正在重启', 'info')
    } catch (err) {
      startedApplyRef.current = false
      throw err
    }
  }

  const initialFailed = !data && Boolean(error)
  const applyLabel = !data
    ? initialFailed
      ? '读取失败'
      : '读取中…'
    : applyStatus === 'pending'
      ? '等待应用…'
      : applyStatus === 'restarting'
        ? 'SearXNG 重启中…'
        : applyStatus === 'error'
          ? '应用失败'
          : '配置已应用'
  const applyTone = !data
    ? initialFailed
      ? 'bg-danger/10 text-[#f2a4a4]'
      : 'bg-white/5 text-fg-2'
    : applyStatus === 'applied'
      ? 'bg-ok/8 text-[#a6dcc0]'
      : applyFailed
        ? 'bg-danger/10 text-[#f2a4a4]'
        : 'bg-white/5 text-fg-2'
  const applySpinning = applying || (!data && loading)
  const applyDot = initialFailed || applyFailed ? 'error' : 'ok'

  const canRefresh = !loading && !refreshing && !applying && !saving && changedCount === 0
  const refreshTitle =
    changedCount > 0 ? '请先保存或撤销更改' : applying ? 'SearXNG 正在应用配置' : '刷新引擎列表'

  return (
    <>
      <section className="flex min-w-0 flex-col gap-4">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0">
            <span className="eyebrow">SEARXNG ENGINES</span>
            <h2 className="mt-1 mb-0 text-[15.5px] leading-[1.4] font-semibold tracking-[-0.015em]">
              搜索引擎
            </h2>
            <p className="mt-1 mb-0 max-w-[680px] text-[12.5px] leading-[1.55] text-fg-3">
              选择参与搜索的引擎。保存后变更会持久化到数据目录并仅重启 SearXNG，MCP 与 Valkey 保持运行。
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <span
              className={cx(
                'inline-flex h-[26px] items-center gap-1.5 rounded-full px-2.5 text-xs leading-none whitespace-nowrap',
                applyTone,
              )}
              title={data?.apply?.updated_at ? `更新于 ${formatDateTime(data.apply.updated_at)}` : undefined}
              role="status"
            >
              {applySpinning ? (
                <Loader2 size={13} className="animate-spin" aria-hidden="true" />
              ) : (
                <i className={dotClass(applyDot)} aria-hidden="true" />
              )}
              {applyLabel}
            </span>
            <button
              type="button"
              className={cx(SMALL_BTN, 'btn-secondary')}
              onClick={refresh}
              disabled={!canRefresh}
              title={refreshTitle}
            >
              <RefreshCw size={14} className={refreshing ? 'animate-spin' : undefined} aria-hidden="true" />
              刷新
            </button>
            <button
              type="button"
              className={cx(SMALL_BTN, 'btn-ghost')}
              onClick={() => setConfirmReset(true)}
              disabled={!data || overrideCount === 0 || locked || loading}
              title={overrideCount === 0 ? '当前没有覆盖配置' : '清除全部覆盖设置并恢复默认'}
            >
              <RotateCcw size={14} aria-hidden="true" />
              恢复默认
            </button>
          </div>
        </div>

        {error && data ? (
          <div
            className="flex items-center justify-between gap-3 rounded-[10px] bg-danger/10 px-3.5 py-2.5 text-[13px] leading-normal text-[#f3b0b0]"
            role="alert"
          >
            <span>刷新引擎列表失败：{error}。当前显示最近一次的数据。</span>
            <button
              type="button"
              className="btn btn-ghost h-7 shrink-0 rounded-lg px-2 text-xs text-[#f3b0b0] hover:bg-white/8"
              onClick={refresh}
              disabled={!canRefresh}
            >
              重试
            </button>
          </div>
        ) : null}

        {!data && loading ? (
          <SkeletonRows rows={6} />
        ) : !data && error ? (
          <ErrorState message={error} onRetry={() => void loadEngines(true)} />
        ) : data ? (
          <>
            {applying && !pollStopped ? (
              <div
                className="flex items-start gap-2.5 rounded-[10px] bg-white/4 px-3.5 py-2.5 text-xs leading-[1.6] text-fg-2"
                role="status"
                aria-live="polite"
              >
                <Loader2 size={15} className="mt-0.5 shrink-0 animate-spin text-fg-3" aria-hidden="true" />
                <span>
                  正在重启 SearXNG 以应用引擎配置，MCP 与 Valkey 保持运行。
                  {data.stale ? ' 当前显示最近一次保存的引擎列表，完成后会自动刷新。' : ''}
                </span>
              </div>
            ) : null}

            {pollStopped ? (
              <div
                className="flex flex-wrap items-center justify-between gap-2.5 rounded-[10px] bg-danger/10 px-3.5 py-2.5 text-[13px] leading-normal text-[#f3b0b0]"
                role="alert"
              >
                <span className="inline-flex items-start gap-2.5">
                  <AlertCircle size={15} className="mt-0.5 shrink-0" aria-hidden="true" />
                  暂时无法获取应用状态，SearXNG 可能仍在重启。请稍后刷新引擎列表。
                </span>
                <button
                  type="button"
                  className="btn btn-secondary h-7 shrink-0 rounded-lg px-2 text-xs"
                  onClick={() => void loadEngines(false)}
                  disabled={refreshing}
                >
                  刷新状态
                </button>
              </div>
            ) : null}

            {applyFailed ? (
              <div
                className="flex flex-wrap items-center justify-between gap-2.5 rounded-[10px] bg-danger/10 px-3.5 py-2.5 text-[13px] leading-normal text-[#f3b0b0]"
                role="alert"
              >
                <span className="inline-flex items-start gap-2.5">
                  <AlertCircle size={15} className="mt-0.5 shrink-0" aria-hidden="true" />
                  应用配置失败：{data.apply.error || 'SearXNG 未在预期时间内加载新配置。'}
                </span>
                <button
                  type="button"
                  className="btn btn-secondary h-7 shrink-0 rounded-lg px-2 text-xs"
                  onClick={refresh}
                  disabled={!canRefresh}
                >
                  重新读取
                </button>
              </div>
            ) : null}

            {data.stale && !applying && !applyFailed ? (
              <div className="flex flex-wrap items-center justify-between gap-2.5 rounded-[10px] bg-white/4 px-3.5 py-2.5 text-xs leading-normal text-fg-2">
                <span className="inline-flex items-start gap-2.5">
                  <Info size={15} className="mt-0.5 shrink-0 text-fg-3" aria-hidden="true" />
                  SearXNG 当前不可用，显示最近一次保存的引擎列表。
                </span>
                <button
                  type="button"
                  className="btn btn-secondary h-7 shrink-0 rounded-lg px-2 text-xs"
                  onClick={refresh}
                  disabled={!canRefresh}
                >
                  重试
                </button>
              </div>
            ) : null}

            <div className="flex flex-wrap items-center gap-2.5">
              <div className="relative flex min-w-[200px] flex-1 items-center max-md:basis-full">
                <Search size={15} className="pointer-events-none absolute left-3 z-[1] text-fg-3" aria-hidden="true" />
                <input
                  type="search"
                  className="field-control h-[38px] pr-8 pl-9 text-[13px] [&::-webkit-search-cancel-button]:hidden"
                  value={query}
                  onChange={(event) => setQuery(event.target.value)}
                  placeholder="搜索引擎名称、快捷键或分类"
                  aria-label="搜索搜索引擎"
                />
                {query ? (
                  <button
                    type="button"
                    className="absolute top-1/2 right-[7px] grid size-[26px] -translate-y-1/2 cursor-pointer place-items-center rounded-[7px] bg-transparent text-fg-3 hover:bg-white/8 hover:text-fg"
                    onClick={() => setQuery('')}
                    aria-label="清空搜索词"
                  >
                    <X size={14} aria-hidden="true" />
                  </button>
                ) : null}
              </div>
              <select
                className="select field-control h-[38px] w-[170px] shrink-0 text-[13px] max-md:w-auto max-md:min-w-[130px] max-md:flex-1"
                value={category}
                onChange={(event) => setCategory(event.target.value)}
                aria-label="按分类筛选引擎"
              >
                <option value="">全部分类</option>
                {data.categories.map((item) => (
                  <option value={item} key={item}>
                    {item}
                  </option>
                ))}
              </select>
              <select
                className="select field-control h-[38px] w-[132px] shrink-0 text-[13px] max-md:w-auto max-md:min-w-[112px] max-md:flex-1"
                value={statusFilter}
                onChange={(event) => setStatusFilter(event.target.value as StatusFilter)}
                aria-label="按状态筛选引擎"
              >
                <option value="all">全部状态</option>
                <option value="enabled">已启用</option>
                <option value="disabled">已禁用</option>
                <option value="overridden">已覆盖</option>
              </select>
              <span className="ml-auto text-xs tabular-nums whitespace-nowrap text-fg-3 max-md:ml-0 max-md:basis-full">
                显示 {count(filtered.length)} / {count(data.engines.length)} · 已启用 {count(enabledCount)}
              </span>
            </div>

            {filtered.length ? (
              <div className="max-h-[540px] overflow-y-auto overscroll-contain pr-2 [scrollbar-gutter:stable]">
                <div className="grid grid-cols-1 gap-x-8 min-[1280px]:grid-cols-2">
                  {filtered.map((engine) => {
                    const enabled = enabledOf(engine)
                    const changed = engine.name in draft
                    return (
                      <label
                        className={cx(
                          'flex items-center justify-between gap-3 border-b border-line/70 px-1 py-3 transition-colors duration-150 hover:bg-white/[0.022]',
                          locked ? 'cursor-not-allowed opacity-75' : 'cursor-pointer',
                        )}
                        key={engine.name}
                      >
                        <div className="min-w-0">
                          <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                            <span className="truncate text-[13.5px] leading-normal font-medium text-fg">
                              {engine.name}
                            </span>
                            {engine.overridden ? (
                              <span
                                className="rounded-[5px] bg-white/6 px-1.5 py-0.5 text-[10.5px] leading-none text-fg-3"
                                title="此引擎的状态由当前覆盖配置控制"
                              >
                                已覆盖
                              </span>
                            ) : null}
                            {changed ? (
                              <span
                                className={cx(
                                  'rounded-[5px] px-1.5 py-0.5 text-[10.5px] leading-none',
                                  applying ? 'bg-white/8 text-fg-2' : 'bg-accent/12 text-[#ffc7a6]',
                                )}
                              >
                                {applying ? '应用中' : '待保存'}
                              </span>
                            ) : null}
                            {engine.shortcut ? (
                              <code className="font-mono text-[11px] text-fg-4">!{engine.shortcut}</code>
                            ) : null}
                          </div>
                          <div className="mt-1 flex flex-wrap items-center gap-1">
                            {engine.categories.slice(0, 3).map((item) => (
                              <span
                                className="rounded bg-white/[0.045] px-1.5 py-0.5 font-mono text-[10.5px] leading-[1.5] text-fg-3"
                                key={item}
                              >
                                {item}
                              </span>
                            ))}
                            {engine.categories.length > 3 ? (
                              <span className="px-1 text-[10.5px] text-fg-4">+{engine.categories.length - 3}</span>
                            ) : null}
                            {!engine.categories.length ? (
                              <span className="text-[11px] text-fg-4">未分类</span>
                            ) : null}
                          </div>
                        </div>

                        <span className="flex shrink-0 items-center gap-2.5">
                          <span
                            className={cx(
                              'hidden text-[11.5px] tabular-nums sm:inline',
                              enabled ? 'text-fg-2' : 'text-fg-4',
                            )}
                          >
                            {enabled ? '已启用' : '已禁用'}
                          </span>
                          <span className="relative inline-flex items-center">
                            <input
                              type="checkbox"
                              className="peer sr-only"
                              checked={enabled}
                              disabled={locked}
                              onChange={(event) => toggleEngine(engine.name, event.target.checked)}
                              aria-label={`${enabled ? '禁用' : '启用'}引擎 ${engine.name}`}
                            />
                            <span className="relative inline-block h-[18px] w-8 shrink-0 rounded-full bg-white/10 transition-colors duration-150 after:absolute after:top-0.5 after:left-0.5 after:size-[14px] after:rounded-full after:bg-fg-3 after:transition-transform after:duration-150 peer-checked:bg-fg-2/80 peer-checked:after:translate-x-[14px] peer-checked:after:bg-surface peer-focus-visible:ring-2 peer-focus-visible:ring-accent/85 peer-focus-visible:ring-offset-2 peer-focus-visible:ring-offset-surface peer-disabled:opacity-50" />
                          </span>
                        </span>
                      </label>
                    )
                  })}
                </div>
              </div>
            ) : (
              <EmptyState
                compact
                icon={<SearchX size={18} />}
                title="没有匹配的引擎"
                description="试试更换关键词、分类或状态筛选。"
                action={
                  hasFilters ? (
                    <button
                      type="button"
                      className="btn btn-secondary h-8 rounded-lg px-2.5 text-xs"
                      onClick={clearFilters}
                    >
                      清除筛选条件
                    </button>
                  ) : undefined
                }
              />
            )}

            {actionError ? (
              <div
                className="flex items-start gap-2.5 rounded-[10px] bg-danger/10 px-3.5 py-2.5 text-[13px] leading-normal text-[#f3b0b0]"
                role="alert"
              >
                <AlertCircle size={15} className="mt-0.5 shrink-0" aria-hidden="true" />
                <span>{actionError}</span>
              </div>
            ) : null}

            <div className="flex flex-wrap items-center justify-between gap-3 border-t border-line pt-3.5">
              <div className="flex flex-wrap items-center gap-2 text-xs text-fg-3">
                <span>
                  已启用 <b className="font-mono font-medium text-fg-2">{count(enabledCount)}</b> /{' '}
                  {count(data.engines.length)}
                </span>
                <span className="text-fg-4" aria-hidden="true">·</span>
                <span>
                  已覆盖 <b className="font-mono font-medium text-fg-2">{count(overrideCount)}</b>
                </span>
                {changedCount > 0 ? (
                  <span
                    className={cx(
                      'ml-1 inline-flex h-6 items-center rounded-md px-2 text-[11.5px] whitespace-nowrap',
                      applying ? 'bg-white/8 text-fg-2' : 'bg-accent/12 text-[#ffc7a6]',
                    )}
                  >
                    {applying ? `${changedCount} 项变更应用中` : `${changedCount} 项待保存`}
                  </span>
                ) : null}
              </div>
              <div className="flex items-center gap-2 max-md:w-full">
                <button
                  type="button"
                  className="btn btn-ghost h-9 gap-1.5 rounded-[9px] px-3 text-[13px] max-md:flex-1"
                  onClick={() => {
                    setDraft({})
                    setActionError('')
                    startedApplyRef.current = false
                  }}
                  disabled={!changedCount || locked}
                >
                  <Undo2 size={15} aria-hidden="true" />
                  撤销更改
                </button>
                <button
                  type="button"
                  className={cx(
                    'btn h-9 gap-1.5 rounded-[9px] px-3 text-[13px] max-md:flex-1',
                    applying ? 'btn-secondary' : 'btn-primary',
                  )}
                  onClick={() => void handleSave()}
                  disabled={!changedCount || locked}
                >
                  {saving || applying ? (
                    <Loader2 size={15} className="animate-spin" aria-hidden="true" />
                  ) : (
                    <Save size={15} aria-hidden="true" />
                  )}
                  {saving ? '提交中…' : applying ? '正在应用…' : '保存引擎配置'}
                </button>
              </div>
            </div>
          </>
        ) : null}
      </section>

      <ConfirmDialog
        open={confirmReset}
        title="恢复默认引擎配置"
        description="将清除全部引擎覆盖设置，并恢复 SearXNG 默认的启用状态。变更会持久化到数据目录，然后仅重启 SearXNG，MCP 与 Valkey 保持运行。"
        confirmLabel="恢复默认"
        onConfirm={handleReset}
        onClose={() => setConfirmReset(false)}
      />
    </>
  )
}
