import { afterEach, expect, it, vi } from "vitest"
import { cleanup, fireEvent, render, screen } from "@testing-library/react"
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
  expect(field.value).toBe("")
  fireEvent.click(screen.getByRole("button", { name: "Уточнить вопрос" }))
  expect(field.value).toBe(result.question)
})
