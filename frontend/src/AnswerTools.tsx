import { useEffect, useRef, useState } from "react"
import { Check, Copy, Download, Ellipsis, PencilLine, ScanLine, Square, ThumbsDown, ThumbsUp, Volume2 } from "lucide-react"
import type { Result } from "./api"

type Props = {
  result: Result
  report: (text: string) => void
  inspect: (id: string) => void
  fill: (text: string) => void
  details: boolean
  toggle: () => void
}

function save(result: Result) {
  const blob = new Blob([result.question, "\n\n", result.answer], { type: "text/plain;charset=utf-8" })
  const link = document.createElement("a")
  link.href = URL.createObjectURL(blob)
  link.download = "PrivacyGate.txt"
  link.click()
  setTimeout(() => URL.revokeObjectURL(link.href), 1000)
}

function Listen({ text, report }: { text: string; report: Props["report"] }) {
  const [playing, setPlaying] = useState(false)
  const current = useRef<SpeechSynthesisUtterance | null>(null)
  function stop() {
    if (!current.current) return
    current.current = null
    window.speechSynthesis.cancel()
  }
  useEffect(() => stop, [])
  function speak() {
    if (playing) {
      stop()
      setPlaying(false)
      return
    }
    const engine = window.speechSynthesis
    const voice = engine?.getVoices().find(v => v.localService && /^ru\b/i.test(v.lang))
    if (!voice) return report("Для озвучивания нужен локальный русский голос. Установите его в параметрах речи системы.")
    engine.cancel()
    const utterance = new SpeechSynthesisUtterance(text.replaceAll("**", ""))
    current.current = utterance
    utterance.lang = voice.lang
    utterance.voice = voice
    utterance.onend = utterance.onerror = (event: SpeechSynthesisEvent) => {
      if (current.current !== utterance) return
      current.current = null
      setPlaying(false)
      if ("error" in event && !["canceled", "interrupted"].includes(String(event.error)))
        report("Не удалось озвучить ответ локальным голосом.")
    }
    setPlaying(true)
    engine.speak(utterance)
  }
  const label = playing ? "Остановить озвучивание" : "Озвучить ответ"
  return <button className="icon" aria-label={label} title={label} onClick={speak}>
    {playing ? <Square fill="currentColor" /> : <Volume2 />}
  </button>
}

export function AnswerTools({ result, report, fill, inspect, details, toggle }: Props) {
  const [copied, setCopied] = useState(false)
  const [vote, setVote] = useState(0)
  const [open, setOpen] = useState(false)
  const more = useRef<HTMLDivElement>(null)
  const button = useRef<HTMLButtonElement>(null)
  const time = result.completed_at ? new Date(result.completed_at) : null
  useEffect(() => {
    if (!copied) return
    const timer = setTimeout(() => setCopied(false), 1800)
    return () => clearTimeout(timer)
  }, [copied])
  useEffect(() => {
    if (!open) return
    const outside = (e: Event) => {
      if (!more.current?.contains(e.target as Node)) setOpen(false)
    }
    document.addEventListener("pointerdown", outside)
    document.addEventListener("focusin", outside)
    return () => {
      document.removeEventListener("pointerdown", outside)
      document.removeEventListener("focusin", outside)
    }
  }, [open])
  return <footer className="answer-tools">
    <button className="icon copy" title={copied ? "Скопировано" : "Скопировать ответ"} data-done={copied}
      aria-label="Скопировать ответ" onClick={async () => {
        try {
          await navigator.clipboard.writeText(result.answer)
          setCopied(true)
        } catch { report("Не удалось скопировать ответ. Проверьте разрешение на доступ к буферу обмена.") }
      }}>{copied ? <Check /> : <Copy />}</button>
    <span role="status" className="sr-only">{copied && "Скопировано"}</span>
    <span className="votes">
      {([1, -1] as const).map(value => {
        const Icon = value === 1 ? ThumbsUp : ThumbsDown
        const title = value === 1 ? "Полезный ответ" : "Бесполезный ответ"
        return <button key={value} className="icon" aria-label={title} aria-pressed={vote === value}
          title={title + " · отметка до закрытия чата"} onClick={() => setVote(vote === value ? 0 : value)}>
          <Icon />
        </button>
      })}
    </span>
    <Listen text={result.answer} report={report} />
    <div ref={more} className="answer-more" onKeyDown={e => {
      if (open && e.key === "Escape") { e.stopPropagation(); setOpen(false); button.current?.focus() }
    }}>
      <button ref={button} className="icon" aria-label="Ещё действия" title="Ещё действия"
        aria-expanded={open} onClick={() => setOpen(!open)}><Ellipsis /></button>
      {open && <div className="answer-menu" onClick={() => { setOpen(false); if (more.current?.contains(document.activeElement)) button.current?.focus() }}>
        <button onClick={() => fill(result.question)}><PencilLine />Изменить вопрос</button>
        <button onClick={() => save(result)}><Download />Сохранить текст</button>
        <button aria-expanded={details} onClick={toggle}><ScanLine />{details ? "Скрыть сведения" : "Как получен ответ"}</button>
        <button onClick={() => inspect(result.request_id)}><ScanLine />Открыть инспектор</button>
      </div>}
    </div>
    {time && Number.isFinite(+time) && <time dateTime={result.completed_at} title={time.toLocaleString("ru-RU")}>
      {time.toLocaleTimeString("ru-RU", { hour: "2-digit", minute: "2-digit" })}
    </time>}
  </footer>
}
