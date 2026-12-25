export type ViewName = 'overview' | 'admin' | 'cache' | 'fetches' | 'logs' | 'test' | 'settings'

export interface SearchResult {
  title: string
  url: string
  snippet: string
}

export interface CacheEntry {
  cache_key: string
  query: string
  category: string
  engines?: string[]
  language: string | null
  time_range: string | null
  page: number
  result_count: number
  results?: SearchResult[]
  cached_at: string
  expires_at: string
  expired: boolean
  pinned: boolean
  exact_hits: number
  similar_hits: number
  last_hit_at?: string | null
  last_hit_type?: string | null
}

export interface DailyPoint {
  day: string
  exact: number
  similar: number
  misses: number
  stale?: number
}

export interface TtlBucket {
  key: string
  label: string
  count: number
}

export interface HotHit {
  cache_key: string
  query: string
  exact_hits: number
  similar_hits: number
  total_hits: number
  result_count: number
}

export interface ExpiringEntry {
  cache_key: string
  query: string
  expires_at: string
}

export interface MissReason {
  reason: string
  count: number
}

export interface MissDimension {
  dimension: string
  count: number
}

export interface OverviewData {
  entries: CacheEntry[]
  total: number
  matched: number
  fresh: number
  expired: number
  exact_hits: number
  similar_hits: number
  total_hits: number
  total_lookups_14d: number
  hit_rate_14d: number
  daily: DailyPoint[]
  hot_hits: HotHit[]
  expiring_soon: ExpiringEntry[]
  miss_reasons: MissReason[]
  miss_dimensions: MissDimension[]
  database_bytes: number
  ttl_buckets?: TtlBucket[]
  expiring_24h_count?: number
  last_cleanup_at?: string | null
  last_cleanup_count?: number
  last_cleanup_trigger?: string | null
  cleanup_grace_hours?: number
  saved_requests?: number
  avg_upstream_ms?: number
  upstream_calls_sampled?: number
  estimated_saved_ms?: number
  stale_hits_14d?: number
  proxy_health?: ProxyHealthItem[]
  limit: number
  offset: number
}

export interface EngineHealthItem {
  engine: string
  calls: number
  successes: number
  failures: number
  blocked: number
  success_rate: number
  avg_ms: number
  last_error: string | null
  last_seen: string | null
}

export interface ProxyHealthItem {
  proxy: string
  kind: 'direct' | 'proxy' | string
  calls: number
  successes: number
  failures: number
  success_rate: number
  avg_ms: number
  last_error: string | null
  last_seen: string | null
}

export interface CacheHealthResponse {
  engines: EngineHealthItem[]
  proxies: ProxyHealthItem[]
}

export interface CacheFilters {
  category?: string
  categories?: string[]
  engines?: string[]
  language?: string | null
  time_range?: string | null
  safesearch?: number
  pageno?: number
}

export interface HitEvent {
  at: string
  type: 'exact' | 'similar' | string
  similarity_score: number | null
}

export interface CacheDetail extends Omit<CacheEntry, 'filters' | 'page' | 'result_count'> {
  filters: CacheFilters
  ttl_remaining_seconds: number | null
  ttl_seconds: number | null
  hit_history: HitEvent[]
}

export interface FetchRecord {
  url: string
  status: number | null
  elapsed_ms: number
  proxy_port: string | null
  proxy_route?: string | null
  error_type: string | null
  created_at: string
}

export interface FetchResponse {
  total: number
  items: FetchRecord[]
}

export interface LogRecord {
  timestamp?: string
  level?: string
  logger?: string
  event?: string
  message?: string
  [key: string]: unknown
}

export interface LogsResponse {
  items: LogRecord[]
  total_loaded: number
  limit: number
  offset: number
}

export interface SettingsPayload {
  ttl_hours: {
    default: number
    day: number
    week: number
    month: number
    year: number
  }
  stale_grace_hours: number
  fetch_cache_hours: number
  fuzzy_min_jaccard: number
  fuzzy_min_sequence: number
  fetch_proxies: string[]
  allow_domains: string[]
  deny_domains: string[]
}

export interface SearxngEngine {
  name: string
  enabled: boolean
  categories: string[]
  shortcut: string
  overridden: boolean
}

export interface SearxngApplyState {
  status: string
  updated_at: string | null
  error?: string | null
}

export interface SearxngEnginesResponse {
  instance_name: string
  categories: string[]
  engines: SearxngEngine[]
  overrides: Record<string, boolean>
  apply: SearxngApplyState
  stale: boolean
}

export interface SearxngActionResponse {
  status: string
  updated?: number
  reset?: boolean
}

export interface TestSearchResponse {
  query?: unknown
  results?: SearchResult[]
  playground_ms?: number
  [key: string]: unknown
}

export interface FetchItemResponse {
  url: string
  status: 'ok' | 'error' | string
  http_status: number | null
  title: string | null
  markdown: string | null
  method: string | null
  cache_status: string | null
  requires_js: boolean
  warning: string | null
  cached_at: string | null
  content_type: string | null
  proxy_port: string | null
  proxy_route?: string | null
  max_chars: number
  truncated: boolean
  ms: number
  error_code: string | null
  message: string | null
}

export interface BatchFetchResponse {
  results: FetchItemResponse[]
  batch_total_ms: number
}

export interface ProxySubscriptionItem {
  name: string
  url: string
  enabled: boolean
  provider_key: string
  node_count: number
  updated_at: string | null
}

export interface ProxyCoreApplyState {
  status: string
  updated_at: string | null
  error?: string | null
}

export interface ProxySubscriptionsResponse {
  subscriptions: ProxySubscriptionItem[]
  core: {
    active: boolean
    reachable: boolean
    port: number
    api_port: number
    data_dir: string
    config_path: string
    reload_pending: boolean
    apply: ProxyCoreApplyState
  }
}

export interface ProxyGroupNode {
  name: string
  type: string
  alive: boolean
  delay_ms: number
  provider: string | null
}

export interface ProxyGroupItem {
  name: string
  label: string
  type: string
  strategy: string
  now: string | null
  member_count: number
  nodes: ProxyGroupNode[]
}

export interface ProxyProviderItem {
  name: string
  vehicle_type: string
  node_count: number
  updated_at: string | null
  subscription_info?: Record<string, number> | null
}

export interface ProxyGroupsResponse {
  groups: ProxyGroupItem[]
  providers: ProxyProviderItem[]
  core: {
    api_port: number
    reachable: boolean
    apply: ProxyCoreApplyState
  }
}
