import type {
  CacheDetail,
  CacheHealthResponse,
  FetchResponse,
  LogsResponse,
  OverviewData,
  SearxngActionResponse,
  SearxngEnginesResponse,
  SettingsPayload,
  TestFetchResponse,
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
  testSearch: (payload: {
    query: string[]
    time_range?: string
    language?: string
  }) => request<TestSearchResponse>('/cache/test/search', { method: 'POST', body: payload }),
  testFetch: (payload: { url: string }) =>
    request<TestFetchResponse>('/cache/test/fetch', { method: 'POST', body: payload }),
}
