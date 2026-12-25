import { useCallback, useEffect, useMemo, useState, type FormEvent } from 'react'
import {
  AlertCircle,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Info,
  Loader2,
  Plus,
  RefreshCw,
  RotateCcw,
  Save,
  Server,
  Trash2,
} from 'lucide-react'
import { cacheApi } from '../api'
import type { ProxyGroupsResponse, ProxySubscriptionsResponse } from '../types'
import type { ToastTone } from './Toasts'
import { cx } from '../lib/dom'

interface DraftSubscription {
  name: string
  url: string
  enabled: boolean
}

interface ProxyCorePanelProps {
  onToast: (message: string, tone?: ToastTone) => void
}

const PANEL_HINT = 'text-xs font-normal text-fg-3'
const FIELD_LABEL = 'flex items-center justify-between gap-2.5 text-xs leading-[1.4] font-medium text-fg-2'

function toDraft(data: ProxySubscriptionsResponse): DraftSubscription[] {
  return data.subscriptions.map((item) => ({
    name: item.name,
    url: item.url,
    enabled: item.enabled,
  }))
}

function formatTime(value?: string | null): string {
  if (!value) return '尚未更新'
  const parsed = new Date(value)
  if (Number.isNaN(parsed.getTime())) return value
  return parsed.toLocaleString()
}

function applyTone(status?: string): 'neutral' | 'success' | 'error' {
  if (status === 'applied') return 'success'
  if (status === 'error') return 'error'
  return 'neutral'
}

function GroupCard({ group, expanded, onToggle }: {
  group: ProxyGroupsResponse['groups'][number]
  expanded: boolean
  onToggle: () => void
}) {
  const visible = expanded ? group.nodes : group.nodes.slice(0, 10)
  const hidden = Math.max(0, group.nodes.length - visible.length)
  return (
    <div className="flex min-w-0 flex-col rounded-xl border border-line bg-white/[0.025]">
      <div className="flex items-start justify-between gap-3 border-b border-line px-4 py-3">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <span className="truncate text-[13.5px] leading-normal font-semibold text-fg">{group.label}</span>
            <span className="rounded-md bg-white/[0.06] px-1.5 py-0.5 font-mono text-[10.5px] text-fg-3">{group.name}</span>
          </div>
          <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-[11.5px] text-fg-3">
            <span>{group.member_count} 个节点</span>
            {group.strategy ? <span>· {group.strategy}</span> : null}
            {group.now ? <span className="truncate">· 当前 {group.now}</span> : null}
          </div>
        </div>
        <span className="shrink-0 rounded-md border border-line px-2 py-0.5 text-[10.5px] text-fg-3">
          {group.type}
        </span>
      </div>
      <div className="flex flex-col divide-y divide-line/70">
        {visible.length === 0 ? (
          <div className="px-4 py-5 text-xs text-fg-3">该分组当前没有匹配的节点。</div>
        ) : (
          visible.map((node) => (
            <div key={node.name} className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-3 px-4 py-2.5">
              <div className="flex min-w-0 items-center gap-2">
                <span
                  className={cx(
                    'size-1.5 shrink-0 rounded-full',
                    node.alive ? 'bg-[#6fd3a2]' : 'bg-[#e17878]',
                  )}
                  title={node.alive ? '节点存活' : '节点不可用'}
                />
                <span className="truncate text-[12.5px] text-fg-2" title={node.name}>{node.name}</span>
              </div>
              <div className="flex shrink-0 items-center gap-1.5 font-mono text-[10.5px] text-fg-3">
                {node.provider ? (
                  <span className="rounded bg-white/[0.055] px-1.5 py-0.5">{node.provider}</span>
                ) : null}
                {node.type ? <span>{node.type}</span> : null}
                {node.delay_ms > 0 ? <span>{node.delay_ms}ms</span> : null}
              </div>
            </div>
          ))
        )}
        {group.nodes.length > 10 ? (
          <button
            type="button"
            className="flex w-full items-center justify-center gap-1.5 px-4 py-2 text-[11.5px] text-fg-3 transition-colors hover:text-fg-2"
            onClick={onToggle}
          >
            {expanded ? <ChevronUp size={13} aria-hidden="true" /> : <ChevronDown size={13} aria-hidden="true" />}
            {expanded ? '收起节点' : `展开其余 ${hidden} 个节点`}
          </button>
        ) : null}
      </div>
    </div>
  )
}

export function ProxyCorePanel({ onToast }: ProxyCorePanelProps) {
  const [data, setData] = useState<ProxySubscriptionsResponse | null>(null)
  const [groups, setGroups] = useState<ProxyGroupsResponse | null>(null)
  const [form, setForm] = useState<DraftSubscription[] | null>(null)
  const [baseline, setBaseline] = useState<DraftSubscription[] | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [groupsError, setGroupsError] = useState('')
  const [saving, setSaving] = useState(false)
  const [refreshing, setRefreshing] = useState(false)
  const [reloading, setReloading] = useState(false)
  const [status, setStatus] = useState<{ tone: 'neutral' | 'success' | 'error'; text: string }>({
    tone: 'neutral',
    text: '修改订阅后保存，Rust 代理核心会自动重载',
  })
  const [expanded, setExpanded] = useState<Record<string, boolean>>({})

  const loadGroups = useCallback(async () => {
    try {
      const result = await cacheApi.proxyGroups()
      setGroups(result)
      setGroupsError('')
    } catch (cause) {
      setGroupsError(cause instanceof Error ? cause.message : '读取 IP 组失败')
    }
  }, [])

  const load = useCallback(async (announce = false) => {
    setLoading(true)
    setError('')
    try {
      const result = await cacheApi.proxySubscriptions()
      const next = toDraft(result)
      setData(result)
      if (!announce) {
        setForm(next)
        setBaseline(next)
      } else {
        setForm(next)
        setBaseline(next)
        setStatus({ tone: 'neutral', text: '已还原为当前保存的订阅' })
      }
      void loadGroups()
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : '读取代理订阅失败')
    } finally {
      setLoading(false)
    }
  }, [loadGroups])

  useEffect(() => {
    void load()
  }, [load])

  useEffect(() => {
    if (!reloading) return
    const timer = window.setInterval(() => {
      void load(false)
    }, 1400)
    const stop = window.setTimeout(() => setReloading(false), 20000)
    return () => {
      window.clearInterval(timer)
      window.clearTimeout(stop)
    }
  }, [reloading, load])

  useEffect(() => {
    const apply = data?.core.apply
    if (!reloading || !apply) return
    if (apply.status === 'applied' && !data?.core.reload_pending) {
      setReloading(false)
      setStatus({ tone: 'success', text: '订阅已保存并应用到代理核心' })
    } else if (apply.status === 'error') {
      setReloading(false)
      setStatus({ tone: 'error', text: `代理核心重载失败：${apply.error ?? '未知错误'}` })
    }
  }, [data, reloading])

  const dirty = useMemo(() => {
    if (!form || !baseline) return false
    return JSON.stringify(form) !== JSON.stringify(baseline)
  }, [form, baseline])

  const enabledCount = useMemo(() => form?.filter((item) => item.enabled).length ?? 0, [form])

  const touch = () => {
    setStatus({ tone: 'neutral', text: '修改订阅后保存，Rust 代理核心会自动重载' })
  }

  const updateItem = (index: number, patch: Partial<DraftSubscription>) => {
    touch()
    setForm((current) => current?.map((item, itemIndex) => (itemIndex === index ? { ...item, ...patch } : item)) ?? current)
  }

  const addItem = () => {
    if (!form) return
    touch()
    setForm([...form, { name: `sub${form.length + 1}`, url: '', enabled: true }])
  }

  const removeItem = (index: number) => {
    touch()
    setForm((current) => current?.filter((_, itemIndex) => itemIndex !== index) ?? current)
  }

  const handleSave = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault()
    if (!form || saving) return
    if (!form.length) {
      setStatus({ tone: 'error', text: '至少保留一个代理订阅' })
      return
    }
    if (!form.some((item) => item.enabled)) {
      setStatus({ tone: 'error', text: '至少启用一个代理订阅' })
      return
    }
    const normalized = form.map((item, index) => ({
      name: item.name.trim() || `sub${index + 1}`,
      url: item.url.trim(),
      enabled: item.enabled,
    }))
    for (const item of normalized) {
      if (!item.url) {
        setStatus({ tone: 'error', text: `订阅「${item.name}」缺少 URL` })
        return
      }
      if (!/^https?:\/\//i.test(item.url)) {
        setStatus({ tone: 'error', text: `订阅「${item.name}」必须是 http/https URL` })
        return
      }
    }
    setSaving(true)
    setStatus({ tone: 'neutral', text: '正在保存订阅…' })
    try {
      await cacheApi.saveProxySubscriptions(normalized)
      setForm(normalized)
      setBaseline(normalized)
      setReloading(true)
      setStatus({ tone: 'neutral', text: '已保存，代理核心正在重载订阅…' })
      onToast('订阅已保存，代理核心正在重载', 'success')
      window.setTimeout(() => void load(false), 1200)
    } catch (cause) {
      const message = cause instanceof Error ? cause.message : '保存订阅失败'
      setStatus({ tone: 'error', text: `保存失败：${message}` })
      onToast(`保存订阅失败：${message}`, 'error')
    } finally {
      setSaving(false)
    }
  }

  const handleRefresh = async () => {
    if (refreshing || saving) return
    setRefreshing(true)
    try {
      await cacheApi.refreshProxySubscriptions()
      setReloading(true)
      setStatus({ tone: 'neutral', text: '正在刷新订阅与节点…' })
      onToast('已触发订阅刷新', 'success')
      window.setTimeout(() => void load(false), 1200)
    } catch (cause) {
      const message = cause instanceof Error ? cause.message : '刷新订阅失败'
      setStatus({ tone: 'error', text: message })
      onToast(message, 'error')
    } finally {
      setRefreshing(false)
    }
  }

  if (loading && !data) {
    return <div className="py-10 text-sm text-fg-3">正在读取代理订阅…</div>
  }

  if (error && !data) {
    return (
      <div className="flex flex-col items-start gap-3 rounded-xl border border-line p-5">
        <div className="flex items-center gap-2 text-sm text-[#f2a4a4]">
          <AlertCircle size={16} aria-hidden="true" />
          {error}
        </div>
        <button type="button" className="btn btn-secondary" onClick={() => void load()}>
          <RotateCcw size={15} aria-hidden="true" />
          重试
        </button>
      </div>
    )
  }

  if (!data || !form) return null
  const apply = data.core.apply
  const tone = applyTone(apply.status)
  const groupsList = groups?.groups ?? []

  return (
    <div className="flex min-w-0 flex-col gap-6">
      <div className="min-w-0">
        <h2 className="m-0 text-[15.5px] leading-[1.4] font-semibold tracking-[-0.015em]">抓取代理与 IP 组</h2>
        <p className="mt-1 mb-0 max-w-[720px] text-[12.5px] leading-[1.55] text-fg-3">
          管理内置 Rust 代理核心（meow-rs）单独导入的 Clash 订阅；搜索与抓取通过本地核心按域名分流到不同 IP 组。
        </p>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-line bg-white/[0.025] px-4 py-3">
        <div className="flex flex-wrap items-center gap-x-4 gap-y-2 text-xs text-fg-3">
          <span className="inline-flex items-center gap-2">
            <span className={cx('size-2 rounded-full', data.core.reachable ? 'bg-[#6fd3a2]' : 'bg-[#e17878]')} />
            <span className={data.core.reachable ? 'text-fg-2' : 'text-[#f2a4a4]'}>
              {data.core.reachable ? 'Rust 核心运行中' : 'Rust 核心不可达'}
            </span>
          </span>
          <span className="font-mono">127.0.0.1:{data.core.port}</span>
          <span>API :{data.core.api_port}</span>
          <span className="inline-flex items-center gap-1.5">
            {tone === 'success' ? <CheckCircle2 size={13} className="text-[#9fdcbd]" /> : tone === 'error' ? <AlertCircle size={13} className="text-[#f2a4a4]" /> : <Info size={13} />}
            状态：{apply.status === 'applied' ? '已应用' : apply.status === 'reloading' ? '重载中' : apply.status === 'error' ? '失败' : apply.status}
          </span>
          {apply.error ? <span className="text-[#f2a4a4]">{apply.error}</span> : null}
        </div>
        <button
          type="button"
          className="btn btn-secondary h-9"
          onClick={() => void handleRefresh()}
          disabled={refreshing || saving || reloading}
        >
          <RefreshCw size={14} className={refreshing || reloading ? 'animate-spin' : ''} aria-hidden="true" />
          刷新订阅
        </button>
      </div>

      <form className="flex min-w-0 flex-col gap-4" onSubmit={(event) => void handleSave(event)} noValidate>
        <div className="flex flex-wrap items-end justify-between gap-3">
          <div>
            <h3 className="m-0 text-[13.5px] font-semibold text-fg">订阅管理</h3>
            <p className="mt-1 mb-0 text-xs text-fg-3">支持多个机场订阅；关闭开关可临时停用，保存后自动重载核心。</p>
          </div>
          <button type="button" className="btn btn-secondary h-9" onClick={addItem} disabled={saving || form.length >= 30}>
            <Plus size={14} aria-hidden="true" />
            添加订阅
          </button>
        </div>

        <div className="flex flex-col gap-2.5">
          {form.map((item, index) => {
            const saved = data.subscriptions.find((entry) => entry.name === item.name)
            return (
              <div
                key={`${index}-${saved?.provider_key ?? 'new'}`}
                className="grid grid-cols-[auto_minmax(120px,180px)_minmax(0,1fr)_auto_auto] items-center gap-3 rounded-xl border border-line px-3.5 py-3 max-[1050px]:grid-cols-[auto_minmax(0,1fr)_auto] max-[1050px]:gap-y-2"
              >
                <label className="inline-flex items-center" title={item.enabled ? '已启用' : '已停用'}>
                  <span className="relative inline-flex shrink-0 items-center">
                    <input
                      type="checkbox"
                      className="peer sr-only"
                      checked={item.enabled}
                      disabled={saving}
                      onChange={(event) => updateItem(index, { enabled: event.target.checked })}
                      aria-label={`${item.enabled ? '停用' : '启用'}订阅 ${item.name}`}
                    />
                    <span className="relative inline-block h-[19px] w-8 shrink-0 rounded-full bg-white/12 transition-colors duration-150 after:absolute after:top-0.5 after:left-0.5 after:size-[15px] after:rounded-full after:bg-[#c9c9d0] after:transition-[transform,background-color] after:duration-150 peer-checked:bg-accent peer-checked:after:translate-x-[13px] peer-checked:after:bg-[#fff7f0] peer-focus-visible:ring-2 peer-focus-visible:ring-accent/85 peer-focus-visible:ring-offset-2 peer-focus-visible:ring-offset-bg" />
                  </span>
                </label>
                <input
                  className="field-control h-9 min-w-0 text-[12.5px]"
                  value={item.name}
                  placeholder={`sub${index + 1}`}
                  onChange={(event) => updateItem(index, { name: event.target.value })}
                  disabled={saving}
                  aria-label="订阅名称"
                />
                <input
                  className="field-control h-9 min-w-0 font-mono text-[11.5px] max-[1050px]:col-span-2 max-[1050px]:col-start-1"
                  value={item.url}
                  placeholder="https://example.com/api/v1/client/subscribe?token=..."
                  spellCheck={false}
                  onChange={(event) => updateItem(index, { url: event.target.value })}
                  disabled={saving}
                  aria-label="订阅 URL"
                />
                <div className="flex min-w-[112px] flex-col items-end text-right text-[11px] leading-[1.4] text-fg-3 max-[1050px]:items-start max-[1050px]:text-left">
                  <span className="font-mono">{saved ? `${saved.node_count} 节点` : '待保存'}</span>
                  <span className="max-w-[150px] truncate" title={saved?.updated_at ?? ''}>
                    {saved ? formatTime(saved.updated_at) : '新订阅'}
                  </span>
                </div>
                <button
                  type="button"
                  className="inline-flex size-8 items-center justify-center rounded-lg text-fg-3 transition-colors hover:bg-white/[0.06] hover:text-[#f2a4a4] disabled:opacity-50"
                  onClick={() => removeItem(index)}
                  disabled={saving || form.length <= 1}
                  aria-label={`删除订阅 ${item.name || index + 1}`}
                >
                  <Trash2 size={15} aria-hidden="true" />
                </button>
              </div>
            )
          })}
        </div>

        <div className="flex flex-wrap items-center justify-between gap-3 border-t border-line pt-4">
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
            {status.tone === 'success' ? <CheckCircle2 size={15} aria-hidden="true" /> : status.tone === 'error' ? <AlertCircle size={15} aria-hidden="true" /> : reloading ? <Loader2 size={15} className="animate-spin" aria-hidden="true" /> : <Info size={15} aria-hidden="true" />}
            <span>{status.text}</span>
            {enabledCount === 0 ? <span className="text-[#f2a4a4]">· 需要至少启用一个订阅</span> : null}
          </div>
          <div className="flex items-center gap-2.5 max-md:w-full">
            <button
              type="button"
              className="btn btn-secondary max-md:flex-1"
              onClick={() => {
                setForm(baseline ? baseline.map((item) => ({ ...item })) : [])
                setStatus({ tone: 'neutral', text: '已还原为当前保存的订阅' })
              }}
              disabled={saving || loading}
            >
              <RotateCcw size={15} aria-hidden="true" />
              还原
            </button>
            <button type="submit" className="btn btn-primary max-md:flex-1" disabled={saving || loading || !dirty}>
              <Save size={15} aria-hidden="true" />
              {saving ? '保存中…' : '保存订阅'}
            </button>
          </div>
        </div>
      </form>

      <div className="flex min-w-0 flex-col gap-3 border-t border-line pt-5">
        <div className="flex flex-wrap items-end justify-between gap-3">
          <div>
            <h3 className="m-0 inline-flex items-center gap-2 text-[13.5px] font-semibold text-fg">
              <Server size={15} className="text-fg-3" aria-hidden="true" />
              IP 组与节点
            </h3>
            <p className="mt-1 mb-0 text-xs text-fg-3">
              按域名哈希分流到不同节点；同一域名固定落点，不同引擎分散到不同订阅节点。
            </p>
          </div>
          {groups && groups.providers.length > 0 ? (
            <div className="flex flex-wrap items-center gap-1.5">
              {groups.providers.map((provider) => (
                <span
                  key={provider.name}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-line bg-white/[0.03] px-2 py-1 font-mono text-[10.5px] text-fg-3"
                  title={`最近更新：${formatTime(provider.updated_at)}`}
                >
                  {provider.name}
                  <span className="text-fg-2">{provider.node_count}</span>
                </span>
              ))}
            </div>
          ) : null}
        </div>

        {groupsError ? (
          <div className="flex items-start justify-between gap-3 rounded-xl border border-line px-4 py-3 text-xs text-[#f2a4a4]">
            <span className="inline-flex items-center gap-2"><AlertCircle size={14} aria-hidden="true" />{groupsError}</span>
            <button type="button" className="text-fg-3 underline" onClick={() => void loadGroups()}>重试</button>
          </div>
        ) : null}

        {groupsList.length === 0 && !groupsError ? (
          <div className="rounded-xl border border-line px-4 py-6 text-center text-xs text-fg-3">
            {loading ? '正在读取 IP 组…' : '暂无 IP 组信息。保存订阅并等待核心重载后再查看。'}
          </div>
        ) : (
          <div className="grid grid-cols-2 items-start gap-3 max-[1080px]:grid-cols-1">
            {groupsList.map((group) => (
              <GroupCard
                key={group.name}
                group={group}
                expanded={Boolean(expanded[group.name])}
                onToggle={() => setExpanded((current) => ({ ...current, [group.name]: !current[group.name] }))}
              />
            ))}
          </div>
        )}
      </div>
    </div>
  )
}
