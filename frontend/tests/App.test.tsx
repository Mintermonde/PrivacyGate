import { afterEach, expect, it, vi } from "vitest"
import { cleanup, fireEvent, render, screen } from "@testing-library/react"
import { greetingOptions } from "../src/Greeting"
import { App } from "../src/App"
import { health, policy, result } from "./fixtures"

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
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
