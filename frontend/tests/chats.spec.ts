import { expect, test } from "@playwright/test"
import type { Chat } from "../src/api"
import { health, policy, result, source } from "./fixtures"

test("история, закрепление и выбор базы изолированы по чатам", async ({ page }) => {
  const first: Chat = { id: "one", title: "Продажи за месяц", pinned: false, source: null, created: "2031-02-01 10:00:00" }
  const chats = [first]
  const calls: string[] = []
  await page.route("**/api/**", async route => {
    const req = route.request()
    const path = new URL(req.url()).pathname
    const id = req.headers()["x-chat-id"]
    const db = req.headers()["x-database-id"]
    const chat = chats.find(c => c.id === id)
    expect(req.headers().authorization).toBe("Bearer synthetic")
    if (path === "/api/health") return route.fulfill({ json: { ...health, revision: "active-revision", sources: { a: "alpha.sqlite", b: "beta.sqlite" } } })
    if (path === "/api/privacy/policy") return route.fulfill({ json: policy })
    if (path === "/api/chats") {
      if (req.method() === "GET") return route.fulfill({ json: chats })
      const second = { ...first, id: "two", title: "", pinned: false, source: null }
      chats.push(second)
      return route.fulfill({ json: second })
    }
    if (path.startsWith("/api/chats/")) {
      const current = chats.find(c => c.id === path.split("/").pop())!
      expect(req.method()).toBe("PATCH")
      Object.assign(current, req.postDataJSON())
      return route.fulfill({ json: current })
    }
    expect(chat).toBeDefined()
    if (path === "/api/chat/history") return route.fulfill({ json: calls.includes(id) ? [{ ...result, database_id: "a" }] : [] })
    expect(db).toBe(chat!.source)
    if (path === "/api/chat/query") {
      expect(req.headers()["x-provider-revision"]).toBe("active-revision")
      calls.push(id)
      return route.fulfill({ json: { ...result, elapsed: 434, completed_at: "2031-02-01T10:33:00Z",
        llm: { source: "fallback", fallback: true, attempts: 1, validated: 0, failures: 1, network_calls: 1, latency_ms: 12, provider: "ollama", model: "synthetic" } } })
    }
    if (path === "/api/data/schema" || path === "/api/data/statistics") {
      return route.fulfill({ json: { ...source, source: db === "b" ? "beta.sqlite" : "alpha.sqlite" } })
    }
    throw new Error("Неизвестный маршрут")
  })
  const button = (name: string) => page.getByRole("button", { name, exact: true })
  const nav = async () => { if (await button("Открыть меню").isVisible()) await button("Открыть меню").click() }
  await page.goto("/#token=synthetic")
  await page.getByLabel("Новый запрос").fill(result.question)
  await button("Отправить").click()
  await page.locator(".db-option").filter({ hasText: "alpha.sqlite" }).click()
  expect(calls).toHaveLength(0)
  await expect(page.getByLabel("Новый запрос")).toHaveValue(result.question)
  await button("Отправить").click()
  await expect(page.getByText(result.answer)).toBeVisible()
  await expect(page.getByText(/Локальный fallback/)).toBeVisible()
  await expect(page.locator(".answer-tools time")).toHaveAttribute("datetime", "2031-02-01T10:33:00Z")
  const work = page.locator(".thought-line__head")
  await expect(work).toContainText("Работа заняла 7 мин 14 с")
  await work.click()
  await expect(work).toHaveAttribute("aria-expanded", "true")
  await work.click()
  await button("Полезный ответ").click()
  await button("Бесполезный ответ").click()
  await expect(button("Полезный ответ")).toHaveAttribute("aria-pressed", "false")
  await expect(button("Бесполезный ответ")).toHaveAttribute("aria-pressed", "true")
  await button("Ещё действия").click()
  await page.keyboard.press("Escape")
  await expect(button("Ещё действия")).toBeFocused()
  await button("Ещё действия").click()
  await button("Изменить вопрос").click()
  await expect(page.getByLabel("Новый запрос")).toHaveValue(result.question)
  await nav()
  const firstButton = button(first.title)
  await firstButton.focus()
  await button("Закрепить чат").click()
  await expect(page.getByRole("heading", { name: "Закреплённые" })).toBeVisible()
  await page.getByRole("button", { name: /^Новый чат/ }).first().click()
  await expect(page.locator(".bar strong")).toHaveText("Новый чат")
  await expect(page.getByText(result.answer)).toHaveCount(0)
  await page.getByLabel("Новый запрос").fill("Черновик")
  await nav()
  await page.getByRole("navigation", { name: "Список чатов" }).getByRole("button", { name: "Новый чат", exact: true }).focus()
  await button("Информация о чате «Новый чат»").click()
  await expect(page.getByText("База данных не подключена")).toBeVisible()
  await button("Подключить базу").click()
  await page.locator(".db-option").filter({ hasText: "beta.sqlite" }).click()
  await expect(page.getByRole("heading", { name: "beta.sqlite" })).toBeVisible()
  await button("Изменить подключение").click()
  await button("Отключить базу").click()
  await expect(page.getByText("База данных не подключена")).toBeVisible()
  await button("Вернуться в чат").click()
  await expect(page.getByLabel("Новый запрос")).toHaveValue("Черновик")
  await nav()
  await firstButton.focus()
  await button("Информация о чате «Продажи за месяц»").click()
  await expect(page.getByRole("heading", { name: "alpha.sqlite" })).toBeVisible()
  await button("Вернуться в чат").click()
  await expect(page.getByText(result.answer)).toBeVisible()
  expect(calls).toEqual(["one"])
  expect(await page.evaluate(() => [localStorage.length, sessionStorage.length])).toEqual([0, 0])
})
