import type { Audit, Health, Policy, Report, Result, Source } from "../src/api"

export const health: Health = { provider: "Симулятор", connected: true, reference_date: "2031-02-01" }
export const policy: Policy = { version: "v-test", description: "Политика стенда", min_group: 5 }
export const result: Result = {
  request_id: "r-1", question: "Сравни тестовые группы", answer: "Группа Б больше", status: "ok",
  structured_data: { columns: ["Группа", "Количество"], rows: [["А", "12"], ["Б", "19"]] },
  warnings: ["Учебный пример"], local_sources: ["SyntheticTable"],
  clarification_required: false, privacy_summary: "Тестовое решение", trace_id: "t-1",
  trace: {
    categories: ["Категория стенда"], intent: "compare_groups", plan: ["Проверить фильтр"],
    operations: ["Сравнить группы"], decision: "Разрешено", audit_ids: ["a-1"], binding: "Локальное связывание",
  },
}
export const audit: Audit[] = ["sent", "failed"].map((delivery_status, i) => ({
  audit_id: `a-${i + 1}`, request_id: `r-${i + 1}`, timestamp: "2031-01-01T10:00:00Z",
  provider: "Симулятор", destination: "mock", delivery_status, payload_sha256: "ab".repeat(32),
  request_body: { test: `synthetic-${i}` },
}))
export const source: Source = {
  connected: true, source: "Учебная база", reference_date: health.reference_date, as_of: "2031-01-31",
  schema_valid: true, tables: [{ name: "SyntheticTable", count: 31 }],
}
export const report: Report = {
  total: 5, passed: 1, failed: 1, blocked: 1, partial: 1, unsupported: 1,
  attempts: 4, leaks: null, audit_completeness: 0.75, elapsed_ms: 420,
  cases: ["passed", "failed", "blocked", "partial", "unsupported"].map((status, i) => ({ id: `test-${i}`, status })),
}
