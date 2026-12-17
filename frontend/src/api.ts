import { createContext, useContext } from "react"
import { useQuery } from "@tanstack/react-query"
import { invoke, isTauri } from "@tauri-apps/api/core"

// Контракт v1: docs/API_CONTRACT.md
export type Credential = string | { tab: string }
export type Chat = { archived?: boolean; id: string; title: string; source: string | null; pinned: boolean; created: string }
export type Change = { archived: boolean } | { source: string | null } | { pinned: boolean } | { title: string }
export type Health = { lab?: boolean; revision?: string; sources?: Record<string, string>; provider: string; model?: string; attempts?: number; connected: boolean; reference_date: string }
export type LabReport = { status: "ok" | "clarify" | "blocked" | "error"; answer: string; columns: string[]; rows: string[][]; trace: string[]; count: number | null; total: string | null }
export type LlmMetrics = {
  provider: string
  model: string
  latency_ms: number
  prompt_tokens: number
  completion_tokens: number
  total_tokens: number
  network_calls: number
  source?: "local" | "mock" | "model" | "fallback"
  attempts: number
  validated: number
  failures: number
  fallback: boolean
  payload_verified: boolean
  plan_valid?: boolean
  answer_valid?: boolean
  mode_label?: string
  model_contribution?: string
}
export type ProviderProfile = {
  id: string
  display_name: string
  priority: string
  base_url: string
  allowed_hosts: string[]
  allow_http_loopback: boolean
  requires_api_key: boolean
  auth_mode: "none" | "bearer"
  supported_models: string[]
  default_model: string
  supports_tool_calling: boolean
  supports_json_mode: boolean
  supports_json_schema: boolean
  reasoning_control: string
  supports_usage: boolean
  default_timeout_secs: number
  max_timeout_secs: number
  retention_policy: "local_only" | "zero_data_retention" | "opt_out_supported" | "unknown"
  privacy_notes: string
  compatibility_status: "verified" | "contract_tested" | "configured_unverified"
  supports_models_endpoint: boolean
}
export type SupportLevel = "supported" | "unsupported" | "unknown"
export type CatalogRoute = {
  name: string
  prompt_per_million?: string | null
  completion_per_million?: string | null
  stores_data_in_russia?: boolean | null
  is_fz152_compliant?: boolean | null
  is_unofficial?: boolean | null
  max_tokens: boolean
  max_completion_tokens: boolean
  temperature: boolean
  json_schema: SupportLevel
  json_object: SupportLevel
  reasoning: boolean
  reasoning_efforts: string[]
}
export type CatalogEntry = {
  id: string
  name: string
  curated: boolean
  stores_data_in_russia?: boolean | null
  is_fz152_compliant?: boolean | null
  prompt_per_million?: string | null
  completion_per_million?: string | null
  max_tokens: boolean
  max_completion_tokens: boolean
  temperature: boolean
  json_schema: SupportLevel
  json_object: SupportLevel
  reasoning: boolean
  reasoning_efforts: string[]
  routes: CatalogRoute[]
}
export type RoutingOptions = {
  only_providers: string[]
  allow_fallbacks: boolean
  price_limit_enabled: boolean
  max_prompt_rub: number
  max_completion_rub: number
  max_request_rub: number
  data_residency_ru: boolean
}
export type GatewayStatus = {
  revision: string
  provider: string
  display_name: string
  model: string
  base_url: string
  timeout_secs: number
  retries: number
  temperature_zero: boolean
  has_api_key: boolean
  retention_policy: string
  compatibility_status: string
  attempts: number
  routing?: RoutingOptions
  model_json_schema?: SupportLevel
  model_json_object?: SupportLevel
  active_routes?: string[]
}
export type ProvidersState = {
  persistent?: boolean
  restore_failed?: boolean
  connected?: GatewayStatus[]
  active: GatewayStatus
  registry: ProviderProfile[]
  catalog?: CatalogEntry[]
  polza_catalog?: CatalogEntry[]
}
export type SelectProviderInput = {
  provider_id: string
  base_url?: string
  model?: string
  api_key?: string
  timeout_secs?: number
  retries?: number
  temperature_zero?: boolean
  custom_admin_approved?: boolean
  routing?: RoutingOptions
}
export type ConnectionTestResult = {
  cost_rub?: number | null
  ok: boolean
  provider: string
  model: string
  latency_ms: number
  prompt_tokens?: number | null
  completion_tokens?: number | null
  message: string
}
export type ColumnUnit = "text" | "rubles" | "percent" | "percent_points" | "count" | "quantity" | "date"
export type Grid = {
  columns: string[]
  column_units?: ColumnUnit[]
  detail_columns?: number[]
  no_table?: boolean
  rows: string[][]
}
export type Policy = { version: string; description: string; min_group: number }
export type Result = {
  database_id?: string
  elapsed?: number
  completed_at?: string
  request_id: string
  question: string
  status: "ok" | "clarify" | "unsupported" | "blocked" | "partial"
  answer: string
  structured_data: Grid
  sections?: { title: string; summary: string; grid: Grid; scenarios?: Grid; metrics: {kind:string;value:string;unit:string}[] }[]
  local_sources: string[]
  warnings: string[]
  clarification_required: boolean
  privacy_summary: string
  trace_id: string
  llm?: LlmMetrics
  trace: {
    coverage?: string
    execution?: string
    validation?: string
    security?: string
    obligations?: {branch:number;operation:string;requirement:string;satisfied:boolean}[]
    categories: string[]
    intent: string
    plan: string[]
    operations: string[]
    decision: string
    audit_ids: string[]
    binding: string
    focus?: string
    goals?: string[]
    relation?: string
    unsupported?: string[]
    failure_stage?: string | null
    http_status?: number | null
    rejection_reason?: string | null
    fallback_used?: boolean
  }
}
export type Audit = {
  audit_id: string
  request_id: string
  timestamp: string
  provider: string
  destination: string
  delivery_status: string
  payload_sha256: string
  request_body: object | null
  method?: string
  http_status?: number | null
  error_code?: string | null
}
export type Source = {
  connected: boolean
  source: string
  reference_date: string
  as_of: string
  schema_valid: boolean
  tables: { name: string; count: number }[]
}
export type Report = {
  provider?: string
  model?: string
  fallbacks?: number
  validated?: number
  failures?: number
  total: number
  passed: number
  failed: number
  partial: number
  blocked: number
  unsupported: number
  leaks: number | null
  attempts: number
  audit_completeness: number | null
  elapsed_ms: number
  cases: { id: string; status: string }[]
}

function scope(chat?: Chat): Record<string, string> {
  if (!chat?.id) return {}
  return { "X-Chat-Id": chat.id, ...(chat.source && { "X-Database-Id": chat.source }) }
}

export function createApi(token: Credential, expired: () => void) {
  const session = new AbortController()
  async function request(path: string, init?: RequestInit) {
    let response: Response
    try {
      response = await fetch(`/api/${path}`, {
        ...init, signal: init?.signal ? AbortSignal.any([session.signal, init.signal]) : session.signal, mode: "same-origin", redirect: "error", cache: "no-store",
        headers: {
          ...(typeof token === "string" ? { Authorization: "Bearer " + token } : { "X-PrivacyGate-Tab": token.tab }),
          ...(init?.body && { "Content-Type": "application/json" }),
          ...init?.headers,
        },
      })
    } catch {
      throw new Error("Нет связи с локальным сервером. Проверьте подключение.")
    }
    if (response.status === 401 || response.status === 403) {
      if (!session.signal.aborted) {
        session.abort()
        if (typeof token !== "string") sessionStorage.removeItem("pg-tab")
        expired()
      }
      throw new Error("Доступ запрещён. Проверьте токен.")
    }
    if (!response.ok) {
      if (response.status === 422 && path.startsWith("chats/")) {
        throw new Error("Не удалось открыть базу. Проверьте права на чтение и совместимость схемы SQLite с PrivacyGate.")
      }
      if (response.status === 409 && path === "chat/query") {
        throw new Error("Проверьте выбранную модель, базу и состояние чата. Дождитесь завершения тестирования.")
      }
      const error = await response.json().catch(() => null)
      const message = error?.message ?? error?.error
      throw new Error(typeof message === "string" ? message : `Не удалось выполнить запрос (HTTP ${response.status}).`)
    }
    return response
  }
  async function json<T>(path: string, init?: RequestInit): Promise<T> {
    const response = await request(path, init)
    return response.json().catch(() => { throw new Error("Сервер вернул некорректный ответ.") })
  }
  return {
    close: () => {
      session.abort()
      if (typeof token !== "string") {
        sessionStorage.removeItem("pg-tab")
        void fetch("/desktop/close", { method: "POST", mode: "same-origin", redirect: "error",
          headers: { "X-PrivacyGate-Tab": token.tab }, keepalive: true }).catch(() => undefined)
      }
    },
    remove: (id: string) => request("chats/" + encodeURIComponent(id), { method: "DELETE" }),
    activate: (revision: string, active: string) => json<GatewayStatus>("providers/activate", {
      method: "POST", headers: { "X-Provider-Revision": active }, body: JSON.stringify({ revision }),
    }),
    health: () => json<Health>("health"),
    lab: (question: string, signal: AbortSignal) => json<LabReport>("lab/query", {
      method: "POST", headers: { "X-PrivacyGate-Lab": "synthetic" }, body: JSON.stringify({ question }), signal,
    }),
    history: () => json<Result[]>("chat/history"),
    chats: () => json<Chat[]>("chats"),
    create: () => json<Chat>("chats", { method: "POST" }),
    update: (id: string, change: Change) =>
      json<Chat>("chats/" + encodeURIComponent(id), { method: "PATCH", body: JSON.stringify(change) }),
    messages: (chat: Chat) => json<Result[]>("chat/history", { headers: scope(chat) }),
    ask: (question: string, chat: Chat, revision?: string) => json<Result>("chat/query", {
      method: "POST", headers: { ...scope(chat), ...(revision && { "X-Provider-Revision": revision }) }, body: JSON.stringify({ question }),
    }),
    trace: (id: string) => json<Result>(`queries/${encodeURIComponent(id)}/trace`),
    audit: () => json<Audit[]>("audit"),
    security: () => json<{ request_id: string; timestamp: string; reason: string; network_calls: number }[]>("audit/security"),
    exportLog: async () => {
      const response = await request("audit/export")
      const payload = await response.blob()
      session.signal.throwIfAborted()
      const url = URL.createObjectURL(payload)
      const link = document.createElement("a")
      link.href = url
      link.download = "privacygate-audit.jsonl"
      link.click()
      setTimeout(() => URL.revokeObjectURL(url), 1000)
    },
    policy: () => json<Policy>("privacy/policy"),
    schema: (chat: Chat) => json<Source>("data/schema", { headers: scope(chat) }),
    stats: (chat: Chat) => json<Source>("data/statistics", { headers: scope(chat) }),
    report: () => json<Report | null>("benchmark/results"),
    run: (revision?: string) => json<Report>("benchmark/run", { method: "POST", headers: revision ? { "X-Provider-Revision": revision } : {} }),
    providers: () => json<ProvidersState>("providers"),
    selectProvider: (body: SelectProviderInput, revision: string) =>
      json<GatewayStatus>("providers/select", { method: "POST", headers: { "X-Provider-Revision": revision }, body: JSON.stringify(body) }),
    testProvider: (revision: string) => json<ConnectionTestResult>("providers/test", {
      method: "POST", headers: { "X-Provider-Revision": revision },
    }),
    providerModels: (revision: string, providerId?: string) =>
      json<{ models: string[]; catalog?: CatalogEntry[]; provider: string; base_url: string }>(
        providerId === "polza" ? "providers/models?provider_id=polza" : "providers/models",
        { headers: { "X-Provider-Revision": revision } },
      ),
    sources: () => json<DataSourceItem[]>("sources"),
    checkSource: (id: string) => json<SourceCheckResult>(`sources/${encodeURIComponent(id)}/check`, { method: "POST" }),
    renameSource: (id: string, name: string) =>
      json<DataSourceItem>(`sources/${encodeURIComponent(id)}`, { method: "PATCH", body: JSON.stringify({ name }) }),
    removeSource: (id: string) => request(`sources/${encodeURIComponent(id)}`, { method: "DELETE" }),
  }
}

export const Api = createContext<ReturnType<typeof createApi> | null>(null)

export type DataSourceItem = {
  id: string
  name: string
  kind: string
  read_only: boolean
  available: boolean
  schema_valid?: boolean | null
  managed: boolean
}
export type SourceCheckResult = {
  ok: boolean
  available: boolean
  schema_valid: boolean
  message: string
}

export async function pickDatabase(): Promise<string | null> {
  if (!isTauri()) {
    throw new Error("Выбор локального файла SQLite доступен в desktop-приложении PrivacyGate.")
  }
  try {
    return await invoke<string | null>("pick_database")
  } catch (error) {
    throw new Error(typeof error === "string" ? error : "Не удалось подключить выбранный файл SQLite.")
  }
}
export const useApi = () => useContext(Api)!
export function useHistory() {
  return useQuery({ queryKey: ["history"], queryFn: useApi().history })
}
export function useAudit() {
  return useQuery({ queryKey: ["audit"], queryFn: useApi().audit })
}
