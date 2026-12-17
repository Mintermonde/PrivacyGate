import { useState } from "react"
import { useMutation, useQuery } from "@tanstack/react-query"
import { Braces, ClipboardList, Download, ScanLine, Search, ShieldCheck } from "lucide-react"
import { useApi, useAudit, useHistory, type Audit, type Result } from "./api"
import { Button, Card, Facts, Failure, Loading, Status } from "./components/ui"

const rejectionLabel: Record<string, string> = {
  auth_failed: "Ошибка авторизации у провайдера",
  insufficient_balance: "Недостаточный баланс у провайдера",
  access_forbidden: "Доступ запрещён провайдером",
  model_unavailable: "Модель недоступна у провайдера",
  route_unavailable: "Маршрут поставщика недоступен",
  price_limit_exceeded: "Превышен лимит стоимости max_price",
  incompatible_parameter: "Несовместимый параметр запроса для модели",
  rate_limited: "Превышен лимит запросов (Rate Limit)",
  provider_http_5xx: "Временная ошибка сервера провайдера",
  provider_timeout: "Таймаут обращения к провайдеру",
  provider_error: "Неизвестная ошибка провайдера",
  duplicate_or_missing_fact: "Дубль или пропуск ссылки на факт",
  unknown_predicate: "Неизвестный предикат модели",
  schema_mismatch: "Нарушение схемы ответа модели",
  invalid_json: "Невалидный JSON ответа модели",
  payload_blocked: "Заблокировано исходящей политикой",
  provider_rejected: "Провайдер отклонил ответ",
  provider_unavailable: "Провайдер недоступен",
  validation_failed: "Ошибка валидации ответа",
  TRUNCATED: "Обрыв генерации по лимиту токенов (finish_reason=length)",
  truncated: "Обрыв генерации по лимиту токенов (finish_reason=length)",
  INVALID_JSON: "Пустой или синтаксически неверный JSON ответа",
  SCHEMA_MISMATCH: "Нарушение JSON-схемы или ограничений ответа",
  SYNTH_STRUCTURE: "Синтез: неверная структура ответа",
  SYNTH_TYPE: "Синтез: неверный тип поля",
  SYNTH_PLACEHOLDER: "Синтез: не подтверждены ссылки на показатели",
  SYNTH_SEMANTIC: "Синтез: не выполнены требования к содержанию",
  INVALID_GRAPH: "Недопустимая топология DAG (цикл или дубль узла)",
  UNSUPPORTED_OPERATION: "Неподдерживаемая операция или область DAG",
}

function Payload({ item }: { item: Audit }) {
  if (!item.request_body) {
    const code = item.error_code ? ` · ${rejectionLabel[item.error_code] ?? item.error_code} (${item.error_code})` : ""
    return <p>{item.method === "GET" ? `GET · без тела${item.http_status ? ` · HTTP ${item.http_status}` : ""}${code}` : `HTTP: ${item.http_status ?? "нет ответа"}${code}`}</p>
  }
  return <details>
    <summary>Тело запроса · JSON</summary>
    <pre>{JSON.stringify(item.request_body, null, 2)}</pre>
    <p className="mt-3 font-mono text-xs text-muted">SHA-256: {item.payload_sha256}</p>
  </details>
}

function Steps({ values }: { values: string[] }) {
  return values.length ? <ol className="list-inside list-decimal">{values.map((v, i) => <li key={i}>{v}</li>)}</ol> : <>Нет записей</>
}

function Trace({ result, audit }: { result: Result; audit: (request: string) => void }) {
  const log = useAudit()
  const { trace, request_id } = result
  const records = log.data?.filter(item => item.request_id === request_id)
  return <div className="split">
    <Card>
      <h2><ShieldCheck />Проверка безопасности</h2>
      <p className="text-xs text-muted">Запрос: {request_id} · Трассировка: {result.trace_id}</p>
      <dl className="timeline">
        <dt>Исходный вопрос</dt><dd>{result.question}</dd>
        <dt>Категории чувствительных данных</dt><dd>{trace.categories.join(", ") || "Не указаны"}</dd>
        <dt>Безопасное представление задачи</dt><dd>{trace.intent || "Нет данных"}{trace.goals?.length ? ` · Цели: ${trace.goals.join(", ")}` : ""}</dd>
        {trace.unsupported?.length ? <><dt>Неподдерживаемые фрагменты</dt><dd>{trace.unsupported.join(" ")}</dd></> : null}
        <dt>Выбранный план</dt><dd><Steps values={trace.plan} /></dd>
        <dt>Локальные операции</dt><dd><Steps values={trace.operations} /></dd>
        <dt>Решение политики</dt><dd><strong>{trace.decision}</strong><p className="mt-1 text-muted">{result.privacy_summary}</p></dd>
        <dt>Полнота и статус ответа</dt><dd>{trace.coverage || "Не оценивалась"}{trace.obligations?.some(o => !o.satisfied) ? ` · не подтверждено: ${trace.obligations.filter(o => !o.satisfied).map(o => `${o.operation}:${o.requirement}`).join(", ")}` : ""}</dd>
        {trace.execution && <>
          <dt>Исполнение</dt><dd>{trace.execution}</dd>
          <dt>Проверка ответа модели</dt><dd>{trace.validation}</dd>
          <dt>Передача данных</dt><dd>{trace.security}</dd>
        </>}
        {!!trace.obligations?.length && <><dt>Проверка условий</dt><dd>
          <Steps values={trace.obligations.map(o => `${o.branch+1}. ${o.operation}: ${o.requirement} — ${o.satisfied ? "подтверждено" : "не подтверждено"}`)} />
        </dd></>}
        <dt>Режим ИИ и сеть</dt><dd>{result.llm?.mode_label || result.llm?.source || "Local deterministic answer"}{result.llm?.provider ? ` (${result.llm.provider}${result.llm.model ? ` · ${result.llm.model}` : ""})` : ""} · сетевых запросов: {result.llm?.network_calls ?? 0}</dd>
        {result.llm?.model_contribution ? <><dt>Вклад модели</dt><dd>{result.llm.model_contribution}</dd></> : null}
        <dt>Утверждения и fallback</dt><dd>{trace.fallback_used
          ? `Использован локальный fallback (${trace.failure_stage ?? "этап"}${trace.http_status ? ` · HTTP ${trace.http_status}` : ""}: ${trace.rejection_reason ? `${rejectionLabel[trace.rejection_reason] ?? trace.rejection_reason} [${trace.rejection_reason}]` : "ошибка"})`
          : !result.llm?.network_calls ? (result.llm?.source === "mock" ? "Симулятор без вызова модели" : "Модель не вызывалась")
          : result.llm.answer_valid ? "Утверждения проверены" : "Утверждения не подтверждены"}</dd>
        <dt>Результат локальной подстановки</dt><dd>{trace.binding || "Нет данных"}</dd>
      </dl>
      <Status value={result.status} /><p className="whitespace-pre-wrap">{result.answer}</p>
    </Card>
    <Card>
      <h2><Braces />Исходящий трафик</h2>
      <p className="text-muted">ID аудита: {trace.audit_ids.join(", ") || "не указаны"}</p>
      {log.isPending && <Loading />}
      {log.isError && <Failure error={log.error} retry={log.refetch} />}
      {records?.length === 0 && <p>Связанных записей в журнале нет.</p>}
      {records?.map(item => <article className="grid min-w-0 gap-3 border-t pt-4" key={`${item.audit_id}-${item.delivery_status}`}>
        <strong>{item.audit_id}</strong><Status value={item.delivery_status} />
        <p>{item.destination}</p><Payload item={item} />
      </article>)}
      <Button variant="outline" onClick={() => audit(request_id)}><ClipboardList />Перейти в журнал</Button>
    </Card>
  </div>
}

export function Inspector({ id, setId, audit }: {
  id: string; setId: (id: string) => void; audit: (request: string) => void
}) {
  const history = useHistory()
  const api = useApi()
  const selected = id || history.data?.[0]?.request_id
  const trace = useQuery({ queryKey: ["trace", selected], queryFn: () => api.trace(selected!), enabled: !!selected })
  return <div className="stack">
    {history.isPending && <Loading />}
    {history.isError && <Failure error={history.error} retry={history.refetch} />}
    {!selected && history.data && <Card>Отправьте вопрос в рабочей области, чтобы увидеть этапы проверки.</Card>}
    {selected && <>
      <label>Запрос
        <select className="mt-2 w-full" value={selected} onChange={e => setId(e.target.value)}>
          {!history.data?.some(r => r.request_id === selected) && <option value={selected}>{selected}</option>}
          {history.data?.map(r => <option key={r.request_id} value={r.request_id}>{r.question} · {r.request_id}</option>)}
        </select>
      </label>
      {trace.isPending && <Loading />}
      {trace.isError && <Failure error={trace.error} retry={trace.refetch} />}
      {trace.data && <Trace key={selected} result={trace.data} audit={audit} />}
    </>}
  </div>
}

export function AuditLog({ request, inspect }: { request: string; inspect: (id: string) => void }) {
  const log = useAudit()
  const security = useQuery({ queryKey: ["security"], queryFn: useApi().security })
  const [search, setSearch] = useState(request)
  const [status, setStatus] = useState("")
  const download = useMutation({ mutationFn: useApi().exportLog })
  const term = search.trim().toLowerCase()
  const events = security.data?.filter(e => !status && (!term || `${e.request_id} ${e.reason}`.toLowerCase().includes(term)))
  const items = log.data?.filter(item => (!status || item.delivery_status === status) &&
    (request && search === request ? item.request_id === request : !term || JSON.stringify(item).toLowerCase().includes(term)))
  return <div className="stack">
    <div className="flex flex-wrap gap-3">
      <div className="relative min-w-48 flex-1">
        <Search className="absolute top-3 left-3 text-muted" size={18} />
        <input aria-label="Поиск по журналу" className="w-full pl-10" type="search" value={search} spellCheck={false}
          autoComplete="off" placeholder="Поиск по журналу" onChange={e => setSearch(e.target.value)} />
      </div>
      <select aria-label="Статус отправки" value={status} onChange={e => setStatus(e.target.value)}>
        <option value="">Все статусы</option>
        {Array.from(new Set(log.data?.map(item => item.delivery_status))).map(value => <option key={value}>{value}</option>)}
      </select>
      <Button onClick={() => download.mutate()} disabled={download.isPending}>
        <Download />{download.isPending ? "Скачивание…" : "Экспорт JSONL"}
      </Button>
    </div>
    {download.isError && <Failure error={download.error} />}
    {log.isPending && <Loading />}
    {log.isError && <Failure error={log.error} retry={log.refetch} />}
    {security.isError && <Failure error={security.error} retry={security.refetch} />}
    {events?.map(e => <Card key={e.request_id}>
      <h2>Локальная блокировка</h2>
      <p>{e.reason}. Модель не вызывалась. Сетевых запросов: {e.network_calls}.</p>
      <Facts items={[["Время", e.timestamp], ["ID запроса", e.request_id]]} />
      <Button variant="link" onClick={() => inspect(e.request_id)}>Открыть в инспекторе</Button>
    </Card>)}
    {items?.length === 0 && !events?.length && <Card>{log.data?.length ? "Нет совпадений" : "Журнал пока пуст"}</Card>}
    {items?.map(item => <Card key={`${item.audit_id}-${item.delivery_status}`}>
      <div className="row flex-wrap justify-between">
        <h2>{item.provider}</h2><Status value={item.delivery_status} />
      </div>
      <Facts items={[["ID аудита", item.audit_id], ["Время", item.timestamp],
        ["Назначение", item.destination], ["ID запроса", item.request_id]]} />
      <Payload item={item} />
      <Button variant="link" size="compact" className="self-start" onClick={() => inspect(item.request_id)}>
        <ScanLine />Открыть в инспекторе
      </Button>
    </Card>)}
  </div>
}
