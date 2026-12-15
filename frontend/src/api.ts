import { createContext, useContext } from "react"
import { useQuery } from "@tanstack/react-query"

// Контракт v1: docs/API_CONTRACT.md
export type Health = { provider: string; connected: boolean; reference_date: string }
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
  request_body: object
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
