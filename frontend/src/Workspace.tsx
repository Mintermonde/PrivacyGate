import { lazy, Suspense, useRef, useState } from "react"
import { useIsMutating, useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import {
  ArrowUpRight, Boxes, ChartNoAxesCombined, Database, History, ListChecks, LockKeyhole,
  MessageSquareText, ScanLine, Send, ShieldCheck, Wallet,
} from "lucide-react"
import { useApi, useHistory, type Result } from "./api"
import { Button, Card, Failure, GridTable, Loading, Status } from "./components/ui"

const Chart = lazy(() => import("./Chart"))
const examples = [
  [ChartNoAxesCombined, "Продажи", "Какая выручка за прошлый месяц?"],
  [Wallet, "Задолженность", "Кто из клиентов должен больше всего?"],
  [Boxes, "Склад", "Покажи остатки товаров на сегодня"],
] as const

type Links = { inspect: (id: string) => void; source: (name: string) => void }

export function Workspace(links: Links) {
  const api = useApi()
  const client = useQueryClient()
  const history = useHistory()
  const policy = useQuery({ queryKey: ["policy"], queryFn: api.policy })
  const [selected, select] = useState("")
  const [question, edit] = useState("")
  const input = useRef<HTMLTextAreaElement>(null)
  const pending = useIsMutating({ mutationKey: ["ask"] }) > 0
  const ask = useMutation({
    mutationKey: ["ask"],
    mutationFn: api.ask,
    onSuccess: async result => {
      await client.cancelQueries({ queryKey: ["history"] })
      client.setQueryData<Result[]>(["history"], (old = []) =>
        [result, ...old.filter(item => item.request_id !== result.request_id)])
      client.invalidateQueries({ queryKey: ["audit"] })
      select(result.request_id)
      edit("")
    },
  })
  const current = history.data?.find(item => item.request_id === selected) ?? history.data?.[0]
  function fill(text: string) {
    edit(text)
    input.current?.focus()
  }
  return <div className="split">
    <div className="stack">
      <Card>
        <form className="grid gap-4" onSubmit={e => {
          e.preventDefault()
          if (question.trim() && !pending) ask.mutate(question.trim())
        }}>
          <label className="row text-lg" htmlFor="question"><MessageSquareText className="text-primary" size={21} />Новый запрос</label>
          <textarea id="question" ref={input} rows={4} value={question} spellCheck={false} autoComplete="off"
            disabled={pending} onChange={e => edit(e.target.value)}
            placeholder="Что вы хотите узнать о продажах, клиентах или запасах?"
            onKeyDown={e => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) e.currentTarget.form?.requestSubmit() }} />
          <div className="row justify-end">
            <span className="hidden text-xs text-muted sm:block">Ctrl + Enter</span>
            <Button disabled={!question.trim() || pending} className="w-full sm:w-auto"><Send />Отправить</Button>
          </div>
        </form>
        {ask.isError && <Failure error={ask.error} />}
        {pending && <Loading>Обрабатываем запрос…</Loading>}
      </Card>
      {current && !pending && <Answer result={current} {...links} fill={fill} />}
      <section>
        <h2 className="mb-3">Примеры запросов</h2>
        <div className="grid gap-3 md:grid-cols-3">
          {examples.map(([Icon, title, text]) => <button key={title} className="example" onClick={() => fill(text)} disabled={pending}>
            <span className="row justify-between"><span className="tile size-9"><Icon size={19} /></span><ArrowUpRight size={17} className="text-muted" /></span>
            <strong>{title}</strong><span className="text-[13px] text-muted">{text}</span>
          </button>)}
        </div>
      </section>
    </div>
    <aside className="stack">
      <Card>
        <h2><History />История запросов</h2>
        {history.isPending && <Loading />}
        {history.isError && <Failure error={history.error} retry={history.refetch} />}
        {history.data?.length === 0 && <div className="grid justify-items-center gap-2 py-7 text-center">
          <ListChecks className="mb-2 text-muted" size={32} strokeWidth={1.5} />
          <strong>Запросов пока нет</strong><p className="text-sm text-muted">Здесь появятся вопросы и ответы.</p>
        </div>}
        <div className="max-h-[55vh] divide-y overflow-auto">
          {history.data?.map(item => <button className="history" key={item.request_id}
            aria-pressed={current === item} disabled={pending} onClick={() => {
              select(item.request_id)
              document.getElementById("answer")?.scrollIntoView({ block: "start" })
            }}>
            <span className="line-clamp-2">{item.question}</span><Status value={item.status} />
          </button>)}
        </div>
      </Card>
      <Card>
        <h2><LockKeyhole />Политика защиты</h2>
        {policy.isPending && <Loading />}
        {policy.isError && <Failure error={policy.error} retry={policy.refetch} />}
        {policy.data && <>
          <p className="text-muted">{policy.data.description}</p>
          <p className="text-xs font-semibold">Версия: {policy.data.version} · Мин. группа: {policy.data.min_group}</p>
        </>}
      </Card>
    </aside>
  </div>
}

function Answer({ result, inspect, source, fill }: Links & { result: Result; fill: (text: string) => void }) {
  const { columns, rows } = result.structured_data
  const chart = columns.length === 2 && rows.length > 1 && rows.length <= 20 &&
    rows.every(row => /^-?\d+([.,]\d+)?$/.test(row[1]) && Number.isFinite(Number(row[1].replace(",", "."))))
  return <Card id="answer" aria-live="polite">
    <div className="row flex-wrap justify-between"><h2>Ответ</h2><Status value={result.status} /></div>
    <p className="whitespace-pre-wrap font-bold">{result.question}</p>
    <p className="whitespace-pre-wrap text-base">{result.answer}</p>
    {result.warnings.map((w, index) => <p className="rounded-lg bg-amber-50 p-3 text-amber-950" key={index}>{w}</p>)}
    {(result.clarification_required || result.status === "clarify") &&
      <Button variant="outline" onClick={() => fill(result.question)}>Уточнить вопрос</Button>}
    {columns.length > 0 && <GridTable columns={columns} rows={rows} label="Результаты" />}
    {chart && <Suspense fallback={<Loading />}><Chart title={columns[1]} rows={rows} /></Suspense>}
    {result.local_sources.length > 0 && <div className="row flex-wrap">
      <span className="text-muted">Источники:</span>
      {result.local_sources.map((name, i) => <Button key={i} size="compact" variant="link" onClick={() => source(name)}><Database />{name}</Button>)}
    </div>}
    <div className="row flex-wrap justify-between border-t pt-3">
      <div className="grid gap-1 min-w-36 flex-1 text-[13px] text-muted">
        <p className="row"><ShieldCheck size={18} />{result.privacy_summary}</p>
        {result.llm && (
          <p className="text-xs">
            <strong>{result.llm.source === "local" ? (result.llm.attempts ? "Локальное уточнение" : "Локальный ответ · LLM не требовалась")
              : result.llm.fallback ? "Локальный fallback · ответ LLM не принят"
              : result.llm.source === "model" ? "Ответ LLM · утверждения проверены"
              : result.llm.source === "mock" ? "Симулятор · без LLM" : "Источник не зафиксирован"}</strong>
            {result.llm.attempts > 0 && ` · ${result.llm.provider} (${result.llm.model}) · задержка ${result.llm.latency_ms} мс · проверено ${result.llm.validated}/${result.llm.attempts} · ошибок ${result.llm.failures}`}
            {result.llm.total_tokens > 0 && ` · токены: ${result.llm.prompt_tokens} вх / ${result.llm.completion_tokens} вых`}
            {` · сетевых запросов: ${result.llm.network_calls}`}
          </p>
        )}
      </div>
      <Button variant="outline" onClick={() => inspect(result.request_id)}><ScanLine />Открыть инспектор</Button>
    </div>
  </Card>
}
