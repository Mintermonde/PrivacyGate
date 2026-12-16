import { expect, test } from "@playwright/test"
import { health, policy } from "./fixtures"

test("автовход, выбор нейросети, оформление, архив и удаление", async ({ page }) => {
  const mock = { provider: "mock", model: "mock-v1", display_name: "Симулятор", revision: "a", base_url: "mock://local" }
  const local = { provider: "ollama", model: "local-test", display_name: "Ollama", revision: "b", base_url: "http://127.0.0.1:11434" }
  let active = mock
  let launches = 0
  let closes = 0
  const chats = ["Первый чат", "Второй чат"].map((title, i) => ({
    title, id: String(i), pinned: false, archived: false, source: null, created: "2030-01-01 10:00:00",
  }))
  await page.route("**/*", async r => {
    const req = r.request()
    const path = new URL(req.url()).pathname
    if (path === "/desktop/open") {
      launches++
      expect(req.headers()["x-privacygate-launch"]).toBe("synthetic")
      return r.fulfill({ body: "test-tab" })
    }
    if (path === "/desktop/close") {
      closes++
      return r.fulfill({ status: 204 })
    }
    if (!path.startsWith("/api/")) return r.continue()
    expect(req.headers()["x-privacygate-tab"]).toBe("test-tab")
    expect(req.headers().authorization).toBeUndefined()
    if (path === "/api/health") return r.fulfill({ json: { ...health, ...active, sources: {} } })
    if (path === "/api/providers") return r.fulfill({ json: { active, connected: [active === mock ? local : mock], registry: [] } })
    if (path === "/api/providers/activate") {
      expect(req.headers()["x-provider-revision"]).toBe("a")
      expect(req.postDataJSON()).toEqual({ revision: "b" })
      active = local
      return r.fulfill({ json: active })
    }
    if (path === "/api/chat/history") return r.fulfill({ json: [] })
    if (path === "/api/privacy/policy") return r.fulfill({ json: policy })
    if (path === "/api/chats") return r.fulfill({ json: chats })
    if (path === "/api/chats/1") {
      if (req.method() === "DELETE") {
        chats.pop()
        return r.fulfill({ status: 204 })
      }
      Object.assign(chats[1], req.postDataJSON())
      return r.fulfill({ json: chats[1] })
    }
    throw new Error("Неизвестный маршрут")
  })
  const button = (name: string) => page.getByRole("button", { name, exact: true })
  const menu = async () => { if (await button("Открыть меню").isVisible()) await button("Открыть меню").click() }
  await page.goto("/#launch=synthetic")
  await expect(page.locator(".shell")).toHaveCSS("background-color", "rgb(0, 0, 0)")
  const sky = page.locator(".galaxy-canvas")
  const viewport = page.viewportSize()!
  await expect(sky).toBeVisible()
  expect(await sky.boundingBox()).toEqual({ x: 0, y: 0, ...viewport })
  await expect(sky).toHaveAttribute("width", String(viewport.width * 2))
  await expect(sky).toHaveAttribute("height", String(viewport.height * 2))
  await button("Выбрать нейросеть").click()
  expect(new URL(page.url()).hash).toBe("")
  await page.getByRole("button", { name: /local-test/ }).click()
  await expect(button("Выбрать нейросеть")).toHaveText("local-test")
  await expect(page.getByLabel("Новый запрос")).toBeVisible()
  await menu()
  await button("Настройки").click()
  await page.getByLabel("Поиск по настройкам").fill("шрифт")
  await expect(button("Инспектор")).toHaveCount(0)
  await button("Оформление").click()
  await expect(button("Инспектор")).toBeVisible()
  await expect(page.getByRole("group", { name: "Тема" }).getByRole("button")).toHaveCount(2)
  await expect(button("Чёрная")).toHaveAttribute("aria-pressed", "true")
  await page.getByLabel("Повышенная чёткость звёзд").uncheck()
  await button("Вернуться в чат").click()
  await expect(sky).toHaveAttribute("width", String(viewport.width))
  await menu()
  await button("Настройки").click()
  await button("Светлая").click()
  await button("Вернуться в чат").click()
  const neurons = page.locator(".daylight canvas")
  await expect(neurons).toBeVisible()
  if (await page.evaluate(() => matchMedia("(any-hover: hover)").matches)) {
    const ink = page.locator(".welcome .shiny-text > .ink")
    const box = (await ink.boundingBox())!
    const cipher = page.locator(".welcome .cipher")
    const opacity = () => cipher.evaluate(node => Number(getComputedStyle(node).opacity))
    await page.mouse.move(box.x + 1, box.y - 6)
    expect(await opacity()).toBe(0)
    await page.mouse.move(box.x + 1, box.y + 1)
    expect(await opacity()).toBe(0)
    await page.mouse.move(box.x + 1, box.y + box.height * .55)
    await page.mouse.move(box.x + 50, box.y + box.height * .55, { steps: 30 })
    await expect.poll(opacity).toBeGreaterThan(0)
    expect(await ink.boundingBox()).toEqual(box)
    await expect(page.locator(".welcome")).toHaveCSS("opacity", "1")
    await page.mouse.move(2, 2)
    await expect.poll(opacity).toBe(0)
  }
  const composer = page.getByLabel("Новый запрос")
  await composer.fill("Проверка смены темы")
  await button("Включить чёрную тему").click()
  await expect(sky).toBeVisible()
  await button("Включить светлую тему").click()
  await expect(neurons).toBeVisible()
  await expect(composer).toHaveValue("Проверка смены темы")
  await composer.clear()
  const strength = () => neurons.evaluate((canvas: HTMLCanvasElement) => {
    const gl = canvas.getContext("webgl2")!
    const program = gl.getParameter(gl.CURRENT_PROGRAM)
    return gl.getUniform(program, gl.getUniformLocation(program, "u_strength")!)
  })
  await page.mouse.move(viewport.width / 2, viewport.height / 3)
  await expect.poll(strength).toBeGreaterThan(.8)
  await page.evaluate(() => document.documentElement.dispatchEvent(new PointerEvent("pointerleave")))
  await expect.poll(strength).toBe(0)
  await menu()
  await button("Настройки").click()
  await page.getByLabel("Плавные переходы и анимации").uncheck()
  await page.reload()
  await expect(page.locator(".shell")).toHaveAttribute("data-theme", "light")
  await expect(page.locator(".shell")).toHaveAttribute("data-motion", "false")
  await expect(page.locator(".daylight[data-paused=true] canvas")).toBeVisible()
  await expect(sky).toHaveCount(0)
  await expect(page.locator(".welcome .cipher")).toHaveCount(0)
  expect(launches).toBe(1)
  await menu()
  const row = button("Второй чат")
  const box = (await row.boundingBox())!
  await page.mouse.move(box.x + 168, box.y + 21)
  await page.mouse.down()
  await page.mouse.move(box.x + 30, box.y + 21, { steps: 12 })
  await page.mouse.up()
  await button("В архив").click()
  await expect(row).toHaveCount(0)
  await page.getByRole("button", { name: /^Архив/ }).click()
  await row.focus()
  await button("Ещё действия «Второй чат»").click()
  await button("Вернуть").click()
  await expect(page.locator(".bar strong")).toHaveText("Второй чат")
  await menu()
  await row.focus()
  await button("Ещё действия «Второй чат»").click()
  await button("Удалить").click()
  await button("Отмена").click()
  expect(chats).toHaveLength(2)
  await row.focus()
  await button("Ещё действия «Второй чат»").click()
  await button("Удалить").click()
  await button("Удалить чат").click()
  await expect(page.locator(".bar strong")).toHaveText("Первый чат")
  expect(chats).toHaveLength(1)
  await menu()
  await button("Выйти").click()
  await expect(page.getByLabel("Токен доступа")).toBeVisible()
  await expect.poll(() => closes).toBe(1)
})
