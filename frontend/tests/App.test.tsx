import { afterEach, expect, it, vi } from "vitest"
import { cleanup, fireEvent, render, screen } from "@testing-library/react"
import { greetingOptions } from "../src/Greeting"
import { App } from "../src/App"
import { health, policy, result } from "./fixtures"

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

it("показывает один сценарный расчёт, вывод и предупреждение без технических меток", async () => {
  vi.stubGlobal("scrollTo", () => {})
  const scenarios = {
    columns: ["Вариант", "Валовая прибыль", "Изменение прибыли"],
    column_units: ["text", "rubles", "rubles"],
    rows: [["База", "5000.00", "—"], ["Сценарий 1", "6000.00", "1000.00"], ["Сценарий 2", "4000.00", "-1000.00"]],
  }
  const reply = {
    ...result, status: "partial", warnings: ["Не все данные подтверждены"],
    answer: "Сценарий 1 (пример): повтор\nСценарий 1 (пример): повтор\nСравнение альтернатив: выгоднее сценарий 1. Разница: 2000.00 ₽.\n{{F9}}\n```json\n{\"x\":true}\n```",
    sections: [{ scenarios }], structured_data: { columns: ["Период", "Выручка"], rows: [["2026-11","10000"]] },
  }
  vi.stubGlobal("fetch", async (path: string) => Response.json(path === "/api/chat/query" ? reply :
    path === "/api/health" ? health : path === "/api/chat/history" ? [] : policy))
  render(<App initialToken="synthetic" />)
  fireEvent.change(await screen.findByRole("textbox"), { target: { value: "Сравни варианты" } })
  fireEvent.click(screen.getByRole("button", { name: "Отправить" }))
  expect(await screen.findByRole("table", { name: "Сценарии" })).toBeTruthy()
  expect(screen.getAllByRole("table")).toHaveLength(1)
  expect(screen.getByText("Не все данные подтверждены")).toBeTruthy()
  expect(screen.getByText(/2\s000,00 ₽/).tagName).toBe("STRONG")
  expect(document.querySelector(".response")?.textContent).not.toMatch(/повтор|\{\{|```|"x"/)
})

it("не запрашивает данные без авторизации, при отказе очищает форму", async () => {
  const fetch = vi.fn(async () => new Response(null, { status: 401 }))
  vi.stubGlobal("fetch", fetch)
  render(<App />)
  expect(fetch).not.toHaveBeenCalled()
  fireEvent.change(screen.getByLabelText("Токен доступа"), { target: { value: "invalid" } })
  fireEvent.click(screen.getByRole("button", { name: "Войти" }))
  expect((await screen.findByRole("alert")).textContent).toContain("Доступ запрещён")
  expect((screen.getByLabelText("Токен доступа") as HTMLInputElement).value).toBe("")
  expect(fetch).toHaveBeenCalledTimes(1)
  expect(fetch).toHaveBeenCalledWith("/api/health", expect.objectContaining({
    cache: "no-store", mode: "same-origin", redirect: "error", headers: { Authorization: "Bearer invalid" },
  }))
})

it("не повторяет POST при ошибке, сохраняет вопрос и предлагает уточнение", async () => {
  const ask = vi.fn()
    .mockResolvedValueOnce(Response.json({ message: "Тестовый отказ" }, { status: 503 }))
    .mockResolvedValueOnce(Response.json({
      ...result, status: "clarify", clarification_required: true,
      llm: { source: "local", attempts: 0, fallback: false, network_calls: 0, latency_ms: 0 },
      structured_data: { columns: [], rows: [] }, answer: "<b>Какие группы?</b>",
    }))
  vi.stubGlobal("fetch", async (path: string) => {
    if (path === "/api/chat/query") return ask()
    return Response.json(path === "/api/health" ? health : path === "/api/chat/history" ? [] : policy)
  })
  render(<App initialToken="synthetic" />)
  const field = await screen.findByRole("textbox") as HTMLTextAreaElement
  const send = screen.getByRole("button", { name: "Отправить" })
  fireEvent.change(field, { target: { value: result.question } })
  fireEvent.click(send)
  expect((await screen.findByRole("alert")).textContent).toContain("Тестовый отказ")
  expect(ask).toHaveBeenCalledTimes(1)
  expect(field.value).toBe(result.question)
  fireEvent.click(send)
  await screen.findByText("<b>Какие группы?</b>")
  expect(screen.getByText(/LLM не требовалась/)).toBeTruthy()
  expect(screen.queryByText(/fallback/)).toBeNull()
  expect(field.value).toBe("")
  fireEvent.click(screen.getByRole("button", { name: "Уточнить вопрос" }))
  expect(field.value).toBe(result.question)
})

it("не обращается за моделями к другому активному провайдеру", async () => {
  vi.stubGlobal("scrollTo", () => {})
  const active = { provider: "mock", model: "mock-v1", base_url: "mock://local", revision: "v1", timeout_secs: 5, retries: 0, temperature_zero: true }
  const registry = ["mock","ollama"].map(id => ({
    id, display_name: id, default_model: id, base_url: id, default_timeout_secs: 5, supports_models_endpoint: true,
  }))
  vi.stubGlobal("fetch", async (path: string) => Response.json(
    path === "/api/providers" ? { active, registry } : path === "/api/health" ? health : path === "/api/chat/history" ? [] : policy
  ))
  render(<App initialToken="synthetic" />)
  const nav = await screen.findByRole("button", { name: "LLM-провайдеры" })
  document.querySelector("dialog")!.close = () => {}
  fireEvent.click(nav)
  fireEvent.change(await screen.findByLabelText("Провайдер / агрегатор"), { target: { value: "ollama" } })
  expect((screen.getByRole("button", { name: "Список" }) as HTMLButtonElement).disabled).toBe(true)
})

it("подбирает фразы по местному времени, дню недели и подключению", () => {
  const monday = new Date(2026, 11, 7, 8)
  const morning = greetingOptions(monday, false)
  expect(morning).toContain("Доброе утро! С чего начнём?")
  expect(morning).toContain("С чего начнём неделю?")
  expect(morning).toContain("С какой базы начнём?")
  const night = greetingOptions(new Date(2026, 11, 31, 23), true)
  expect(night).toContain("Подведём итоги месяца?")
  expect(night).toContain("С чего начнём этой ночью?")
  expect(night).not.toContain("С какой базы начнём?")
  expect(night).not.toContain("Доброе утро! С чего начнём?")
})

it("позволяет загрузить публичный каталог Polza, найти GLM и настроить маршрутизацию", async () => {
  vi.stubGlobal("scrollTo", () => {})
  const active = {
    provider: "mock", model: "mock-v1", base_url: "mock://local", revision: "v1",
    timeout_secs: 5, retries: 0, temperature_zero: true, retention_policy: "local_only",
    compatibility_status: "verified", has_api_key: false, attempts: 0, display_name: "Mock",
  }
  const registry = [
    { id: "mock", display_name: "Mock", default_model: "mock-v1", base_url: "mock://local", default_timeout_secs: 5, max_timeout_secs: 60, supports_models_endpoint: false, supported_models: ["mock-v1"], retention_policy: "local_only", compatibility_status: "verified", privacy_notes: "local", supports_json_schema: true, supports_json_mode: true, supports_tool_calling: false, reasoning_control: "none", supports_usage: false, requires_api_key: false, auth_mode: "none", allowed_hosts: [], allow_http_loopback: false, priority: "P0" },
    { id: "polza", display_name: "Polza.AI", default_model: "google/gemini-3.5-flash-lite", base_url: "https://polza.ai/api/v1", default_timeout_secs: 60, max_timeout_secs: 60, supports_models_endpoint: true, supported_models: ["google/gemini-3.5-flash-lite"], retention_policy: "unknown", compatibility_status: "contract_tested", privacy_notes: "polza", supports_json_schema: true, supports_json_mode: true, supports_tool_calling: true, reasoning_control: "polza_flash_minimal", supports_usage: true, requires_api_key: true, auth_mode: "bearer", allowed_hosts: ["polza.ai"], allow_http_loopback: false, priority: "P1" },
  ]
  const polzaCatalog = [
    {
      id: "google/gemini-3.5-flash-lite", name: "Google: Gemini 3.5 Flash-Lite", curated: false,
      prompt_per_million: "18.96", completion_per_million: "158.02",
      max_tokens: true, max_completion_tokens: false, temperature: true,
      json_schema: "supported", json_object: "supported", reasoning: true, reasoning_efforts: ["minimal"],
      routes: [{ name: "google-ai-studio/flex", prompt_per_million: "18.96", completion_per_million: "158.02", max_tokens: true, max_completion_tokens: false, temperature: true, json_schema: "supported", json_object: "supported", reasoning: true, reasoning_efforts: ["minimal"] }],
    },
    {
      id: "z-ai/glm-5.3-flash", name: "Z.ai: GLM 5.3 Flash", curated: false,
      prompt_per_million: "18.33", completion_per_million: "61.12",
      max_tokens: true, max_completion_tokens: false, temperature: true,
      json_schema: "supported", json_object: "supported", reasoning: true, reasoning_efforts: ["low", "high"],
      routes: [{ name: "z-ai/fp8", prompt_per_million: "18.33", completion_per_million: "61.12", max_tokens: true, max_completion_tokens: false, temperature: true, json_schema: "supported", json_object: "supported", reasoning: true, reasoning_efforts: ["low", "high"] }],
    },
  ]
  vi.stubGlobal("fetch", async (path: string) => {
    if (path === "/api/providers/models?provider_id=polza") {
      return Response.json({ models: polzaCatalog.map(c => c.id), catalog: polzaCatalog, provider: "polza", base_url: "https://polza.ai/api/v1" })
    }
    return Response.json(path === "/api/providers" ? { active, registry, polza_catalog: [] } : path === "/api/health" ? health : path === "/api/chat/history" ? [] : policy)
  })
  render(<App initialToken="synthetic" />)
  const nav = await screen.findByRole("button", { name: "LLM-провайдеры" })
  document.querySelector("dialog")!.close = () => {}
  fireEvent.click(nav)
  fireEvent.change(await screen.findByLabelText("Провайдер / агрегатор"), { target: { value: "polza" } })
  const listBtn = screen.getByRole("button", { name: "Список" }) as HTMLButtonElement
  expect(listBtn.disabled).toBe(false)
  expect(listBtn.className).toContain("whitespace-nowrap")
  fireEvent.click(listBtn)
  const search = await screen.findByLabelText("Поиск модели в каталоге")
  fireEvent.change(search, { target: { value: "glm" } })
  fireEvent.click(await screen.findByRole("button", { name: /Z\.ai: GLM 5\.3 Flash/ }))
  expect((screen.getByLabelText(/Идентификатор модели/) as HTMLInputElement).value).toBe("z-ai/glm-5.3-flash")
})

it("использует явные единицы колонок, скрывает второстепенные столбцы и дедуплицирует предупреждения", async () => {
  vi.stubGlobal("scrollTo", () => {})
  const debtResult = {
    ...result,
    answer: "Ожидаемое погашение: 35000.00 ₽",
    warnings: ["Повторное предупреждение", "Повторное предупреждение"],
    structured_data: {
      columns: ["Клиент", "Начальное сальдо, ₽", "Реализации, ₽", "Оплаты, ₽", "Задолженность, ₽", "Ожидаемое погашение (35%), ₽"],
      column_units: ["text", "rubles", "rubles", "rubles", "rubles", "rubles"],
      detail_columns: [1, 2, 3],
      rows: [["ООО Север", "10000", "90000", "0", "100000", "35000.00"]],
    },
  }
  vi.stubGlobal("fetch", async (path: string) =>
    path === "/api/chat/query"
      ? Response.json(debtResult)
      : Response.json(path === "/api/health" ? health : path === "/api/chat/history" ? [] : policy)
  )
  render(<App initialToken="synthetic" />)
  const field = await screen.findByRole("textbox") as HTMLTextAreaElement
  fireEvent.change(field, { target: { value: "Сценарий погашения 35%" } })
  fireEvent.click(screen.getByRole("button", { name: "Отправить" }))
  expect(await screen.findByText(/35\s*000,00\s*₽/)).toBeTruthy()
  expect(screen.queryByText(/35\s*000,00\s*%/)).toBeNull()
  expect(screen.queryByText("Начальное сальдо, ₽")).toBeNull()
  expect(screen.getAllByText("Повторное предупреждение").length).toBe(1)
  fireEvent.click(screen.getByRole("button", { name: /Показать детали/ }))
  expect(screen.getByText("Начальное сальдо, ₽")).toBeTruthy()
})

it("скрывает таблицу при no_table и транспонирует широкое сравнение двух периодов", async () => {
  vi.stubGlobal("scrollTo", () => {})
  let turn = 0
  vi.stubGlobal("fetch", async (path: string) => {
    if (path === "/api/chat/query") {
      turn++
      if (turn === 1) {
        return Response.json({
          ...result,
          answer: "Риски снижены.",
          structured_data: { columns: ["Период", "Выручка, ₽"], column_units: ["date", "rubles"], no_table: true, rows: [["2026-09", "1000"]] },
        })
      }
      return Response.json({
        ...result,
        answer: "Сравнение двух периодов.",
        structured_data: {
          columns: ["Период", "Выручка, ₽", "Себестоимость, ₽", "Валовая прибыль, ₽", "Маржа, %", "Изменение прибыли, ₽"],
          column_units: ["date", "rubles", "rubles", "rubles", "percent", "rubles"],
          rows: [["2026-08", "1000", "600", "400", "40", "0"], ["2026-09", "2000", "1000", "1000", "50", "600"]],
        },
      })
    }
    return Response.json(path === "/api/health" ? health : path === "/api/chat/history" ? [] : policy)
  })
  render(<App initialToken="synthetic" />)
  const field = await screen.findByRole("textbox") as HTMLTextAreaElement
  fireEvent.change(field, { target: { value: "Финансовые риски без таблицы" } })
  fireEvent.click(screen.getByRole("button", { name: "Отправить" }))
  expect(await screen.findByText("Риски снижены.")).toBeTruthy()
  expect(screen.queryByRole("table")).toBeNull()
  fireEvent.change(field, { target: { value: "Сравнение августа и сентября" } })
  fireEvent.click(screen.getByRole("button", { name: "Отправить" }))
  expect(await screen.findByRole("columnheader", { name: "Показатель" })).toBeTruthy()
  expect(screen.getByRole("button", { name: /Показать полную таблицу/ })).toBeTruthy()
})
