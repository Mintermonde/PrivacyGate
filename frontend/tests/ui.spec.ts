import { expect, test, type Page } from "@playwright/test"
import { readFile } from "node:fs/promises"
import { audit, health, policy, report, result, source } from "./fixtures"

const jsonl = audit.map(item => JSON.stringify(item)).join("\n") + "\n"

async function mock(page: Page) {
  const requests: string[] = []
  const history: typeof result[] = []
  let latest: typeof report | null = null
  await page.route("**/*", async route => {
    const request = route.request()
    const { origin, pathname } = new URL(request.url())
    expect(origin).toBe("http://127.0.0.1:4179")
    if (!pathname.startsWith("/api/")) return route.continue()
    const key = `${request.method()} ${pathname}`
    requests.push(key)
    if (request.headers().authorization !== "Bearer synthetic") return route.fulfill({ status: 401 })
    switch (key) {
      case "GET /api/health": return route.fulfill({ json: health })
      case "GET /api/chat/history": return route.fulfill({ json: history })
      case "GET /api/privacy/policy": return route.fulfill({ json: policy })
      case "POST /api/chat/query":
        expect(request.postDataJSON()).toEqual({ question: result.question })
        history.unshift(result)
        return route.fulfill({ json: result })
      case "GET /api/queries/r-1/trace": return route.fulfill({ json: result })
      case "GET /api/audit": return route.fulfill({ json: audit })
      case "GET /api/audit/security": return route.fulfill({ json: [
        { request_id: "blocked-test", timestamp: "2030-01-01", reason: "Запрещена передача данных", network_calls: 0 },
      ] })
      case "GET /api/audit/export": return route.fulfill({ body: jsonl, contentType: "application/x-ndjson" })
      case "GET /api/data/schema":
      case "GET /api/data/statistics": return route.fulfill({ json: source })
      case "GET /api/benchmark/results": return route.fulfill({ body: JSON.stringify(latest), contentType: "application/json" })
      case "POST /api/benchmark/run":
        expect(request.postData()).toBeNull()
        latest = report
        return route.fulfill({ json: report })
      default: throw new Error("Unmocked API path")
    }
  })
  return requests
}

async function fits(page: Page) {
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
}

function button(page: Page, name: string) {
  return page.getByRole("button", { name, exact: true })
}

async function navigate(page: Page, name: string) {
  const toggle = button(page, "Открыть меню")
  if (await toggle.isVisible()) await toggle.click()
  await button(page, name).click()
}

test("вход, ответ, источники, инспектор, журнал и выгрузка", async ({ page }) => {
  const calls = await mock(page)
  await page.goto("/")
  await fits(page)
  expect(calls).toHaveLength(0)
  await page.getByText("Где взять токен?").click()
  await expect(page.getByText("PrivacyGate.cmd", { exact: true })).toBeVisible()
  await page.getByText("Где взять токен?").click()
  await button(page, "Включить светлую тему").click()
  await expect(page.locator(".login")).toHaveAttribute("data-theme", "light")
  await button(page, "Включить чёрную тему").click()
  const token = page.getByLabel("Токен доступа")
  await token.fill("synthetic")
  await button(page, "Показать токен").click()
  await expect(token).toHaveAttribute("type", "text")
  await button(page, "Войти").click()
  await expect(page.getByText(policy.description)).toBeVisible()
  await expect(page.getByText("Запросов пока нет")).toBeVisible()
  await fits(page)
  await page.getByRole("button", { name: /Продажи/ }).click()
  const question = page.getByRole("textbox", { name: "Новый запрос" })
  await expect(question).not.toHaveValue("")
  await question.fill(result.question)
  await question.press("Control+Enter")
  await expect(page.getByText(result.answer)).toBeVisible()
  await expect(page.getByRole("cell", { name: "19" })).toBeVisible()
  await expect(page.getByRole("img", { name: "Количество" })).toBeVisible()
  await expect(page.getByText("Учебный пример")).toBeVisible()
  await fits(page)
  await button(page, "SyntheticTable").click()
  await expect(page.getByText("Пройдена")).toBeVisible()
  await expect(page.getByText("Подключена", { exact: true })).toBeVisible()
  await expect(page.getByText("31", { exact: true })).toBeVisible()
  await expect(page.getByText("Источник ответа: SyntheticTable")).toBeVisible()
  await page.getByLabel("Поиск таблицы").fill("missing")
  await expect(page.getByText("Нет таблиц")).toBeVisible()
  await fits(page)
  await navigate(page, "Рабочая область")
  await page.getByRole("button", { name: /Сравни тестовые группы/ }).click()
  await button(page, "Открыть инспектор").click()
  for (const text of [result.question, ...result.trace.categories, result.trace.intent, ...result.trace.plan,
    ...result.trace.operations, result.trace.decision, result.trace.binding, "a-1"]) {
    await expect(page.getByText(text, { exact: true }).first()).toBeVisible()
  }
  await page.getByText("Тело запроса · JSON").click()
  await expect(page.locator("pre")).toContainText("synthetic-0")
  await fits(page)
  await button(page, "Перейти в журнал").click()
  await expect(page.getByLabel("Поиск по журналу")).toHaveValue("r-1")
  await expect(page.getByText("Отправлено")).toBeVisible()
  await page.getByLabel("Поиск по журналу").fill("unknown")
  await expect(page.getByText("Нет совпадений")).toBeVisible()
  await page.getByLabel("Поиск по журналу").clear()
  await expect(page.getByText("Локальная блокировка")).toBeVisible()
  await expect(page.getByText(/Модель не вызывалась. Сетевых запросов: 0/)).toBeVisible()
  await page.getByLabel("Статус отправки").selectOption("failed")
  await expect(page.getByText("a-2", { exact: true })).toBeVisible()
  await expect(page.getByText("a-1", { exact: true })).toHaveCount(0)
  await page.getByText("Тело запроса · JSON").click()
  await expect(page.locator("pre")).toContainText("synthetic-1")
  await fits(page)
  const download = page.waitForEvent("download")
  await button(page, "Экспорт JSONL").click()
  const file = await download
  expect(file.suggestedFilename()).toMatch(/\.jsonl$/)
  expect(await readFile(await file.path(), "utf8")).toEqual(jsonl)
  await page.getByLabel("Статус отправки").selectOption("sent")
  await button(page, "Открыть в инспекторе").click()
  await expect(page.getByText(result.trace.intent)).toBeVisible()
  await navigate(page, "Журнал аудита")
  await expect(page.getByLabel("Поиск по журналу")).toHaveValue("")
  await navigate(page, "Выйти")
  await expect(token).toHaveValue("")
  await expect(page.getByText(result.answer)).toHaveCount(0)
  expect(calls).toContain("GET /api/data/statistics")
})

test("одноразовый фрагмент, отчёт, перезагрузка без токена", async ({ page }) => {
  await mock(page)
  await page.goto("/#token=synthetic")
  await expect(page.getByText("Запросов пока нет")).toBeVisible()
  expect(new URL(page.url()).hash).toBe("")
  expect(await page.evaluate(() => [localStorage.length, sessionStorage.length])).toEqual([0, 0])
  await navigate(page, "Тестирование")
  await expect(page.getByText(/Отчёта пока нет/)).toBeVisible()
  await button(page, "Запустить тесты").click()
  await expect(page.getByText("Нет данных")).toBeVisible()
  await expect(page.getByText(/75\s*%/)).toBeVisible()
  await expect(page.getByText("420 мс")).toBeVisible()
  await expect(page.getByRole("row")).toHaveCount(6)
  await fits(page)
  await button(page, "Обновить данные").click()
  await expect(page.getByText("test-4")).toBeVisible()
  await page.reload()
  await expect(page.getByLabel("Токен доступа")).toHaveValue("")
})

test("переход темы меняет цвета по кадрам без снимка страницы", async ({ page }) => {
  await mock(page)
  await page.addInitScript(() => Object.defineProperty(document, "startViewTransition", { value: undefined }))
  await page.goto("/")
  const login = page.locator(".login")
  await expect(login).toBeVisible()
  for (const theme of ["light", "black"]) {
    const colors = await login.evaluate(async element => {
      const samples = new Set([getComputedStyle(element).backgroundColor])
      element.querySelector<HTMLButtonElement>(".access-theme")!.click()
      const start = performance.now()
      while (performance.now() - start < 600) {
        await new Promise(requestAnimationFrame)
        samples.add(getComputedStyle(element).backgroundColor)
      }
      return samples.size
    })
    expect(colors).toBeGreaterThan(2)
    await expect(login).toHaveAttribute("data-theme", theme)
  }
  await page.emulateMedia({ reducedMotion: "reduce" })
  await button(page, "Включить светлую тему").click()
  await expect(login).toHaveCSS("background-color", "rgb(247, 248, 251)")
  await expect(page.locator("[data-theme-change]")).toHaveCount(0)
})
