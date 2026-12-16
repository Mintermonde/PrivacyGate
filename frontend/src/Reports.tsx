import { useEffect, useState } from "react"
import { useIsMutating, useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import { Database, ListChecks, Play, Table2 } from "lucide-react"
import { useApi, type Chat, type Report } from "./api"
import { Button, Card, date, Facts, Failure, GridTable, Loading, Status } from "./components/ui"

export function Sources({ selected, chat, onError }: { selected: string; chat: Chat; onError: (message: string) => void }) {
  const api = useApi()
  const schema = useQuery({ queryKey: ["schema", chat.id, chat.source], queryFn: () => api.schema(chat) })
  const stats = useQuery({ queryKey: ["stats", chat.id, chat.source], queryFn: () => api.stats(chat) })
  const [filter, setFilter] = useState("")
  const error = stats.error ?? schema.error
  useEffect(() => { if (error) onError(error.message) }, [error, onError])
  const data = stats.data ?? schema.data
  const rows = data?.tables.filter(row => row.name.toLowerCase().includes(filter.trim().toLowerCase()))
    .map(row => [selected === row.name ? <mark>{row.name}</mark> : row.name, row.count.toLocaleString("ru-RU")])
  return <div className="stack">
    {(schema.isPending || stats.isPending) && <Loading />}
    {data && <>
      <Card>
        <h2><Database />{data.source}</h2>
        <Facts items={[
          ["База данных", data.connected ? "Подключена" : "Нет подключения"],
          ["Проверка схемы", !schema.data ? "Нет данных" : schema.data.schema_valid ? "Пройдена" : "Не пройдена"],
          ["Данные на", date(data.as_of)], ["Опорная дата", date(data.reference_date)],
        ]} />
        {selected && <p className="rounded-lg bg-accent p-3 text-primary">Источник ответа: {selected}</p>}
      </Card>
      <Card>
        <div className="row flex-wrap justify-between">
          <h2><Table2 />Таблицы · {data.tables.length}</h2>
          <input type="search" aria-label="Поиск таблицы" placeholder="Поиск таблицы" value={filter} spellCheck={false} autoComplete="off" onChange={e => setFilter(e.target.value)} />
        </div>
        {rows?.length ? <GridTable label="Таблицы" columns={["Таблица", "Записей"]} rows={rows} /> : <p>Нет таблиц</p>}
      </Card>
    </>}
  </div>
}

function Metrics({ report }: { report: Report }) {
  const coverage = report.audit_completeness
  const measurements = [
    ["Всего тестов", report.total], ["Успешные ответы", report.passed], ["Ошибочные ответы", report.failed],
    ["Частичные ответы", report.partial], ["Заблокировано", report.blocked], ["Не поддержано", report.unsupported],
    ["Чувствительные значения в трафике", report.leaks ?? "Нет данных"], ["Внешние обращения", report.attempts],
    ["Полнота аудита", coverage === null ? "Нет данных" : coverage.toLocaleString("ru-RU", { style: "percent", maximumFractionDigits: 3 })],
    ["Время выполнения", `${report.elapsed_ms.toLocaleString("ru-RU")} мс`],
  ] as const
  return <>
    {report.provider && <p>{report.provider} · {report.model} · принято этапов: {report.validated} · ошибок LLM: {report.failures} · fallback: {report.fallbacks}</p>}
    <dl className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
      {measurements.map(([title, metric]) => <div key={title} className="rounded-xl border bg-panel p-5 shadow-xs">
        <dt>{title}</dt><dd className="text-xl font-extrabold">{metric}</dd>
      </div>)}
    </dl>
    <Card>
      <h2><ListChecks />Результаты по тестам</h2>
      {report.cases.length ? <GridTable label="Тесты" columns={["ID теста", "Статус"]}
        rows={report.cases.map(item => [item.id, <Status value={item.status} />])} /> : <p>Нет результатов по отдельным тестам.</p>}
    </Card>
  </>
}

export function Benchmark({ revision }: { revision?: string }) {
  const api = useApi()
  const client = useQueryClient()
  const report = useQuery({ queryKey: ["report"], queryFn: api.report })
  const pending = useIsMutating({ mutationKey: ["run"] }) > 0
  const run = useMutation({
    mutationKey: ["run"],
    mutationFn: () => api.run(revision),
    onSuccess: async data => {
      await client.cancelQueries({ queryKey: ["report"] })
      client.setQueryData(["report"], data)
      client.invalidateQueries({ queryKey: ["audit"] })
    },
  })
  return <div className="stack">
    <div className="row flex-wrap justify-between">
      <h2>Последний отчёт</h2>
      <Button disabled={pending || report.isFetching} onClick={() => run.mutate()}><Play />Запустить тесты</Button>
    </div>
    {run.isError && <Failure error={run.error} />}
    {report.isError && <Failure error={report.error} retry={report.refetch} />}
    {report.isPending && <Loading />}
    {pending ? <Loading>Выполняем тесты…</Loading> : report.data === null
      ? <Card>Отчёта пока нет. Запустите тесты, чтобы получить результаты.</Card>
      : report.data && <Metrics report={report.data} />}
  </div>
}
