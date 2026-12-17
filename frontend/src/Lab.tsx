import { useEffect, useRef, useState } from "react"
import { useApi, type LabReport } from "./api"
import { Button, Card, Loading } from "./components/ui"

export function Lab() {
  const api = useApi()
  const [question, setQuestion] = useState("")
  const [result, setResult] = useState<LabReport>()
  const [busy, setBusy] = useState(false)
  const [message, setMessage] = useState("")
  const pending = useRef<AbortController | null>(null)
  useEffect(() => () => pending.current?.abort(), [])
  function reset() {
    pending.current?.abort()
    pending.current = null
    setBusy(false)
    setQuestion("")
    setMessage("")
    setResult(undefined)
  }
  async function send() {
    if (pending.current || !question.trim()) return
    const controller = new AbortController()
    pending.current = controller
    setResult(undefined)
    setMessage("")
    setBusy(true)
    try {
      const report = await api.lab(question, controller.signal)
      if (!controller.signal.aborted) setResult(report)
    } catch (e) {
      if (!controller.signal.aborted) setMessage(e instanceof Error ? e.message : "Ошибка расчёта")
    } finally {
      if (pending.current === controller) {
        pending.current = null
        setBusy(false)
      }
    }
  }
  return <>
    <Card>
      <h2>Изолированная Qwen3:8b · локально</h2>
      <p>Рабочие базы, другие чаты и облачные модели отключены. Каждый вопрос независим. Используйте только синтетические условия за январь–ноябрь 2026 года.</p>
      <details>
        <summary>Поддерживаемые формулировки</summary>
        <ul className="list-disc pl-6">
          <li>Сравни прибыль на 1000 рублей выручки за июль и октябрь. Рассчитай себестоимость при маржинальности 40% для обоих месяцев.</li>
          <li>Сравни выручку, себестоимость, прибыль и маржинальность за июль и октябрь.</li>
          <li>Заказы за октябрь по клиенту больше 400000, текущий долг больше 150000. Покажи топ 7 по убыванию отношения долга к заказам, количество до лимита и сумму долга показанных.</li>
          <li>В ноябре выручка ниже на 8%, себестоимость ниже на 12%. Пересчитай прибыль и маржинальность.</li>
        </ul>
      </details>
      <form className="grid gap-3" onSubmit={e => { e.preventDefault(); void send() }}>
        <label htmlFor="lab-question">Вопрос к синтетической базе</label>
        <textarea id="lab-question" rows={4} maxLength={512} required disabled={busy} value={question}
          autoComplete="off" spellCheck={false} onChange={e => { setQuestion(e.target.value); setResult(undefined); setMessage("") }}
          className="w-full rounded-lg border bg-transparent p-3" />
        <div className="row flex-wrap">
          <Button disabled={busy || !question.trim()}>Выполнить локально</Button>
          <Button type="button" variant="outline" onClick={reset}>{busy ? "Отменить" : "Новый диалог"}</Button>
        </div>
      </form>
      {busy && <Loading>Изоляция, планирование и проверка могут занять до четырёх минут…</Loading>}
      {message && <p role="alert">{message}</p>}
    </Card>
    {result && <Card>
      <section data-testid="lab-result" data-status={result.status} aria-live="polite" className="grid gap-4">
        <h2>{result.status === "ok" ? "Синтетический расчёт" : "Расчёт не выполнен"}</h2>
        <p data-testid="lab-answer">{result.answer}</p>
        {result.count != null && <p>До ограничения: <strong data-count={result.count}>{result.count}</strong>. Долг показанных: <strong data-total={result.total}>{result.total} ₽</strong>.</p>}
        {result.columns.length > 0 && <div className="overflow-auto"><table className="w-full text-right tabular-nums">
          <thead><tr>{result.columns.map(c => <th className="p-2" key={c} scope="col">{c}</th>)}</tr></thead>
          <tbody>{result.rows.map((row, i) => <tr key={i}>{row.map((v, j) => <td key={j} className="border-t p-2">{v}</td>)}</tr>)}</tbody>
        </table></div>}
        {result.trace.length > 0 && <p className="text-muted">Исполненные узлы: <span data-testid="lab-trace">{result.trace.join(" → ")}</span></p>}
      </section>
    </Card>}
  </>
}
