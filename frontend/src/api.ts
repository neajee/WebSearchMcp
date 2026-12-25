import type {
  CacheDetail,
  CacheHealthResponse,
  FetchResponse,
  LogsResponse,
  OverviewData,
  ProxyGroupsResponse,
  ProxySubscriptionsResponse,
  SearxngActionResponse,
  SearxngEnginesResponse,
  SettingsPayload,
  BatchFetchResponse,
  TestSearchResponse,
} from './types'

const API_BASE = window.location.pathname.startsWith('/web-search/') ? '/web-search' : ''

export const apiPath = (path: string) => `${API_BASE}${path}`

interface RequestOptions extends Omit<RequestInit, 'body'> {
  body?: unknown
}

export async function request<T>(path: string, options: RequestOptions = {}): Promise<T> {
  const { body, headers, ...rest } = options
  const response = await fetch(apiPath(path), {
    cache: 'no-store',
    ...rest,
    headers: {
      ...(body !== undefined ? { 'Content-Type': 'application/json' } : {}),
      ...headers,
    },
    body: body !== undefined ? JSON.stringify(body) : undefined,
  })

  const contentType = response.headers.get('content-type') ?? ''
  const payload = contentType.includes('json') ? await response.json() : await response.text()

  if (!response.ok) {
    const message =
      payload && typeof payload === 'object' && 'error' in payload
        ? String((payload as { error: unknown }).error)
        : `请求失败（HTTP ${response.status}）`
    throw new Error(message)
  }

  return payload as T
}

export const cacheApi = {
  overview: () => request<OverviewData>('/cache/data?limit=6&offset=0&sort=recent'),
  list: (params: URLSearchParams) => request<OverviewData>(`/cache/data?${params.toString()}`),
  detail: (key: string) => request<CacheDetail>(`/cache/data/${encodeURIComponent(key)}`),
  refresh: (key: string) =>
    request<unknown>(`/cache/data/${encodeURIComponent(key)}/refresh`, {
      method: 'POST',
      body: {},
    }),
  setPinned: (key: string, pinned: boolean) =>
    request<{ updated: boolean }>(`/cache/data/${encodeURIComponent(key)}`, {
      method: 'PATCH',
      body: { pinned },
    }),
  setTtl: (key: string, ttlSeconds: number) =>
    request<{ updated: boolean }>(`/cache/data/${encodeURIComponent(key)}`, {
      method: 'PATCH',
      body: { ttl_seconds: ttlSeconds },
    }),
  remove: (key: string) =>
    request<{ deleted: number }>(`/cache/data/${encodeURIComponent(key)}`, { method: 'DELETE' }),
  action: (action: 'delete' | 'clear_expired' | 'clear_all', keys: string[] = []) =>
    request<{ deleted: number }>('/cache/actions', {
      method: 'POST',
      body: { action, keys },
    }),
  fetches: (params: URLSearchParams) => request<FetchResponse>(`/cache/fetches?${params.toString()}`),
  logs: (params: URLSearchParams) => request<LogsResponse>(`/cache/logs?${params.toString()}`),
  health: () => request<CacheHealthResponse>('/cache/health'),
  settings: () => request<SettingsPayload>('/cache/settings'),
  saveSettings: (payload: SettingsPayload) =>
    request<SettingsPayload>('/cache/settings', { method: 'PUT', body: payload }),
  searxngEngines: () => request<SearxngEnginesResponse>('/cache/searxng/engines'),
  saveSearxngEngines: (engines: Array<{ name: string; enabled: boolean }>) =>
    request<SearxngActionResponse>('/cache/searxng/engines', {
      method: 'PUT',
      body: { engines },
    }),
  resetSearxngEngines: () =>
    request<SearxngActionResponse>('/cache/searxng/engines', { method: 'DELETE' }),
  proxySubscriptions: () => request<ProxySubscriptionsResponse>('/cache/proxy/subscriptions'),
  saveProxySubscriptions: (subscriptions: Array<{ name: string; url: string; enabled: boolean }>) =>
    request<{ status: string; count: number }>('/cache/proxy/subscriptions', {
      method: 'PUT',
      body: { subscriptions },
    }),
  refreshProxySubscriptions: () =>
    request<{ status: string }>('/cache/proxy/subscriptions/refresh', {
      method: 'POST',
      body: {},
    }),
  proxyGroups: () => request<ProxyGroupsResponse>('/cache/proxy/groups'),
  testSearch: (
    payload: {
      query: string[]
      time_range?: string
      language?: string
      mode?: string
    },
    onEvent?: (event: string, data: TestSearchResponse) => void,
  ) => streamSearch(payload, onEvent),
  testFetch: (payload: { url: string; method?: string; render?: boolean; max_chars?: number }) =>
    request<BatchFetchResponse>('/fetch', { method: 'POST', body: payload }),
}

async function streamSearch(
  payload: {
    query: string[]
    time_range?: string
    language?: string
    mode?: string
  },
  onEvent?: (event: string, data: TestSearchResponse) => void,
): Promise<TestSearchResponse> {
  const response = await fetch(apiPath('/search'), {
    method: 'POST',
    cache: 'no-store',
    headers: {
      'Content-Type': 'application/json',
      Accept: 'text/event-stream',
    },
    body: JSON.stringify(payload),
  })
  const contentType = response.headers.get('content-type') ?? ''
  if (!response.ok) {
    let message = `请求失败（HTTP ${response.status}）`
    try {
      const payload = await response.json()
      if (payload && typeof payload === 'object' && 'error' in payload) {
        message = String((payload as { error: unknown }).error)
      }
    } catch {
      // ignore malformed error bodies
    }
    throw new Error(message)
  }
  if (!contentType.includes('text/event-stream')) {
    throw new Error('搜索接口必须返回 SSE')
  }
  if (!response.body) {
    throw new Error('浏览器不支持流式响应')
  }
  const reader = response.body.getReader()
  const decoder = new TextDecoder()
  let buffer = ''
  let eventName = 'message'
  let dataLines: string[] = []
  let finalData: TestSearchResponse | null = null
  const dispatch = () => {
    if (!dataLines.length) {
      eventName = 'message'
      return
    }
    const raw = dataLines.join('\n')
    dataLines = []
    try {
      const data = JSON.parse(raw) as TestSearchResponse
      if (eventName === 'cached' || eventName === 'update') {
        onEvent?.(eventName, data)
      }
      if (eventName === 'update') {
        finalData = data
      }
    } catch {
      // ignore malformed event payloads
    }
    eventName = 'message'
  }
  while (true) {
    const { done, value } = await reader.read()
    if (done) break
    buffer += decoder.decode(value, { stream: true })
    let boundary = buffer.indexOf('\n\n')
    while (boundary !== -1) {
      const block = buffer.slice(0, boundary)
      buffer = buffer.slice(boundary + 2)
      for (const line of block.split('\n')) {
        if (line.startsWith('event:')) {
          eventName = line.slice(6).trim()
        } else if (line.startsWith('data:')) {
          dataLines.push(line.slice(5).trimStart())
        }
      }
      dispatch()
      boundary = buffer.indexOf('\n\n')
    }
  }
  dispatch()
  if (!finalData) {
    throw new Error('搜索流未返回最终结果')
  }
  return finalData
}
