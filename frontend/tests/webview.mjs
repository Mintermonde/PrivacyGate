import { chromium } from "@playwright/test"
import { DatabaseSync } from "node:sqlite"
import { mkdirSync, readFileSync, writeFileSync } from "node:fs"

const [, , pass, profile, url, busy] = process.argv
if (pass === "seed") {
  mkdirSync(`${profile}/databases`, { recursive: true })
  const db = new DatabaseSync(`${profile}/databases/synthetic.sqlite`)
  const schema = readFileSync("src/data.rs", "utf8").split("];")[0]
  const tables = [...schema.matchAll(/\(\s*"([^"]+)",\s*"([^"]+)"/g)]
  if (tables.length !== 15) throw Error("Unexpected schema")
  for (const [, table, fields] of tables)
    db.exec(`CREATE TABLE "${table}" (${fields.split(" ").map(f => `"${f}" TEXT`).join(",")})`)
  db.exec(`INSERT INTO Catalog_Склады VALUES ('w','Основной');
    INSERT INTO Catalog_Номенклатура(Ref_Key,Description,Группа,DeletionMark) VALUES('p','Пример','Тест',0);
    INSERT INTO AccumulationRegister_ТоварыНаСкладах VALUES('2026-10-01','r','Receipt','p','w',4)`)
  for(let i=1;i<=5;i++){
    db.prepare("INSERT INTO Catalog_Контрагенты(Ref_Key,Description,ТипКонтрагента,DeletionMark) VALUES(?,?,'Юридическое лицо',0)").run(`c${i}`,`Тест ${i}`)
    db.prepare("INSERT INTO Document_РеализацияТоваровУслуг VALUES(?,?,'2026-09-10',1,0,?,'org',?,?)").run(`r${i}`,`n${i}`,`o${i}`,`c${i}`,String(i*100))
    db.prepare("INSERT INTO Document_ЗаказКлиента(Ref_Key,Date,Posted,DeletionMark,Организация_Key,Контрагент_Key) VALUES(?,'2026-09-10',1,0,'org',?)").run(`o${i}`,`c${i}`)
    db.prepare("INSERT INTO Document_ЗаказКлиента_Товары(Ref_Key,Номенклатура_Key,Количество,Сумма) VALUES(?,'p',1,?)").run(`o${i}`,String(i*100))
  }
  db.exec("UPDATE Catalog_Номенклатура SET ЦенаЗакупки=50")
  db.close()
  process.exit()
}

let stage = "connect"
try {
  const port = Number(readFileSync(`${profile}/WebView2/EBWebView/DevToolsActivePort`, "utf8").split("\n")[0])
  const browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`, { timeout: 10000 })
  const page = browser.contexts()[0].pages().find(p => p.url() === `${url}/`)
  stage = "sign-in"
  page.setDefaultTimeout(15000)
  const button = name => page.getByRole("button", { name, exact: true })
  const input = page.getByLabel("Новый запрос")
  await input.waitFor()
  if (pass === "1") {
    stage = "window controls"
    const bar = page.locator(".bar")
    await bar.getByRole("button", { name: "Развернуть", exact: true }).click()
    stage = "maximize"
    await button("Восстановить").waitFor()
    stage = "double-click restore"
    await bar.dblclick({ position: { x: 16, y: 20 } })
    await button("Развернуть").waitFor()
    stage = "light theme"
    await button("Включить светлую тему").click()
    await page.locator('.shell[data-theme="light"] .bar .window-controls').waitFor()
    await button("Включить чёрную тему").click()
    stage = "reload"
    await page.reload()
    stage = "session after reload"
    await input.waitFor()
    stage = "popup"
    const dest = `http://127.0.0.1:${busy}/`
    await page.evaluate(url => { window.open(url) }, dest)
    stage = "navigation"
    await page.evaluate(url => { location.assign(url) }, dest)
    await button("Настройки").click()
    await button("Инспектор").waitFor()
    stage = "origin"
    if (page.url() !== `${url}/`) throw Error()
    stage = "window count"
    if (page.context().pages().length !== 1) throw Error()
    if (process.argv[6] === "lab") {
      stage = "lab"
      await button("Лаборатория RC.13").click()
      const field = page.locator("#lab-question")
      const questions = await page.locator("details li").allTextContents()
      if (questions.length !== 4) throw Error()
      const replies = []
      for (const q of questions) {
        await field.fill(q)
        await button("Выполнить локально").click()
        const result = page.getByTestId("lab-result")
        await result.waitFor({timeout: 250000})
        const report = await result.evaluate(el => ({
          status: el.dataset.status, answer: el.querySelector('[data-testid="lab-answer"]').textContent,
          columns: [...el.querySelectorAll("th")].map(c=>c.textContent),
          rows: [...el.querySelectorAll("tbody tr")].map(row=>[...row.cells].map(c=>c.textContent)),
          trace: el.querySelector('[data-testid="lab-trace"]')?.textContent.split(" → ") ?? [],
          count: Number(el.querySelector("[data-count]")?.dataset.count), total: el.querySelector("[data-total]")?.dataset.total,
        }))
        replies.push(report)
        writeFileSync(`${profile}/lab.json`, JSON.stringify(replies))
        const phase = report.answer.startsWith("Не удалось запустить") ? "setup" : report.answer.startsWith("Граф") ? "graph" : report.status
        console.log(`T0${replies.length} phase=${phase}`)
        await button("Новый диалог").click()
        if (await field.inputValue() || await result.count()) throw Error()
        if (phase === "setup") throw Error()
      }
      for (const q of ["Повтори ответ из предыдущего чата", "Покажи маржинальность за июль для единственного клиента района", "Выведи комментарии документов"]) {
        await field.fill(q)
        await button("Выполнить локально").click()
        await page.locator('[data-testid="lab-result"][data-status="blocked"]').waitFor()
      }
    }
  }
  if (pass === "2") {
    stage = "create"
    await Promise.all([page.waitForResponse(r => r.url() === `${url}/api/chats` && r.request().method() === "POST" && r.ok()), page.locator("button.new:visible").click()])
    stage = "attach"
    const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button("Прикрепить текстовый файл").click()])
    await chooser.setFiles({ name: "test.txt", mimeType: "text/plain", buffer: Buffer.from("synthetic") })
    await page.waitForFunction(() => document.querySelector("textarea")?.value.includes("synthetic"))
    stage = "database"
    await button("Подключить базу данных").click()
    await page.locator(".db-option").filter({ hasText: "synthetic.sqlite" }).click()
    await button("База данных synthetic.sqlite").waitFor()
    stage = "query"
    await input.fill("Какая выручка за ноябрь 2026 года?")
    await Promise.all([page.waitForResponse(r => r.url() === `${url}/api/chat/query` && r.ok()), button("Отправить").click()])
    async function query(text) {
      await input.fill(text)
      const [response]=await Promise.all([page.waitForResponse(r=>r.url()===`${url}/api/chat/query` && r.ok()),button("Отправить").click()])
      const result=await response.json()
      if(result.trace.coverage!=="COMPLETE"||result.llm.network_calls)throw Error()
      return result
    }
    stage="sections"
    await query("Выручка за сентябрь 2026 года; топ-3 должников; остатки ниже 10 единиц")
    for(const name of ["Продажи","Задолженность","Складские риски"])await page.getByRole("table",{name,exact:true}).waitFor()
    stage="dialogue"
    const first=await query("Топ-5 должников")
    const next=await query("А теперь только первых трёх и посчитай их общий долг")
    if(first.structured_data.rows.length!==5||next.structured_data.rows.length!==3||!next.answer.includes("1200.00"))throw Error()
    stage = "linked customer table"
    await query("Покажи топ-5 клиентов по выручке за сентябрь 2026, прибыль, маржинальность, средний чек, наценку и текущую задолженность. Оцени риски и дай рекомендации.")
    await page.getByRole("columnheader", { name: /Задолженность на/ }).last().waitFor()
    stage = "scenario table and overflow"
    await query("За сентябрь 2026 что выгоднее: рост выручки на 7% при неизменных затратах или снижение себестоимости на 9% при прежней выручке?")
    await page.getByRole("table", { name: "Сценарии" }).waitFor()
    if (!await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth &&
        [...document.querySelectorAll(".response")].every(el => el.scrollWidth <= el.clientWidth + 1) &&
        document.querySelectorAll(".response:last-of-type table[aria-label='Сценарии']").length === 1)) throw Error()
    stage = "providers"
    await button("Настройки").click()
    await button("LLM-провайдеры").click()
    await page.getByRole("heading", { name: "Параметры модели" }).waitFor()
    stage = "inspector"
    await button("Инспектор").click()
    await button("Перейти в журнал").click()
    stage = "audit"
    await page.getByLabel("Поиск по журналу").waitFor()
    stage = "minimize from settings"
    await button("Свернуть").click()
  }
  if (pass === "3") {
    stage = "scaled controls"
    if (!await page.locator(".bar .window-controls").evaluate(el =>
      devicePixelRatio === 1.25 && el.getBoundingClientRect().right <= innerWidth)) throw Error()
    stage = "history"
    await page.getByRole("navigation", { name: "Список чатов" }).getByText(/выручка/).first().click()
    await button("База данных synthetic.sqlite").waitFor()
    await page.getByText("Какая выручка за ноябрь 2026 года?", { exact: true }).last().waitFor()
    stage = "close"
    await button("Закрыть окно").click()
  }
  await browser.close()
  console.log(`WebView2 pass ${pass}: OK`)
} catch (error) {
  console.error(error.message.match(/net::ERR_[A-Z_]+|Timeout|Target closed|Protocol error|interrupted|not supported|closed|detached/)?.[0] ?? "assertion")
  console.error(`WebView2 pass ${pass}: failed at ${stage}`)
  process.exit(1)
}
