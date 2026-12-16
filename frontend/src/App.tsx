import { useCallback, useEffect, useRef, useState } from 'react'
import { TopBar } from './components/TopBar'
import { DetailDrawer } from './components/DetailDrawer'
import { ConfirmDialog, TtlDialog } from './components/Modals'
import { Toasts, type ToastItem, type ToastTone } from './components/Toasts'
import { LandingView } from './views/LandingView'
import { OverviewView } from './views/OverviewView'
import { CacheView } from './views/CacheView'
import { FetchesView } from './views/FetchesView'
import { LogsView } from './views/LogsView'
import { PlaygroundView } from './views/PlaygroundView'
import { SettingsView } from './views/SettingsView'
import { cacheApi } from './api'
import type { CacheEntry, OverviewData, ViewName } from './types'
import { copyToClipboard } from './lib/dom'

const VIEWS: ViewName[] = ['overview', 'admin', 'cache', 'fetches', 'logs', 'test', 'settings']

function viewFromHash(): ViewName {
  const hash = window.location.hash.slice(1)
  return VIEWS.includes(hash as ViewName) ? (hash as ViewName) : 'overview'
}

interface ConfirmState {
  title: string
  description: string
  confirmLabel: string
  danger?: boolean
  onConfirm: () => Promise<void> | void
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : '操作失败，请稍后重试'
}

export default function App() {
  const [view, setView] = useState<ViewName>(viewFromHash)
  const [dataVersion, setDataVersion] = useState(0)
  const [overview, setOverview] = useState<OverviewData | null>(null)
  const [overviewLoading, setOverviewLoading] = useState(true)
  const [overviewError, setOverviewError] = useState('')
  const [overviewUpdatedAt, setOverviewUpdatedAt] = useState<Date | null>(null)
  const [detailKey, setDetailKey] = useState<string | null>(null)
  const [ttlEntry, setTtlEntry] = useState<CacheEntry | null>(null)
  const [confirm, setConfirm] = useState<ConfirmState | null>(null)
  const [toasts, setToasts] = useState<ToastItem[]>([])
  const toastId = useRef(0)

  const bumpData = useCallback(() => setDataVersion((value) => value + 1), [])

  const pushToast = useCallback((message: string, tone: ToastTone = 'success') => {
    const id = ++toastId.current
    setToasts((items) => [...items.slice(-2), { id, message, tone }])
    window.setTimeout(() => {
      setToasts((items) => items.filter((item) => item.id !== id))
    }, 3200)
  }, [])

  useEffect(() => {
    const handleHash = () => setView(viewFromHash())
    window.addEventListener('hashchange', handleHash)
    return () => window.removeEventListener('hashchange', handleHash)
  }, [])

  useEffect(() => {
    let active = true
    setOverviewLoading(true)
    setOverviewError('')
    cacheApi
      .overview()
      .then((data) => {
        if (!active) return
        setOverview(data)
        setOverviewUpdatedAt(new Date())
      })
      .catch((error: unknown) => {
        if (!active) return
        setOverviewError(messageOf(error))
      })
      .finally(() => {
        if (active) setOverviewLoading(false)
      })
    return () => {
      active = false
    }
  }, [dataVersion])

  const navigate = useCallback((next: ViewName) => {
    const url = new URL(window.location.href)
    url.hash = next
    window.history.replaceState(null, '', url)
    setView(next)
    window.scrollTo({ top: 0 })
  }, [])

  const onOpenDetail = useCallback((key: string) => setDetailKey(key), [])

  const onRefreshEntry = useCallback(
    async (entry: CacheEntry) => {
      try {
        await cacheApi.refresh(entry.cache_key)
        bumpData()
        pushToast('缓存已刷新', 'success')
      } catch (error) {
        pushToast(`刷新失败：${messageOf(error)}`, 'error')
      }
    },
    [bumpData, pushToast],
  )

  const onTogglePin = useCallback(
    async (entry: CacheEntry) => {
      const next = !entry.pinned
      try {
        await cacheApi.setPinned(entry.cache_key, next)
        bumpData()
        pushToast(next ? '已固定，缓存不再自动过期' : '已取消固定', 'success')
      } catch (error) {
        pushToast(`保存失败：${messageOf(error)}`, 'error')
      }
    },
    [bumpData, pushToast],
  )

  const onCopyQuery = useCallback(
    async (entry: CacheEntry) => {
      try {
        await copyToClipboard(entry.query)
        pushToast('已复制查询词', 'success')
      } catch (error) {
        pushToast(`复制失败：${messageOf(error)}`, 'error')
      }
    },
    [pushToast],
  )

  const onEditTtl = useCallback((entry: CacheEntry) => setTtlEntry(entry), [])

  const handleTtlSubmit = useCallback(
    async (entry: CacheEntry, hours: number) => {
      await cacheApi.setTtl(entry.cache_key, Math.round(hours * 3600))
      bumpData()
      pushToast('缓存有效期已更新', 'success')
    },
    [bumpData, pushToast],
  )

  const onDelete = useCallback(
    (entry: CacheEntry) => {
      setConfirm({
        title: '删除缓存记录',
        description: `确定删除「${entry.query}」的缓存吗？此操作无法撤销。`,
        confirmLabel: '删除记录',
        danger: true,
        onConfirm: async () => {
          await cacheApi.remove(entry.cache_key)
          bumpData()
          pushToast('缓存记录已删除', 'success')
        },
      })
    },
    [bumpData, pushToast],
  )

  const onBulkDelete = useCallback(
    (keys: string[]) => {
      if (!keys.length) return
      setConfirm({
        title: '删除选中的缓存记录',
        description: `确定删除选中的 ${keys.length} 条缓存记录吗？此操作无法撤销。`,
        confirmLabel: '删除记录',
        danger: true,
        onConfirm: async () => {
          const result = await cacheApi.action('delete', keys)
          bumpData()
          pushToast(`已删除 ${result.deleted} 条记录`, 'success')
        },
      })
    },
    [bumpData, pushToast],
  )

  const onClearExpired = useCallback(() => {
    setConfirm({
      title: '清理过期缓存',
      description: '将删除所有已过期且未固定的缓存记录，此操作无法撤销。',
      confirmLabel: '清理过期',
      onConfirm: async () => {
        const result = await cacheApi.action('clear_expired')
        bumpData()
        pushToast(`已清理 ${result.deleted} 条过期记录`, 'success')
      },
    })
  }, [bumpData, pushToast])

  const onClearAll = useCallback(() => {
    setConfirm({
      title: '清空全部缓存',
      description: '将删除全部缓存记录及其命中历史，此操作无法撤销，请谨慎操作。',
      confirmLabel: '清空缓存',
      danger: true,
      onConfirm: async () => {
        const result = await cacheApi.action('clear_all')
        bumpData()
        pushToast(`已清空 ${result.deleted} 条缓存记录`, 'success')
      },
    })
  }, [bumpData, pushToast])

  const entryActions = {
    onOpenDetail,
    onRefresh: onRefreshEntry,
    onTogglePin,
    onEditTtl,
    onCopy: onCopyQuery,
    onDelete,
  }

  return (
    <div className="flex min-h-screen flex-col">
      {view !== 'overview' ? <TopBar view={view} onNavigate={navigate} /> : null}

      <main className="mx-auto w-full max-w-[1400px] flex-1 px-7 pt-8 pb-[72px] max-md:px-4 max-md:pt-6 max-md:pb-14">
        {view === 'overview' ? <LandingView data={overview} onNavigate={navigate} /> : null}

        {view === 'admin' ? (
          <OverviewView
            data={overview}
            loading={overviewLoading}
            error={overviewError}
            updatedAt={overviewUpdatedAt}
            onReload={bumpData}
            onNavigate={navigate}
            {...entryActions}
          />
        ) : null}

        {view === 'cache' ? (
          <CacheView
            dataVersion={dataVersion}
            onBulkDelete={onBulkDelete}
            onClearExpired={onClearExpired}
            onClearAll={onClearAll}
            {...entryActions}
          />
        ) : null}

        {view === 'fetches' ? <FetchesView onNavigate={navigate} /> : null}
        {view === 'logs' ? <LogsView /> : null}
        {view === 'test' ? <PlaygroundView onToast={pushToast} onMutated={bumpData} /> : null}
        {view === 'settings' ? <SettingsView onToast={pushToast} /> : null}
      </main>

      <DetailDrawer cacheKey={detailKey} onClose={() => setDetailKey(null)} />

      <ConfirmDialog
        open={Boolean(confirm)}
        title={confirm?.title ?? ''}
        description={confirm?.description ?? ''}
        confirmLabel={confirm?.confirmLabel ?? '确认'}
        danger={confirm?.danger}
        onConfirm={confirm?.onConfirm ?? (() => undefined)}
        onClose={() => setConfirm(null)}
      />

      <TtlDialog entry={ttlEntry} onClose={() => setTtlEntry(null)} onSubmit={handleTtlSubmit} />

      <Toasts items={toasts} />
    </div>
  )
}
