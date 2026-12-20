import { useCallback, useEffect, useMemo, useState, type FormEvent } from 'react'
import {
  AlertCircle,
  CheckCircle2,
  Clock3,
  Globe2,
  Info,
  Network,
  RotateCcw,
  Save,
  ShieldCheck,
} from 'lucide-react'
import { cacheApi } from '../api'
import { SearxngEnginesPanel } from '../components/SearxngEnginesPanel'
import { ErrorState, SkeletonRows } from '../components/EmptyState'
import type { SettingsPayload } from '../types'
import type { ToastTone } from '../components/Toasts'
import { cx } from '../lib/dom'

type SettingsTab = 'engines' | 'cache' | 'proxy' | 'domains'

type ScalarField = 'staleGraceHours' | 'fetchCacheHours' | 'fuzzyJaccard' | 'fuzzySequence'

interface SettingsFormState {
  ttl: Record<keyof SettingsPayload['ttl_hours'], string>
  staleGraceHours: string
  fetchCacheHours: string
  fuzzyJaccard: string
  fuzzySequence: string
  fetchProxies: string
  allowDomains: string
  denyDomains: string
}

type StatusTone = 'neutral' | 'success' | 'error'

interface StatusState {
  tone: StatusTone
  text: string
}

const TTL_KEYS: Array<keyof SettingsPayload['ttl_hours']> = ['default', 'day', 'week', 'month', 'year']

const TTL_FIELDS: Array<{
  key: keyof SettingsPayload['ttl_hours']
  label: string
  hint: string
}> = [
  { key: 'default', label: '普通搜索', hint: '未指定时间范围时使用' },
  { key: 'day', label: '按天', hint: '最近一天' },
  { key: 'week', label: '按周', hint: '最近一周' },
  { key: 'month', label: '按月', hint: '最近一月' },
  { key: 'year', label: '按年', hint: '最近一年' },
]

const TABS: Array<{ id: SettingsTab; label: string; hint: string; icon: typeof Globe2 }> = [
  { id: 'engines', label: '搜索引擎', hint: 'RustXNG 启用与覆盖', icon: Globe2 },
  { id: 'cache', label: '缓存有效期', hint: 'TTL 与匹配策略', icon: Clock3 },
  { id: 'proxy', label: '抓取代理', hint: '代理列表与轮换', icon: Network },
  { id: 'domains', label: '域名规则', hint: '允许与拒绝列表', icon: ShieldCheck },
]

const FIELD_LABEL = 'flex items-center justify-between gap-2.5 text-xs leading-[1.4] font-medium text-fg-2'
const FIELD_HINT = 'text-xs font-normal text-fg-3'

function initialSettingsTab(): SettingsTab {
  const value = new URLSearchParams(window.location.search).get('settingsTab')
  return TABS.some((item) => item.id === value) ? (value as SettingsTab) : 'engines'
}

function toForm(payload: SettingsPayload): SettingsFormState {
  return {
    ttl: {
      default: String(payload.ttl_hours.default),
      day: String(payload.ttl_hours.day),
      week: String(payload.ttl_hours.week),
      month: String(payload.ttl_hours.month),
      year: String(payload.ttl_hours.year),
    },
    staleGraceHours: String(payload.stale_grace_hours ?? 168),
    fetchCacheHours: String(payload.fetch_cache_hours ?? 24),
    fuzzyJaccard: String(payload.fuzzy_min_jaccard ?? 0.55),
    fuzzySequence: String(payload.fuzzy_min_sequence ?? 0.68),
    fetchProxies: payload.fetch_proxies.join('\n'),
    allowDomains: payload.allow_domains.join('\n'),
    denyDomains: payload.deny_domains.join('\n'),
  }
}

function parseLines(value: string): string[] {
  return value
    .split('\n')
    .map((line) => line.trim())
    .filter(Boolean)
}

const MIXED_ROUTES = [
  { name: 'MIXED-SG', label: '狮城线路', port: 50000 },
  { name: 'MIXED-US', label: '美国线路', port: 50001 },
  { name: 'MIXED-TW', label: '台湾线路', port: 50002 },
  { name: 'MIXED-HK', label: '香港线路', port: 50003 },
  { name: 'MIXED-JP', label: '日本线路', port: 50004 },
  { name: 'MIXED-KR', label: '韩国线路', port: 50005 },
  { name: 'MIXED-EU', label: '欧盟线路', port: 50006 },
  { name: 'MIXED-AL', label: '国外线路', port: 50007 },
  { name: 'MIXED-COLD', label: '冷门线路', port: 50008 },
]

interface ProxyRoute {
  id: string
  label: string
  url?: string
  isDirect?: boolean
  disabled?: boolean
  title?: string
}

function hostFromProxies(proxies: string[]): string | null {
  for (const raw of proxies) {
    try {
      const host = new URL(raw).hostname
      if (host) return host.replace(/^\[|\]$/g, '')
    } catch {
      // Ignore malformed entries and fall back to another proxy or the page host.
    }
  }
  return null
}

function buildProxyRoutes(host: string): ProxyRoute[] {
  const base = `http://${host}`
  return [
    {
      id: 'direct',
      label: '直连',
      isDirect: true,
    },
    {
      id: 'http-7890',
      label: 'HTTP 线路',
      url: `${base}:7890`,
    },
    {
      id: 'socks-7891',
      label: 'SOCKS 线路',
      disabled: true,
      title: '当前抓取后端仅支持 HTTP/HTTPS 代理',
    },
    ...MIXED_ROUTES.map((route) => ({
      id: route.name,
      label: route.label,
      url: `${base}:${route.port}`,
    })),
  ]
}

function SectionHead({ title, description }: { title: string; description: string }) {
  return (
    <div className="min-w-0">
      <h2 className="m-0 text-[15.5px] leading-[1.4] font-semibold tracking-[-0.015em]">{title}</h2>
      <p className="mt-1 mb-0 max-w-[660px] text-[12.5px] leading-[1.55] text-fg-3">{description}</p>
    </div>
  )
}

interface SettingsViewProps {
  onToast: (message: string, tone?: ToastTone) => void
}

export function SettingsView({ onToast }: SettingsViewProps) {
  const [tab, setTab] = useState<SettingsTab>(initialSettingsTab)
  const [form, setForm] = useState<SettingsFormState | null>(null)
  const [baseline, setBaseline] = useState<SettingsFormState | null>(null)
  const [loading, setLoading] = useState(true)
  const [loadError, setLoadError] = useState('')
  const [saving, setSaving] = useState(false)
  const [status, setStatus] = useState<StatusState>({ tone: 'neutral', text: '修改将在保存后生效' })
  const [proxyHost, setProxyHost] = useState(() => window.location.hostname || '127.0.0.1')

  const loadSettings = useCallback(async (announce = false) => {
    setLoading(true)
    setLoadError('')
    try {
      const payload = await cacheApi.settings()
      const next = toForm(payload)
      const host = hostFromProxies(payload.fetch_proxies)
      if (host) setProxyHost(host)
      setForm(next)
      setBaseline(next)
      if (announce) setStatus({ tone: 'neutral', text: '已还原为当前生效设置' })
    } catch (error) {
      setLoadError(error instanceof Error ? error.message : '读取设置失败')
    } finally {
      setLoading(false)
    }
  }, [])

  useEffect(() => {
    void loadSettings()
  }, [loadSettings])

  const selectTab = (next: SettingsTab) => {
    setTab(next)
    const url = new URL(window.location.href)
    url.searchParams.set('settingsTab', next)
    window.history.replaceState(null, '', url)
  }

  const touch = () => {
    setStatus((current) => (current.tone === 'neutral' ? current : { tone: 'neutral', text: '修改将在保存后生效' }))
  }

  const setTtl = (key: keyof SettingsPayload['ttl_hours'], value: string) => {
    touch()
    setForm((current) => (current ? { ...current, ttl: { ...current.ttl, [key]: value } } : current))
  }

  const setScalarField = (key: ScalarField, value: string) => {
    touch()
    setForm((current) => (current ? { ...current, [key]: value } : current))
  }

  const dirtyTabs = useMemo(() => {
    if (!form || !baseline) return { cache: false, proxy: false, domains: false }
    return {
      cache:
        TTL_KEYS.some((key) => form.ttl[key] !== baseline.ttl[key]) ||
        form.staleGraceHours !== baseline.staleGraceHours ||
        form.fetchCacheHours !== baseline.fetchCacheHours ||
        form.fuzzyJaccard !== baseline.fuzzyJaccard ||
        form.fuzzySequence !== baseline.fuzzySequence,
      proxy: form.fetchProxies !== baseline.fetchProxies,
      domains: form.allowDomains !== baseline.allowDomains || form.denyDomains !== baseline.denyDomains,
    }
  }, [form, baseline])

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault()
    if (!form) return
    const ttlEntries: Array<[keyof SettingsPayload['ttl_hours'], number]> = []
    for (const key of TTL_KEYS) {
      const value = Number(form.ttl[key])
      if (!Number.isFinite(value) || value < 1 || value > 87600 || !Number.isInteger(value)) {
        setStatus({ tone: 'error', text: '有效期需为 1–87,600 之间的整数小时' })
        selectTab('cache')
        return
      }
      ttlEntries.push([key, value])
    }

    const staleGrace = Number(form.staleGraceHours)
    const fetchCache = Number(form.fetchCacheHours)
    const fuzzyJaccard = Number(form.fuzzyJaccard)
    const fuzzySequence = Number(form.fuzzySequence)
    if (!Number.isInteger(staleGrace) || staleGrace < 0 || staleGrace > 87600) {
      setStatus({ tone: 'error', text: '过期兜底保留需为 0–87,600 之间的整数小时' })
      selectTab('cache')
      return
    }
    if (!Number.isInteger(fetchCache) || fetchCache < 0 || fetchCache > 87600) {
      setStatus({ tone: 'error', text: '抓取缓存有效期需为 0–87,600 之间的整数小时' })
      selectTab('cache')
      return
    }
    for (const [label, value] of [['Jaccard 阈值', fuzzyJaccard], ['序列阈值', fuzzySequence]] as const) {
      if (!Number.isFinite(value) || value < 0.3 || value > 0.99) {
        setStatus({ tone: 'error', text: `相似${label}需在 0.30–0.99 之间` })
        selectTab('cache')
        return
      }
    }

    const payload: SettingsPayload = {
      ttl_hours: Object.fromEntries(ttlEntries) as SettingsPayload['ttl_hours'],
      stale_grace_hours: staleGrace,
      fetch_cache_hours: fetchCache,
      fuzzy_min_jaccard: fuzzyJaccard,
      fuzzy_min_sequence: fuzzySequence,
      fetch_proxies: parseLines(form.fetchProxies),
      allow_domains: parseLines(form.allowDomains),
      deny_domains: parseLines(form.denyDomains),
    }

    setSaving(true)
    setStatus({ tone: 'neutral', text: '正在保存…' })
    try {
      const updated = await cacheApi.saveSettings(payload)
      const next = toForm(updated)
      const host = hostFromProxies(updated.fetch_proxies)
      if (host) setProxyHost(host)
      setForm(next)
      setBaseline(next)
      setStatus({ tone: 'success', text: '已保存并生效' })
      onToast('设置已保存并生效', 'success')
    } catch (error) {
      const message = error instanceof Error ? error.message : '保存失败，请稍后重试'
      setStatus({ tone: 'error', text: `保存失败：${message}` })
      onToast(`保存失败：${message}`, 'error')
    } finally {
      setSaving(false)
    }
  }

  const proxyUrlString = form?.fetchProxies ?? ''
  const activeProxyUrls = useMemo(() => parseLines(proxyUrlString), [proxyUrlString])
  const directActive = activeProxyUrls.length === 0
  const proxyRoutes = useMemo(() => {
    const routes = buildProxyRoutes(proxyHost)
    const known = new Set(routes.map((route) => route.url).filter(Boolean))
    const extras = new Set<string>()
    for (const url of [...parseLines(proxyUrlString), ...parseLines(baseline?.fetchProxies ?? '')]) {
      if (!known.has(url)) extras.add(url)
    }
    for (const url of extras) {
      routes.push({
        id: `custom:${url}`,
        label: '自定义线路',
        url,
      })
    }
    return routes
  }, [proxyHost, proxyUrlString, baseline])

  const toggleProxyRoute = (route: ProxyRoute) => {
    if (!form || saving || route.disabled) return
    touch()
    setForm((current) => {
      if (!current) return current
      const active = parseLines(current.fetchProxies)
      let next: string[]
      if (route.isDirect) {
        if (active.length === 0) {
          const fallback = proxyRoutes.find((item) => item.id === 'http-7890')?.url
          next = fallback ? [fallback] : []
        } else {
          next = []
        }
      } else if (route.url) {
        const selected = new Set(active)
        if (selected.has(route.url)) selected.delete(route.url)
        else selected.add(route.url)
        next = proxyRoutes
          .filter((item) => item.url && selected.has(item.url))
          .map((item) => item.url as string)
      } else {
        next = active
      }
      return { ...current, fetchProxies: next.join('\n') }
    })
  }

  const formContent = !form ? null : tab === 'cache' ? (
      <>
        <SectionHead
          title="缓存有效期"
          description="按搜索的时间范围分别设置缓存保留时长，单位为小时。保存后立即生效。"
        />
        <div className="flex flex-col border-t border-line">
          {TTL_FIELDS.map((field) => (
            <label
              className="grid grid-cols-[minmax(0,1fr)_200px] items-center gap-4 border-b border-line py-4 max-md:grid-cols-1 max-md:gap-2 max-md:py-3.5"
              key={field.key}
            >
              <span className="min-w-0">
                <span className="block text-[13.5px] leading-normal font-medium text-fg">{field.label}</span>
                <span className="mt-0.5 block text-xs leading-[1.5] text-fg-3">{field.hint}</span>
              </span>
              <div className="relative flex items-center">
                <input
                  className="field-control h-10 pr-12 font-mono [appearance:textfield] [&::-webkit-inner-spin-button]:appearance-none"
                  type="number"
                  min={1}
                  max={87600}
                  step={1}
                  value={form.ttl[field.key]}
                  onChange={(event) => setTtl(field.key, event.target.value)}
                  disabled={saving}
                />
                <span className="pointer-events-none absolute right-3 text-xs text-fg-3">小时</span>
              </div>
            </label>
          ))}
        </div>
        <div className="border-t border-line pt-5">
          <h3 className="m-0 text-[13.5px] leading-normal font-semibold text-fg">匹配与兜底策略</h3>
          <p className="mt-1 mb-0 text-xs leading-[1.6] text-fg-3">
            调整相似命中的判定阈值、上游失败时的过期缓存兜底窗口，以及网页抓取缓存时长。保存后立即生效。
          </p>
          <div className="mt-4 grid grid-cols-2 gap-x-6 gap-y-4 max-md:grid-cols-1">
            <label className="flex min-w-0 flex-col gap-[7px]">
              <span className={FIELD_LABEL}>
                过期兜底保留
                <span className={FIELD_HINT}>上游失败时复用过期缓存</span>
              </span>
              <div className="relative flex items-center">
                <input
                  className="field-control h-10 pr-12 font-mono [appearance:textfield] [&::-webkit-inner-spin-button]:appearance-none"
                  type="number"
                  min={0}
                  max={87600}
                  step={1}
                  value={form.staleGraceHours}
                  onChange={(event) => setScalarField('staleGraceHours', event.target.value)}
                  disabled={saving}
                />
                <span className="pointer-events-none absolute right-3 text-xs text-fg-3">小时</span>
              </div>
            </label>
            <label className="flex min-w-0 flex-col gap-[7px]">
              <span className={FIELD_LABEL}>
                抓取缓存有效期
                <span className={FIELD_HINT}>0 表示关闭抓取缓存</span>
              </span>
              <div className="relative flex items-center">
                <input
                  className="field-control h-10 pr-12 font-mono [appearance:textfield] [&::-webkit-inner-spin-button]:appearance-none"
                  type="number"
                  min={0}
                  max={87600}
                  step={1}
                  value={form.fetchCacheHours}
                  onChange={(event) => setScalarField('fetchCacheHours', event.target.value)}
                  disabled={saving}
                />
                <span className="pointer-events-none absolute right-3 text-xs text-fg-3">小时</span>
              </div>
            </label>
            <label className="flex min-w-0 flex-col gap-[7px]">
              <span className={FIELD_LABEL}>
                相似 Jaccard 阈值
                <span className={FIELD_HINT}>范围 0.30–0.99</span>
              </span>
              <input
                className="field-control h-10 font-mono"
                type="number"
                min={0.3}
                max={0.99}
                step={0.01}
                value={form.fuzzyJaccard}
                onChange={(event) => setScalarField('fuzzyJaccard', event.target.value)}
                disabled={saving}
              />
            </label>
            <label className="flex min-w-0 flex-col gap-[7px]">
              <span className={FIELD_LABEL}>
                相似序列阈值
                <span className={FIELD_HINT}>范围 0.30–0.99</span>
              </span>
              <input
                className="field-control h-10 font-mono"
                type="number"
                min={0.3}
                max={0.99}
                step={0.01}
                value={form.fuzzySequence}
                onChange={(event) => setScalarField('fuzzySequence', event.target.value)}
                disabled={saving}
              />
            </label>
          </div>
        </div>
      </>
    ) : tab === 'proxy' ? (
      <>
        <SectionHead
          title="抓取代理"
          description="选择可用的抓取线路，保存后仅影响之后的抓取请求。"
        />
        <div className="grid grid-cols-2 gap-x-8 border-t border-line max-md:grid-cols-1">
          {proxyRoutes.map((route) => {
            const checked = route.isDirect
              ? directActive
              : Boolean(route.url && activeProxyUrls.includes(route.url))
            return (
              <label
                key={route.id}
                title={route.title}
                className={cx(
                  'flex items-center justify-between gap-4 border-b border-line py-4 max-md:py-3',
                  route.disabled ? 'cursor-not-allowed opacity-55' : 'cursor-pointer',
                )}
              >
                <span className="min-w-0 truncate text-[13.5px] leading-normal font-medium text-fg">
                  {route.label}
                </span>
                <span className="relative inline-flex shrink-0 items-center">
                  <input
                    type="checkbox"
                    className="peer sr-only"
                    checked={checked}
                    disabled={saving || route.disabled}
                    onChange={() => toggleProxyRoute(route)}
                    aria-label={`${checked ? '关闭' : '开启'} ${route.label} 线路`}
                  />
                  <span className="relative inline-block h-[19px] w-8 shrink-0 rounded-full bg-white/12 transition-colors duration-150 after:absolute after:top-0.5 after:left-0.5 after:size-[15px] after:rounded-full after:bg-[#c9c9d0] after:transition-[transform,background-color] after:duration-150 peer-checked:bg-accent peer-checked:after:translate-x-[13px] peer-checked:after:bg-[#fff7f0] peer-focus-visible:ring-2 peer-focus-visible:ring-accent/85 peer-focus-visible:ring-offset-2 peer-focus-visible:ring-offset-bg peer-disabled:opacity-50" />
                </span>
              </label>
            )
          })}
        </div>
      </>
    ) : (
      <>
        <SectionHead
          title="域名规则"
          description="每行一个主机名，仅填写域名，不包含协议、端口或路径。保存后立即生效。"
        />
        <div className="grid grid-cols-2 gap-4 max-md:grid-cols-1">
          <label className="flex min-w-0 flex-col gap-[7px]">
            <span className={FIELD_LABEL}>
              允许列表
              <span className={FIELD_HINT}>留空表示不限</span>
            </span>
            <textarea
              className="field-control textarea min-h-[220px] flex-1 resize-y py-3"
              rows={8}
              value={form.allowDomains}
              onChange={(event) => {
                touch()
                const value = event.target.value
                setForm((current) => (current ? { ...current, allowDomains: value } : current))
              }}
              placeholder={'example.com\ndocs.example.com'}
              spellCheck={false}
              disabled={saving}
            />
          </label>
          <label className="flex min-w-0 flex-col gap-[7px]">
            <span className={FIELD_LABEL}>
              拒绝列表
              <span className={FIELD_HINT}>优先级高于允许列表</span>
            </span>
            <textarea
              className="field-control textarea min-h-[220px] flex-1 resize-y py-3"
              rows={8}
              value={form.denyDomains}
              onChange={(event) => {
                touch()
                const value = event.target.value
                setForm((current) => (current ? { ...current, denyDomains: value } : current))
              }}
              placeholder="ads.example.com"
              spellCheck={false}
              disabled={saving}
            />
          </label>
        </div>
      </>
    )

  return (
    <div className="animate-view-in">
      <div className="grid grid-cols-[228px_minmax(0,1fr)] items-start gap-5 max-[900px]:grid-cols-1 max-md:gap-3.5">
        <aside className="sticky top-[88px] max-[900px]:static">
          <nav
            className="flex flex-col gap-1 max-[900px]:flex-row max-[900px]:gap-1.5 max-[900px]:overflow-x-auto max-[900px]:[scrollbar-width:none]"
            aria-label="设置分类"
            role="tablist"
            aria-orientation="vertical"
          >
            {TABS.map((item) => {
              const Icon = item.icon
              const active = tab === item.id
              const dirty = item.id === 'engines' ? false : dirtyTabs[item.id]
              return (
                <button
                  key={item.id}
                  type="button"
                  role="tab"
                  aria-selected={active}
                  aria-controls={`settings-panel-${item.id}`}
                  className={cx(
                    'flex shrink-0 items-center gap-3 rounded-lg px-2.5 py-2.5 text-left transition-colors duration-150 max-[900px]:gap-1.5 max-[900px]:px-2.5 max-[900px]:py-1.5',
                    active
                      ? 'bg-white/[0.06] text-fg'
                      : 'text-fg-3 hover:bg-white/[0.035] hover:text-fg-2',
                  )}
                  onClick={() => selectTab(item.id)}
                >
                  <Icon
                    size={16}
                    className={cx('shrink-0 max-[900px]:hidden', active ? 'text-fg-2' : 'text-fg-3')}
                    aria-hidden="true"
                  />
                  <span className="min-w-0 flex-1">
                    <span
                      className={cx(
                        'block text-[13.5px] leading-normal font-medium max-[900px]:text-[13px]',
                        active ? 'text-fg' : 'text-inherit',
                      )}
                    >
                      {item.label}
                    </span>
                    <span className="mt-0.5 block text-[10.5px] leading-[1.35] text-fg-3 max-[900px]:hidden">
                      {item.hint}
                    </span>
                  </span>
                  {dirty ? (
                    <span
                      className="size-1.5 shrink-0 rounded-full bg-accent"
                      title="有未保存的修改"
                      aria-label="有未保存的修改"
                    />
                  ) : null}
                </button>
              )
            })}
          </nav>
        </aside>

        <div
          className="min-w-0"
          id={`settings-panel-${tab}`}
          role="tabpanel"
          aria-label={TABS.find((item) => item.id === tab)?.label}
        >
          {tab === 'engines' ? <SearxngEnginesPanel onToast={onToast} /> : null}

          {tab !== 'engines' && loadError && !form ? (
            <ErrorState message={loadError} onRetry={() => void loadSettings()} />
          ) : null}

          {tab !== 'engines' && !loadError && !form ? (
            <SkeletonRows rows={4} variant="table" />
          ) : null}

          {tab !== 'engines' && form ? (
            <form
              className="flex min-w-0 flex-col gap-5"
              onSubmit={(event) => void handleSubmit(event)}
              noValidate
            >
              {formContent}

              <div className="flex flex-wrap items-center justify-between gap-3 border-t border-line pt-4 max-md:items-stretch">
                <div
                  className={cx(
                    'inline-flex items-center gap-[7px] text-xs leading-normal',
                    status.tone === 'success' && 'text-[#9fdcbd]',
                    status.tone === 'error' && 'text-[#f2a4a4]',
                    status.tone === 'neutral' && 'text-fg-3',
                  )}
                  role="status"
                  aria-live="polite"
                >
                  {status.tone === 'success' ? (
                    <CheckCircle2 size={15} className="shrink-0" aria-hidden="true" />
                  ) : status.tone === 'error' ? (
                    <AlertCircle size={15} className="shrink-0" aria-hidden="true" />
                  ) : (
                    <Info size={15} className="shrink-0" aria-hidden="true" />
                  )}
                  <span>{status.text}</span>
                </div>
                <div className="flex items-center gap-2.5 max-md:w-full">
                  <button
                    type="button"
                    className="btn btn-secondary max-md:flex-1"
                    onClick={() => void loadSettings(true)}
                    disabled={saving || loading}
                  >
                    <RotateCcw size={15} aria-hidden="true" />
                    还原
                  </button>
                  <button type="submit" className="btn btn-primary max-md:flex-1" disabled={saving || loading}>
                    <Save size={15} aria-hidden="true" />
                    {saving ? '保存中…' : '保存设置'}
                  </button>
                </div>
              </div>
            </form>
          ) : null}
        </div>
      </div>
    </div>
  )
}
