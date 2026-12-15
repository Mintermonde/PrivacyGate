import { createContext, useContext } from "react"
import { useQuery } from "@tanstack/react-query"

// Контракт v1: docs/API_CONTRACT.md
export type Health = { provider: string; model?: string; attempts?: number; connected: boolean; reference_date: string }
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
}
export type ProvidersState = { active: GatewayStatus; registry: ProviderProfile[] }
export type SelectProviderInput = {
  provider_id: string
  base_url?: string
  model?: string
  api_key?: string
  timeout_secs?: number
  retries?: number
  temperature_zero?: boolean
  custom_admin_approved?: boolean
}
export type ConnectionTestResult = {
  ok: boolean
  provider: string
  model: string
  latency_ms: number
  prompt_tokens?: number | null
  completion_tokens?: number | null
  message: string
}
export type Policy = { version: string; description: string; min_group: number }
export type Result = {
  request_id: string
  question: string
  status: "ok" | "clarify" | "unsupported" | "blocked" | "partial"
  answer: string
  structured_data: { columns: string[]; rows: string[][] }
  local_sources: string[]
  warnings: string[]
  clarification_required: boolean
  privacy_summary: string
  trace_id: string
  llm?: LlmMetrics
  trace: {
    categories: string[]
    intent: string
    plan: string[]
    operations: string[]
    decision: string
    audit_ids: string[]
    binding: string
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

export function createApi(token: string, expired: () => void) {
  const session = new AbortController()
  async function request(path: string, init?: RequestInit) {
    let response: Response
    try {
      response = await fetch(`/api/${path}`, {
        ...init, signal: session.signal, mode: "same-origin", redirect: "error", cache: "no-store",
        headers: {
          Authorization: `Bearer ${token}`,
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
        expired()
      }
      throw new Error("Доступ запрещён. Проверьте токен.")
    }
    if (!response.ok) {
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
    close: () => session.abort(),
    health: () => json<Health>("health"),
    history: () => json<Result[]>("chat/history"),
    ask: (question: string) => json<Result>("chat/query", { method: "POST", body: JSON.stringify({ question }) }),
    trace: (id: string) => json<Result>(`queries/${encodeURIComponent(id)}/trace`),
    audit: () => json<Audit[]>("audit"),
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
    schema: () => json<Source>("data/schema"),
    stats: () => json<Source>("data/statistics"),
    report: () => json<Report | null>("benchmark/results"),
    run: () => json<Report>("benchmark/run", { method: "POST" }),
    providers: () => json<ProvidersState>("providers"),
    selectProvider: (body: SelectProviderInput, revision: string) =>
      json<GatewayStatus>("providers/select", { method: "POST", headers: { "X-Provider-Revision": revision }, body: JSON.stringify(body) }),
    testProvider: (revision: string) => json<ConnectionTestResult>("providers/test", {
      method: "POST", headers: { "X-Provider-Revision": revision },
    }),
    providerModels: (revision: string) => json<{ models: string[]; provider: string; base_url: string }>("providers/models", {
      headers: { "X-Provider-Revision": revision },
    }),
  }
}

export const Api = createContext<ReturnType<typeof createApi> | null>(null)
export const useApi = () => useContext(Api)!
export function useHistory() {
  return useQuery({ queryKey: ["history"], queryFn: useApi().history })
}
export function useAudit() {
  return useQuery({ queryKey: ["audit"], queryFn: useApi().audit })
}
