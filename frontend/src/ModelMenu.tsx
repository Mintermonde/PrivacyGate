import { useEffect, useRef, useState } from "react"
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import { Check, ChevronDown, Cpu, Plus } from "lucide-react"
import { useApi, type Health } from "./api"
import { Loading } from "./components/ui"

export function ModelMenu({ health, connect, report }: { health: Health; connect: () => void; report: (text: string) => void }) {
  const [open, setOpen] = useState(false)
  const root = useRef<HTMLDivElement>(null)
  const trigger = useRef<HTMLButtonElement>(null)
  const api = useApi()
  const client = useQueryClient()
  const profiles = useQuery({ queryKey: ["providers"], queryFn: api.providers, enabled: open })
  const current = profiles.data?.active
  function close() { setOpen(false); trigger.current?.focus() }
  const pick = useMutation({
    mutationFn: (revision: string) => api.activate(revision, current!.revision),
    onSuccess: async () => {
      await Promise.all(["providers", "health"].map(key => client.invalidateQueries({ queryKey: [key] })))
      close()
    },
    onError: error => {
      report("Не удалось переключить модель. " + error.message)
      close()
      void profiles.refetch()
    },
  })
  useEffect(() => {
    if (open && profiles.error && !profiles.isFetching) {
      report("Не удалось загрузить список моделей. " + profiles.error.message)
      close()
    }
  }, [open, profiles.error, profiles.isFetching, report])
  useEffect(() => {
    if (!open) return
    const outside = (e: Event) => { if (!root.current?.contains(e.target as Node)) setOpen(false) }
    document.addEventListener("pointerdown", outside)
    document.addEventListener("focusin", outside)
    return () => {
      document.removeEventListener("pointerdown", outside)
      document.removeEventListener("focusin", outside)
    }
  }, [open])
  return <div className="model-wrap" ref={root} onKeyDown={e => {
    if (e.key === "Escape" && open) { e.preventDefault(); close() }
    if (open && ["ArrowUp", "ArrowDown"].includes(e.key)) {
      e.preventDefault()
      const buttons = Array.from(root.current!.querySelectorAll<HTMLButtonElement>(".model-panel button"))
      const i = buttons.indexOf(document.activeElement as HTMLButtonElement)
      buttons[(i + (e.key === "ArrowDown" ? 1 : -1) + buttons.length) % buttons.length]?.focus()
    }
  }}>
    <button type="button" className="model" title="Выбрать нейросеть" ref={trigger}
      aria-label={health.sources ? "Выбрать нейросеть" : "LLM-провайдеры"} aria-expanded={open}
      onClick={() => { if (!health.sources) return connect(); pick.reset(); setOpen(!open) }}>
      <Cpu size={16} /><span className="truncate">{health.model || current?.model || health.provider}</span><ChevronDown size={14} />
    </button>
    {open && <div className="model-panel" role="group" aria-label="Подключённые модели">
      <strong>Подключённые модели</strong>
      {profiles.isPending && <Loading />}
      {current && [current, ...profiles.data?.connected ?? []].map(profile =>
        <button type="button" key={profile.revision} disabled={pick.isPending}
          aria-pressed={profile === current} onClick={() => profile === current ? close() : pick.mutate(profile.revision)}>
          <Cpu size={17} />
          <span>{profile.model}<small>{profile.display_name}</small></span>
          {profile === current && <Check size={17} />}
        </button>)}
      <button type="button" className="add-model" onClick={connect}><Plus size={18} />Подключить нейросеть</button>
    </div>}
  </div>
}
