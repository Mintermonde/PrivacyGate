import { useRef, useState } from "react"
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import { CheckCircle2, Database, FolderOpen, Pencil, Plus, ShieldCheck, Trash2, X } from "lucide-react"
import { pickDatabase, useApi, type DataSourceItem, type SourceCheckResult } from "./api"
import { Button, Card, Loading } from "./components/ui"
import { SystemMessage } from "./SystemMessage"

export function DataSources() {
  const api = useApi()
  const client = useQueryClient()
  const list = useQuery({ queryKey: ["sources"], queryFn: api.sources })
  const modal = useRef<HTMLDialogElement>(null)
  const [customName, setCustomName] = useState("")
  const [editing, setEditing] = useState<string>("")
  const [draftName, setDraftName] = useState("")
  const [checks, setChecks] = useState<Record<string, SourceCheckResult>>({})
  const [error, setError] = useState("")

  function refresh() {
    client.invalidateQueries({ queryKey: ["sources"] })
    client.invalidateQueries({ queryKey: ["health"] })
  }

  const add = useMutation({
    mutationFn: async () => {
      setError("")
      const id = await pickDatabase()
      if (!id) return null
      const trimmed = customName.trim()
      if (trimmed) {
        await api.renameSource(id, trimmed)
      }
      return id
    },
    onSuccess: id => {
      if (id) {
        setCustomName("")
        modal.current?.close()
        refresh()
      }
    },
    onError: err => setError(err instanceof Error ? err.message : "Не удалось подключить базу."),
  })

  const check = useMutation({
    mutationFn: (id: string) => api.checkSource(id),
    onSuccess: (res, id) => setChecks(old => ({ ...old, [id]: res })),
    onError: err => setError(err instanceof Error ? err.message : "Не удалось проверить источник."),
  })

  const rename = useMutation({
    mutationFn: ({ id, name }: { id: string; name: string }) => api.renameSource(id, name),
    onSuccess: () => {
      setEditing("")
      refresh()
    },
    onError: err => setError(err instanceof Error ? err.message : "Не удалось переименовать источник."),
  })

  const remove = useMutation({
    mutationFn: (id: string) => api.removeSource(id),
    onSuccess: () => {
      refresh()
      client.invalidateQueries({ queryKey: ["chats"] })
    },
    onError: err => setError(err instanceof Error ? err.message : "Не удалось удалить регистрацию."),
  })

  if (list.isPending) return <Loading />
  if (list.isError) return <SystemMessage text={list.error.message} retry={list.refetch} />

  const items: DataSourceItem[] = list.data ?? []

  return <div className="stack">
    <div className="row flex-wrap justify-between">
      <p className="text-muted">Зарегистрированные локальные базы данных. Исходные файлы на диске не изменяются и не удаляются.</p>
      <Button onClick={() => { setError(""); add.reset(); modal.current?.showModal() }}>
        <Plus size={17} />Добавить источник
      </Button>
    </div>

    {error && <SystemMessage text={error} dismiss={() => setError("")} />}

    {items.length === 0 && (
      <Card>
        <p className="text-muted">Сохранённых источников пока нет. Нажмите «Добавить источник», чтобы выбрать файл SQLite.</p>
      </Card>
    )}

    {items.map(item => {
      const checkRes = checks[item.id]
      return <Card key={item.id}>
        <div className="row flex-wrap justify-between gap-3">
          <div className="grid gap-1">
            {editing === item.id ? (
              <form className="row flex-wrap" onSubmit={e => {
                e.preventDefault()
                const next = draftName.trim()
                if (next) rename.mutate({ id: item.id, name: next })
              }}>
                <input className="grow" aria-label="Название источника" value={draftName} maxLength={80} required
                  autoFocus onChange={e => setDraftName(e.target.value)} />
                <Button disabled={rename.isPending}>Сохранить</Button>
                <Button type="button" variant="ghost" onClick={() => setEditing("")}>Отмена</Button>
              </form>
            ) : (
              <div className="row">
                <Database size={18} />
                <strong>{item.name}</strong>
              </div>
            )}
            <p className="text-xs text-muted">
              Тип: SQLite · {item.read_only ? "Только чтение" : "Чтение/запись"} · Статус:{" "}
              <strong className={item.available ? "text-emerald-700" : "text-amber-700"}>
                {item.available ? "Доступен" : "Недоступен"}
              </strong>
              {item.schema_valid === true && " · Схема проверена"}
            </p>
          </div>
          <div className="row flex-wrap">
            <Button variant="outline" size="compact" disabled={check.isPending} onClick={() => check.mutate(item.id)}>
              <CheckCircle2 size={15} />Проверить
            </Button>
            <Button variant="ghost" size="compact" onClick={() => { setEditing(item.id); setDraftName(item.name) }}>
              <Pencil size={15} />Переименовать
            </Button>
            <Button variant="ghost" size="compact" disabled={remove.isPending} onClick={() => remove.mutate(item.id)}>
              <Trash2 size={15} />Удалить
            </Button>
          </div>
        </div>
        {checkRes && (
          <p className={`text-xs ${checkRes.ok ? "text-emerald-700" : "text-amber-700"}`}>
            {checkRes.message}
          </p>
        )}
      </Card>
    })}

    <dialog ref={modal} className="picker" aria-label="Добавление источника данных"
      onClick={e => { if (e.target === e.currentTarget) modal.current?.close() }}>
      <div>
        <div className="row justify-between">
          <h2>Новый источник данных</h2>
          <button className="icon" aria-label="Закрыть" onClick={() => modal.current?.close()}><X /></button>
        </div>
        <div className="grid gap-4 mt-3">
          <div>
            <label htmlFor="source-kind">Тип источника</label>
            <select id="source-kind" className="mt-1 w-full" defaultValue="sqlite">
              <option value="sqlite">SQLite (локальный файл)</option>
              <option value="postgres" disabled>PostgreSQL (В разработке)</option>
              <option value="mssql" disabled>Microsoft SQL Server (В разработке)</option>
              <option value="mysql" disabled>MySQL (В разработке)</option>
            </select>
          </div>
          <div>
            <label htmlFor="source-name">Название подключения (необязательно)</label>
            <input id="source-name" className="mt-1 w-full" maxLength={80} value={customName}
              onChange={e => setCustomName(e.target.value)} placeholder="Например: Учётная база 2026" />
          </div>
          <div className="rounded-lg border p-3 text-xs text-muted grid gap-1">
            <p className="row"><ShieldCheck size={15} />Режим подключения: только для чтения (SQLx read-only, query_only=ON).</p>
            <p>Совместимость 15 таблиц схемы проверяется автоматически до регистрации источника.</p>
          </div>
          {error && <SystemMessage text={error} dismiss={() => setError("")} />}
          <div className="row justify-end">
            <Button variant="ghost" onClick={() => modal.current?.close()}>Отмена</Button>
            <Button disabled={add.isPending} onClick={() => add.mutate()}>
              <FolderOpen size={16} />{add.isPending ? "Проверка…" : "Выбрать файл SQLite и сохранить"}
            </Button>
          </div>
        </div>
      </div>
    </dialog>
  </div>
}
