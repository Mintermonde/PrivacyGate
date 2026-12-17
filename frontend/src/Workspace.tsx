import { Fragment, lazy, Suspense, useLayoutEffect, useRef, useState } from "react"
import { useMutation, useMutationState, useQuery, useQueryClient } from "@tanstack/react-query"
import {
  ArrowUp, Boxes, ChartNoAxesCombined, Database, Paperclip,
  ScanLine, ShieldCheck, Wallet, UsersRound,
} from "lucide-react"
import { useApi, type Chat, type ColumnUnit, type Health, type Result } from "./api"
import { Button, GridTable, Loading, Status } from "./components/ui"
import { AnimatePresence, motion, useReducedMotion } from "motion/react"
import { ModelMenu } from "./ModelMenu"
import { SystemMessage, type Notice } from "./SystemMessage"
import { Backdrop } from "./Backdrop"
import { Greeting } from "./Greeting"
import { AnswerTools } from "./AnswerTools"
import ThoughtLine from "./bits/ThoughtLine"
import type { Preferences } from "./Appearance"

const Chart = lazy(() => import("./Chart"))
const examples = [
  [ChartNoAxesCombined, "Продажи", "Какая выручка за прошлый месяц?"],
  [Wallet, "Задолженность", "Кто из клиентов должен больше всего?"],
  [Boxes, "Остатки", "Покажи остатки товаров на сегодня"],
  [UsersRound, "Клиенты", "Покажи топ клиентов по выручке за прошлый месяц"],
] as const

type Links = { inspect: (id: string) => void; source: (name: string) => void }
type Props = Links & {
  chat: Chat
  prefs: Preferences
  health: Health
  question: string
  notices: Notice[]
  report: (text: string) => void
  dismiss: (id: string) => void
  policy?: string
  edit: (text: string) => void
  databases: () => void
  settings: () => void
}

export function Workspace({ chat, notices, report, dismiss, prefs, health, question, edit, policy, settings, databases, ...links }: Props) {
  const reduce = useReducedMotion()
  const still = reduce || !prefs.motion
  const api = useApi()
  const client = useQueryClient()
  const input = useRef<HTMLTextAreaElement>(null)
  const file = useRef<HTMLInputElement>(null)
  const stream = useRef<HTMLDivElement>(null)
  const legacy = !health.sources
  const key = ["messages", chat.id]
  const history = useQuery({ queryKey: key, queryFn: () => api.messages(chat), enabled: legacy || !!chat.id })
  const results = history.data ?? []
  const pending = useMutationState<string>({
    filters: { mutationKey: ["ask", chat.id], status: "pending" },
    select: mutation => mutation.state.variables as string,
  })[0]
  const ask = useMutation({
    mutationKey: ["ask", chat.id],
    mutationFn: async (text: string) => {
      const start = performance.now()
      const answer = await api.ask(text, chat, health.revision)
      return { ...answer,
        elapsed: answer.elapsed ?? (performance.now() - start) / 1000,
        completed_at: answer.completed_at ?? new Date().toISOString(),
      }
    },
    onSuccess: async result => {
      await client.cancelQueries({ queryKey: key })
      client.setQueryData<Result[]>(key, (old = []) =>
        [{ ...result, database_id: legacy ? undefined : chat.source ?? undefined }, ...old.filter(item => item.request_id !== result.request_id)])
      client.invalidateQueries({ queryKey: ["history"] })
      client.invalidateQueries({ queryKey: ["chats"] })
      client.invalidateQueries({ queryKey: ["audit"] })
      client.invalidateQueries({ queryKey: ["security"] })
      edit("")
    },
    onError: error => {
      report(error.message)
      client.invalidateQueries({ queryKey: ["health"] })
      client.invalidateQueries({ queryKey: ["chats"] })
    },
  })
  const empty = !results.length && !pending && !history.isLoading && !history.isError && !notices.length
  const wasPending = useRef(false)
  useLayoutEffect(() => {
    if (wasPending.current && !pending && document.activeElement === document.body) input.current?.focus()
    wasPending.current = !!pending
  }, [pending])
  useLayoutEffect(() => {
    const node = stream.current
    if (node) node.scrollTop = node.scrollHeight
  }, [results[0]?.request_id, pending, notices.at(-1)?.id, history.error])
  useLayoutEffect(() => {
    if (!input.current) return
    input.current.style.height = "auto"
    input.current.style.height = input.current.scrollHeight + "px"
  }, [question, pending, prefs.font, prefs.size, prefs.spacing])
  function fill(text: string) {
    if (pending) return
    if (ask.isError) ask.reset()
    edit(text)
    input.current?.focus()
  }
  async function attach(attachment: File) {
    try {
      if (attachment.size > 16384) throw new Error()
      const text = new TextDecoder("utf-8", { fatal: true }).decode(await attachment.arrayBuffer())
      const next = [input.current?.value, `⟦Файл⟧${text.replaceAll("⟦", "[")}⟦Конец файла⟧\n`].filter(Boolean).join("\n")
      if (!input.current) return
      if (!text.trim() || text.includes("\0") || next.length > 4096) throw new Error()
      fill(next)
    } catch {
      report("Выберите непустой текстовый файл UTF-8. Весь вопрос должен поместиться в 4096 символов.")
    }
  }
  const database = chat.source && health.sources?.[chat.source]
  const light = prefs.theme === "light"
  const messages = (after?: string) => notices.filter(n => n.after === after)
    .map(n => <SystemMessage text={n.text} key={n.id} dismiss={() => dismiss(n.id)} />)
  const turns: (Result | undefined)[] = [...results].reverse()
  if (pending) turns.push(undefined)
  return <>
    <AnimatePresence>
      {empty && prefs.galaxy && <motion.div key="sky" className="sky" aria-hidden
        initial={{ opacity: 0 }} animate={{ opacity: prefs.brightness / 100 }} exit={{ opacity: 0, transition: { duration: still ? 0 : .55 } }}
        transition={{ duration: still ? 0 : 1.25, ease: "easeOut" }}>
        <Backdrop prefs={prefs} still={still} />
      </motion.div>}
    </AnimatePresence>
    <div className="workspace">
      <AnimatePresence>
        {empty && <motion.div key="intro" className="intro" initial={{ opacity: 0 }}
          animate={{ opacity: 1 }} exit={{ opacity: 0, filter: still ? "none" : "blur(5px)" }}
          transition={{ duration: still ? 0 : .55, ease: "easeOut" }}>
          <div className="greeting">
            <Greeting key={chat.source} connected={!!database} light={light} still={still} />
            {legacy && <p className="mt-2 text-muted">Запросов пока нет</p>}
            <div className="examples">
              {examples.map(([Icon, title, text]) => <button key={title} title={text} onClick={() => fill(text)}>
                <Icon size={16} />{title}
              </button>)}
            </div>
          </div>
        </motion.div>}
      </AnimatePresence>
      <div className="stream" ref={stream}>
        <div className="measure">
          {messages()}
          {turns.map((result, index) => <Fragment key={index}><article>
            <div className="bubble reading">{result?.question ?? pending}</div>
            <ThoughtLine working={!result} label="Анализирую данные" doneLabel={duration(result?.elapsed)}
              glyph={result ? "none" : "sparkle"}
              steps={result ? [
                ...result.trace.operations.map(name => "Операция · " + name),
                ...result.local_sources.map(name => "Источник · " + name),
                result.privacy_summary,
              ].filter(Boolean) : ["Запрос отправлен", "Ожидаю результат анализа"]}
              fontSize={14} color="var(--color-muted)" glyphColor="var(--color-primary)"
              showTimer={!result} elapsed={result?.elapsed}
              shimmer={!still} breathDepth={still ? 0 : .45} settleDuration={still ? 0 : 350} />
            {result && <Answer key={result.request_id} report={report} result={result} {...links} fill={fill}
              origin={result.database_id && result.database_id !== chat.source
                ? health.sources?.[result.database_id] ?? "Предыдущая база" : undefined} />}
          </article>{result && messages(result.request_id)}</Fragment>)}
          {history.isError && <SystemMessage text={history.error.message} retry={history.refetch} />}
        </div>
      </div>
      <div className="dock measure">
        {history.isFetching && !results.length && <Loading />}
        <form className="composer" onSubmit={e => {
          e.preventDefault()
          if (!question.trim() || pending || chat.archived) return
          if (!legacy && (!database || !chat.id)) { databases(); return }
          ask.mutate(question.trim())
        }}>
          <textarea aria-label="Новый запрос" ref={input} rows={1} value={pending ? "" : question} spellCheck={false}
            maxLength={4096} autoComplete="off" disabled={!!pending || chat.archived} onChange={e => fill(e.target.value)}
            placeholder={chat.archived ? "Верните чат из архива, чтобы продолжить" : "Задайте вопрос о данных…"}
            onKeyDown={e => {
              if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing && !e.repeat) {
                e.preventDefault()
                e.currentTarget.form?.requestSubmit()
              }
            }} />
          <div className="controls">
            <input type="file" ref={file} hidden accept=".txt,.md,.csv,.json" onChange={e => {
              const item = e.target.files?.[0]
              if (item) void attach(item)
              e.target.value = ""
            }} />
            <button type="button" className="icon" title="Вставить текст из файла" aria-label="Прикрепить текстовый файл"
              disabled={!!pending} onClick={() => file.current?.click()}><Paperclip /></button>
            {!legacy && <button type="button" className="db" data-linked={!!database} onClick={databases}
              title={database || "Подключить базу данных"} aria-label={database ? "База данных " + database : "Подключить базу данных"}>
              <Database size={18} /><span className="truncate">{database || "База данных"}</span>
            </button>}
            {question.length > 3600 && <small>{4096 - question.length}</small>}
            <ModelMenu report={report} health={health} connect={settings} />
            <button className="send" disabled={chat.archived || !question.trim() || !!pending} title="Отправить · Enter" aria-label="Отправить"><ArrowUp size={21} /></button>
          </div>
        </form>
        {legacy && <div className="text-center text-xs text-muted">
          {policy}
          {results.map(r => <button className="block" key={r.request_id} onClick={() => fill(r.question)}>{r.question}</button>)}
        </div>}
      </div>
    </div>
  </>
}

function duration(seconds?: number) {
  if (seconds == null) return "Действия агента"
  if (seconds < 1) return "Работа заняла меньше секунды"
  const total = Math.round(seconds)
  const minutes = Math.floor(total / 60)
  return "Работа заняла " + [minutes && minutes + " мин", total % 60 && total % 60 + " с"].filter(Boolean).join(" ")
}

// Only render text and a small set of formatting marks. Never fetch model-provided URLs.
function formattedLine(line: string) {
  return line.split(/(\*\*[^*\n]+\*\*|[+−-]?\d[\d  ]*(?:,\d+)?\s*(?:₽|%|п\.п\.))/g).map((part, i) =>
    i % 2 ? <strong key={i}>{part.replaceAll("**", "")}</strong> : part.replaceAll("**", ""))
}

function plain(text: string) {
  return text.replace(/```[\s\S]*?(?:```|$)/g, "Технический блок не отображается.")
    .replace(/^[ \t]*(?:\{.*|\[\s*\{.*|[}\]]\s*,?|"[^"]+"\s*:.*)$/gm, "Некорректный формат ответа.")
    .replace(/\{\{[^}\n]*(?:\}\}|$)/gm, "не подтверждено")
    .replace(/!?\[([^\]]+)\]\([^)]+\)/g, "$1").replace(/[`~]/g, "")
    .replace(/^\s*(?:#{1,6}|>)\s+/gm, "").replace(/__([^_]+)__/g, "$1")
    .replace(/(?<!\*)\*([^*\n]+)\*(?!\*)/g, "$1")
}

function AnswerText({ text }: { text: string }) {
  const blocks = []
  const lines = plain(text).split(/\r?\n/)
  const kind = (line: string) => /^\s*[-*•]\s+/.test(line) ? "ul" : /^\s*\d+[.)]\s+/.test(line) ? "ol" : "p"
  for (let i = 0; i < lines.length;) {
    if (!lines[i].trim()) { i++; continue }
    const heading = /^(Анализ|Гипотезы|Рекомендации|Ограничения данных|Ключевые факты|Риск неплатежа):\s*(.*)$/.exec(lines[i])
    if (heading) {
      blocks.push(<h4 key={`title-${i}`}>{heading[1]}</h4>)
      if (heading[2]) blocks.push(<p key={i}>{formattedLine(heading[2])}</p>)
      i++
      continue
    }
    const start = i
    const Tag = kind(lines[i])
    do { i++ } while (Tag !== "p" && i < lines.length && kind(lines[i]) === Tag)
    const group = lines.slice(start, i)
    blocks.push(Tag === "p"
      ? <p key={start}>{formattedLine(group.join("\n"))}</p>
      : <Tag key={start} start={Tag === "ol" ? parseInt(group[0], 10) : undefined}>
          {group.map((line, j) => <li key={j}>{formattedLine(line.replace(/^\s*(?:[-*•]|\d+[.)])\s+/, ""))}</li>)}
        </Tag>)
  }
  return <div aria-live="polite" className="answer-text reading">{blocks}</div>
}

function decimal(value: string) {
  const [whole, fraction] = value.split(".")
  return whole.replace(/\B(?=(\d{3})+(?!\d))/g, "\u00a0") + (fraction ? `,${fraction}` : "")
}

function readable(text: string) {
  return text.replace(/\b(\d{4})-(\d\d)-(\d\d)\b/g, "$3.$2.$1")
    .replace(/\b(\d{4})-(\d\d)\b/g, "$2.$1")
    .replace(/(?<![\d.])-?\d+\.\d+(?=\s*(?:%|₽|п\.п\.))|(?<![\d.])-?\d+\.\d{2}(?!\d|\.\d)/g, decimal)
    .replace(/(\d)%/g, "$1\u00a0%")
}

function cellValue(title: string, value: string, unit?: ColumnUnit) {
  if (title === "Вариант") return readable(value)
  if (title.startsWith("Изменение") && /^[+-]?\d/.test(value)) {
    const delta = parseFloat(value)
    const good = /себестоим|расход|затрат|задолж|долг/i.test(title) ? delta < 0 : delta > 0
    const currency = unit === "rubles" || title.includes("₽")
    const change = readable(value.replace(/^([+-]?\d+(?:\.\d+)?)/, n => `${delta > 0 && !n.startsWith("+") ? "+" : ""}${decimal(n)}${currency ? " ₽" : ""}`))
    return <strong className={delta === 0 ? "" : good ? "text-mint" : "text-red-300"}>{change}</strong>
  }
  if (unit === "date" || /^(Период|Дата|На конец дня|Изменение)/.test(title)) {
    if (/^\d{4}-\d{2}(-\d{2})?$/.test(value)) return readable(value)
  }
  if (!/^-?\d+(\.\d+)?$/.test(value)) return plain(value)
  if (unit === "rubles") return decimal(value) + "\u00a0₽"
  if (unit === "percent") return decimal(value) + "\u00a0%"
  if (unit === "percent_points") return decimal(value) + "\u00a0п.п."
  if (unit === "count" || unit === "quantity") return decimal(value)
  if (unit === "text") return value
  if (/^(Остаток|Количество|Обращений|Проведено|Потребность|К закупке)/.test(title)) return decimal(value)
  if (!/[₽%]|сальдо|^Реализации$|^Оплаты$|^Переплата$|^Сумма$/i.test(title)) return value
  return decimal(value) + (title.includes("%") ? "\u00a0%" : "\u00a0₽")
}

function Results({grid, label}: {grid:Result["structured_data"];label:string}) {
  const [expanded, setExpanded] = useState(false)
  if (grid.no_table || !grid.columns.length) return null
  const { columns, rows, column_units, detail_columns } = grid
  const hiddenSet = new Set(detail_columns ?? [])
  const visibleIndices = !expanded && hiddenSet.size > 0 && hiddenSet.size < columns.length
    ? columns.map((_, i) => i).filter(i => !hiddenSet.has(i))
    : columns.map((_, i) => i)
  const canTranspose = rows.length === 2 && columns[0] === "Период" && rows[0][0] !== rows[1][0] && !columns.includes("Контрагент") && visibleIndices.length >= 5
  if (!expanded && canTranspose) {
    const tCols = ["Показатель", readable(rows[0][0]), readable(rows[1][0])]
    const changes = visibleIndices.filter(i => columns[i].startsWith("Изменение"))
    if (changes.length) tCols.push("Изменение")
    const tRows = visibleIndices.slice(1).filter(i => !changes.includes(i)).map(idx => {
      const name = columns[idx].split(",")[0].toLowerCase()
      const delta = changes.find(i => columns[i].toLowerCase().includes(name)
        || (name.includes("прибыл") && /прибыл/i.test(columns[i])))
      return [
        columns[idx],
        cellValue(columns[idx], rows[0][idx], column_units?.[idx]),
        cellValue(columns[idx], rows[1][idx], column_units?.[idx]),
        ...(changes.length ? [delta == null ? "—" : cellValue(columns[delta], rows[1][delta], column_units?.[delta])] : []),
      ]
    })
    return <div className="grid min-w-0 gap-2">
      <GridTable columns={tCols} rows={tRows} label={label} />
      <div>
        <Button size="compact" variant="link" onClick={() => setExpanded(true)}>Показать полную таблицу ({columns.length} ст.)</Button>
      </div>
    </div>
  }
  const viewCols = visibleIndices.map(i => readable(columns[i]))
  const viewRows = rows.map(row => visibleIndices.map(i => cellValue(columns[i], row[i], column_units?.[i])))
  const table = <GridTable columns={viewCols} rows={viewRows} label={label} />
  return <div className="grid min-w-0 gap-2">
    {rows.length > 30 ? <details><summary className="cursor-pointer">Все строки: {rows.length}</summary>{table}</details> : table}
    {(hiddenSet.size > 0 || canTranspose) && <div>
      <Button size="compact" variant="link" onClick={() => setExpanded(!expanded)}>
        {expanded ? "Компактный вид" : `Показать детали (${hiddenSet.size})`}
      </Button>
    </div>}
  </div>
}

function ResponseBody({text, grid, scenarios, label}: {text:string;grid:Result["structured_data"];scenarios?:Result["structured_data"];label:string}) {
  const scenario = !grid.no_table && scenarios?.rows.length ? scenarios : undefined
  const lines = [...new Set(text.split(/\r?\n/).map(s => s.trim()).filter(Boolean))]
  const lead = lines.filter(s => /^(Сравнение альтернатив:|Эффективнее |Эффективность |Рост выручки может)/.test(s))
  const methods: string[] = []
  const body = lines.filter(s => {
    if (lead.includes(s)) return false
    if (scenario && /^Сценарий \d+ \(/.test(s)) return false
    if (!grid.no_table && grid.rows.length === 1 && grid.columns.some((col, i) =>
      s === `${col.split(/ [(,]/)[0]}: ${grid.rows[0][i]} ₽`)) return false
    if (!grid.no_table && grid.rows.length && (/^Период: .*; /.test(s) || /: (рост|снижение|без изменения), с .*Изменение:/.test(s))) return false
    if (/^(Критерий |По дате проведённых|По строкам связанных|Валовая прибыль \/|Сумма реализаций \/)/.test(s)) {
      methods.push(s)
      return false
    }
    return true
  })
  if (scenario?.rows.length === 2 && !lead.length) lead.push(`Прогнозная валовая прибыль: ${scenario.rows[1][1]} ₽.`)
  if (!lead.length && !body.length && grid.rows.length === 1 && grid.columns[0] === "Период") {
    const i = grid.columns.includes("Контрагент") ? 2 : 1
    if (grid.columns[i]) {
      const value = cellValue(grid.columns[i], grid.rows[0][i], grid.column_units?.[i])
      if (typeof value === "string") lead.push(`${grid.columns[i].split(",")[0]} за ${grid.rows[0][0]}: ${value}.`)
    }
  }
  return <>
    {lead.length > 0 && <AnswerText text={readable(lead.join("\n"))} />}
    {body.length > 0 && <AnswerText text={readable(body.join("\n"))} />}
    <Results grid={scenario ?? grid} label={scenario ? "Сценарии" : label} />
    {methods.length > 0 && <details><summary>Методика расчёта</summary><AnswerText text={readable(methods.join("\n"))} /></details>}
  </>
}

function Answer({ report, result, inspect, source, fill, origin }: Links & { report: (text: string) => void; origin?: string; result: Result; fill: (text: string) => void }) {
  const [details, setDetails] = useState(!result.database_id)
  const { columns, rows } = result.structured_data
  const chart = columns.length === 2 && rows.length > 1 && rows.length <= 20 &&
    rows.every(row => /^-?\d+([.,]\d+)?$/.test(row[1]) && Number.isFinite(Number(row[1].replace(",", "."))))
  if (result.status === "unsupported") {
    return <SystemMessage text={plain([result.answer, ...result.warnings].filter(Boolean).join("\n")) || "Запрос не выполнен."} />
  }
  return <div className="response">
      {(origin || result.status !== "ok") && <div className="row">
        {origin && <span className="row text-xs text-muted"><Database size={14} />{origin}</span>}
        {result.status !== "ok" && <Status value={result.status} />}
      </div>}
      {Array.from(new Set(result.warnings)).map((w, index) => <SystemMessage key={index} text={plain(w)} />)}
      {result.sections && result.sections.length > 1 ? result.sections.map(({title,summary,grid,scenarios},i) =>
        <section key={i} className="grid min-w-0 gap-3">
          <h3 className="font-semibold">{title}</h3>
          <ResponseBody text={summary} grid={grid} scenarios={scenarios} label={title} />
        </section>) : <ResponseBody text={result.answer} grid={result.structured_data} scenarios={result.sections?.[0]?.scenarios} label="Результаты" />}
      {(result.clarification_required || result.status === "clarify") &&
        <Button variant="outline" onClick={() => fill(result.question)}>Уточнить вопрос</Button>}
      {chart && <Suspense fallback={<Loading />}><Chart title={columns[1]} rows={rows} /></Suspense>}
      <details open={details} onToggle={e => setDetails(e.currentTarget.open)}>
      <summary>Источники и диагностика</summary>
      {result.local_sources.length > 0 && <div className="row flex-wrap">
        <span className="text-muted">Источники:</span>
        {result.local_sources.map((name, i) => <Button key={i} disabled={!!origin} size="compact" variant="link" onClick={() => source(name)}><Database />{name}</Button>)}
      </div>}
      {result.llm && (
            <p className="text-xs">
              <strong>{result.llm.source === "local" ? (result.llm.attempts ? "Локальное уточнение" : "Локальный ответ · LLM не требовалась")
                : result.llm.fallback ? "Локальный fallback · ответ LLM не принят"
                : result.llm.source === "model" ? (result.llm.plan_valid && result.llm.answer_valid ? "Cloud LLM · планирование и синтез по плейсхолдерам" : result.trace?.validation === "VALIDATED" ? "Локальный расчёт · модель предложила способ проверки" : "Локальный расчёт · структура LLM · утверждения проверены")
                : result.llm.source === "mock" ? "Симулятор · без LLM" : "Источник не зафиксирован"}</strong>
              {result.llm.attempts > 0 && ` · ${result.llm.provider} (${result.llm.model}) · задержка ${result.llm.latency_ms} мс · проверено ${result.llm.validated}/${result.llm.attempts} · ошибок ${result.llm.failures}`}
              {result.llm.total_tokens > 0 && ` · токены: ${result.llm.prompt_tokens} вх / ${result.llm.completion_tokens} вых`}
              {` · сетевых запросов: ${result.llm.network_calls}`}
              {result.trace?.coverage && ` · полнота: ${result.trace.coverage}`}
            </p>
          )}
      {details && <div className="answer-details text-[13px] text-muted">
          <p className="row"><ShieldCheck size={18} />{result.privacy_summary}</p>
        <Button variant="link" onClick={() => inspect(result.request_id)}><ScanLine />Открыть инспектор</Button>
      </div>}
      </details>
      <AnswerTools result={result} inspect={inspect} fill={fill} report={report}
        details={details} toggle={() => setDetails(!details)} />
    </div>
}
