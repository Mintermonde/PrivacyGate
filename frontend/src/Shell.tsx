import { useCallback, useEffect, useRef, useState } from "react"
import { useIsMutating, useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import {
  ArrowLeft, ChevronRight, ClipboardList, Cpu, Database, FlaskConical, LogOut,
  Menu, Archive, Pencil, Palette, Plus, RefreshCw, ScanLine, Search, Settings2,
  ShieldCheck, X,
} from "lucide-react"
import { pickDatabase, useApi, type Change, type Chat, type Health, type Result } from "./api"
import { Button, Card, Loading } from "./components/ui"
import { SystemMessage, type Notice } from "./SystemMessage"
import { Brand } from "./Identity"
import { Workspace } from "./Workspace"
import { Lab } from "./Lab"
import { dragWindow, WindowControls } from "./WindowControls"
import { AuditLog, Inspector } from "./Security"
import { Benchmark, Sources } from "./Reports"
import { Providers } from "./Providers"
import { DataSources } from "./DataSources"
import { ChatRow } from "./ChatRow"
import { Appearance, ThemeToggle, useAppearance } from "./Appearance"
import "./settings.css"

const tools = {
  lab: ["Лаборатория RC.13", FlaskConical, "Экспериментальный режим · только синтетические данные", "лаборатория граф синтетика"],
  appearance: ["Оформление", Palette, "Тема, текст и фон нового чата", "цвет шрифт чёрная светлая размер анимация звёзды движение ширина"],
  providers: ["LLM-провайдеры", Cpu, "Подключение нейросети для всех чатов", "модель ключ api соединение таймаут повторы ollama"],
  sources: ["Источники данных", Database, "Подключение и проверка локальных баз SQLite", "база данных sqlite источник схема"],
  inspect: ["Инспектор", ScanLine, "Проверка безопасности и исходящих запросов", "трафик данные защита политика"],
  audit: ["Журнал аудита", ClipboardList, "История отправки запросов провайдерам", "экспорт jsonl статус"],
  benchmark: ["Тестирование", FlaskConical, "Проверка точности и скорости ответов", "тесты отчёт задержка"],
} as const
const sections = [
  ["Приложение", ["appearance", "providers"]],
  ["Данные и безопасность", ["sources", "inspect", "audit"]],
  ["Диагностика", ["benchmark", "lab"]],
] as const
type Page = "chat" | "info" | keyof typeof tools
const blank: Chat = { id: "", title: "", created: "", pinned: false, source: null }
const label = (chat: Chat) => chat.title || "Новый чат"

export function Shell({ health, logout }: { health: Health; logout: () => void }) {
  const api = useApi()
  const client = useQueryClient()
  const legacy = !health.sources
  const appearance = useAppearance()
  const [archive, setArchive] = useState(false)
  const [removing, setRemoving] = useState<Chat>()
  const confirmation = useRef<HTMLDialogElement>(null)
  const list = useQuery({ queryKey: ["chats"], queryFn: api.chats, enabled: !legacy })
  const policy = useQuery({ queryKey: ["policy"], queryFn: api.policy })
  const chats = list.data?.length ? list.data : [{ ...blank, source: legacy ? "default" : null }]
  const [active, setActive] = useState("")
  const chat = chats.find(c => c.id === active) ?? chats.find(c => !c.archived) ?? chats[0]
  useEffect(() => {
    if (!active && chat.id) setActive(chat.id)
  }, [active, chat.id])
  const [page, setPage] = useState<Page>("chat")
  const [search, setSearch] = useState("")
  const [filter, setFilter] = useState("")
  const [traceId, setTraceId] = useState("")
  const [table, setTable] = useState("")
  const [drafts, setDrafts] = useState<Record<string, string>>({})
  const [notices, setNotices] = useState<Record<string, Notice[]>>({})
  const report = useCallback((text: string, id = chat.id) => {
    const after = client.getQueryData<Result[]>(["messages", id])?.[0]?.request_id
    const event = { id: crypto.randomUUID(), text, after }
    setNotices(old => {
      const current = old[id] ?? []
      const last = current.at(-1)
      if (last?.text === text && last.after === after) return old
      return { ...old, [id]: [...current, event] }
    })
  }, [chat.id, client])
  function dismiss(id: string) {
    setNotices(old => ({ ...old, [chat.id]: (old[chat.id] ?? []).filter(item => item.id !== id) }))
  }
  const [rename, setRename] = useState(false)
  const drawer = useRef<HTMLDialogElement>(null)
  const picker = useRef<HTMLDialogElement>(null)
  const main = useRef<HTMLElement>(null)
  const isTool = page !== "chat" && page !== "info"
  const busy = useIsMutating({ mutationKey: ["ask", chat.id] }) > 0
  const visible = chats.filter(c => !!c.archived === archive && label(c).toLowerCase().includes(filter.trim().toLowerCase()))

  function open(next: Page, target = chat, selected = "") {
    drawer.current?.close?.()
    setActive(target.id)
    setTable(next === "info" ? selected : "")
    setTraceId(next === "audit" || next === "inspect" ? selected : "")
    setRename(false)
    setPage(next)
    setSearch("")
    main.current?.focus({ preventScroll: true })
  }
  function inspect(id: string) { open("inspect", chat, id) }
  const action = useMutation({
    mutationFn: async ({ target, change }: { target?: Chat; change?: Change }) => {
      if (target && change) return api.update(target.id, change)
      return api.create()
    },
    onSuccess: async (saved, { target, change }) => {
      await client.cancelQueries({ queryKey: ["chats"] })
      client.setQueryData<Chat[]>(["chats"], (old = []) =>
        [saved, ...old.filter(c => c.id !== saved.id)])
      if (!target) {
        setFilter("")
        setArchive(false)
        open("chat", saved)
      }
      if (change && "archived" in change) {
        if (saved.id === chat.id && saved.archived) {
          const next = chats.find(c => c.id !== saved.id && !c.archived)
          if (next) open("chat", next)
          else { setArchive(true); open("chat", saved) }
        } else if (!saved.archived) {
          setArchive(false)
          open("chat", saved)
        }
      }
      if (change && "source" in change) {
        setTable("")
        picker.current?.close()
        if (change.source) main.current?.querySelector("textarea")?.focus()
      }
      setRename(false)
      client.invalidateQueries({ queryKey: ["chats"] })
    },
    onError: (error, { target }) => {
      picker.current?.close()
      const origin = target ?? chat
      report(error.message, origin.id)
      open("chat", origin)
      client.invalidateQueries({ queryKey: ["chats"] })
    },
  })
  const remove = useMutation({
    mutationFn: (id: string) => api.remove(id),
    onError: (error, id) => {
      confirmation.current?.close()
      const origin = chats.find(c => c.id === id) ?? chat
      report(error.message, origin.id)
      open("chat", origin)
    },
    onSuccess: async (_, id) => {
      await client.cancelQueries({ queryKey: ["chats"] })
      client.removeQueries({ queryKey: ["messages", id] })
      client.invalidateQueries({ queryKey: ["history"] })
      client.removeQueries({ queryKey: ["trace"] })
      setNotices(old => {
        const next = { ...old }
        delete next[id]
        return next
      })
      setDrafts(old => {
        const next = { ...old }
        delete next[id]
        return next
      })
      const rest = chats.filter(c => c.id !== id)
      client.setQueryData(["chats"], rest)
      setRemoving(undefined)
      confirmation.current?.close()
      if (chat.id === id) {
        const next = rest.find(c => !c.archived) ?? rest[0]
        if (next) { setArchive(!!next.archived); open("chat", next) }
        else { setArchive(false); setActive(""); newChat() }
      }
      client.invalidateQueries({ queryKey: ["chats"] })
    },
  })
  function confirm(target: Chat) {
    setRemoving(target)
    remove.reset()
    confirmation.current?.showModal()
  }
  function update(target: Chat, change: Change) { action.mutate({ target, change }) }
  const [pickerError, setPickerError] = useState("")
  const pickFile = useMutation({
    mutationFn: async () => {
      setPickerError("")
      const id = await pickDatabase()
      if (!id) return null
      await client.invalidateQueries({ queryKey: ["health"] })
      await client.invalidateQueries({ queryKey: ["sources"] })
      return id
    },
    onSuccess: id => {
      if (id) update(chat, { source: id })
    },
    onError: err => setPickerError(err instanceof Error ? err.message : "Не удалось подключить базу."),
  })
  function databases() {
    if (action.isPending) return
    action.reset()
    setPickerError("")
    picker.current?.showModal()
  }
  function newChat() {
    if (!legacy && !action.isPending && !list.isPending) action.mutate({})
    else open("chat")
  }
  useEffect(() => {
    function shortcuts(e: KeyboardEvent) {
      if (document.querySelector("dialog[open]")) return
      if (e.key === "Escape" && isTool && !e.defaultPrevented) {
        if (search) setSearch("")
        else if (!(e.target instanceof HTMLSelectElement || e.target instanceof HTMLInputElement)) open("chat")
        return
      }
      if (!(e.ctrlKey || e.metaKey)) return
      if (e.code === "KeyK") {
        e.preventDefault()
        if (isTool) {
          document.querySelector<HTMLInputElement>(".settings-nav input")?.focus()
          return
        }
        if (window.innerWidth < 800) drawer.current?.showModal()
        document.querySelector<HTMLInputElement>(drawer.current?.open ? "dialog .search input" : "aside .search input")?.focus()
      }
      if (e.shiftKey && e.code === "KeyO") { e.preventDefault(); newChat() }
    }
    window.addEventListener("keydown", shortcuts)
    return () => window.removeEventListener("keydown", shortcuts)
  })
  function tabs(skipProvider = false) {
    return (Object.keys(tools) as (keyof typeof tools)[]).map(key => {
      if (skipProvider && key === "providers") return null
      const [text, Icon] = tools[key]
      return <button key={key} aria-current={page === key ? "page" : undefined} onClick={() => open(key)}>
        <Icon size={17} />{text}
      </button>
    })
  }
  function group(pinned: boolean) {
    const items = visible.filter(c => c.pinned === pinned)
    if (!items.length) return null
    return <section>
      <h2>{pinned ? "Закреплённые" : "Чаты"}</h2>
      {items.map(c => <ChatRow key={c.id} chat={c} active={chat.id === c.id && !isTool} legacy={legacy}
        disabled={action.isPending || remove.isPending} still={!appearance.prefs.motion} open={open} update={update} confirm={confirm} />)}
    </section>
  }
  const nav = <div className="rail">
    <div className="row justify-between"><Brand />
      <button className="icon mobile" aria-label="Закрыть меню" onClick={() => drawer.current?.close()}><X /></button>
    </div>
    <button className="new" aria-keyshortcuts="Control+Shift+O" disabled={action.isPending} onClick={newChat}>
      <Plus size={19} />Новый чат<kbd aria-hidden>Ctrl ⇧ O</kbd>
    </button>
    <div className="search">
      <Search size={17} />
      <input type="search" aria-label="Поиск чатов" aria-keyshortcuts="Control+K" placeholder="Поиск чатов" value={filter} spellCheck={false} autoComplete="off"
        onChange={e => setFilter(e.target.value)} />
      {!filter && <kbd>Ctrl K</kbd>}
    </div>
    <nav className="threads" aria-label="Список чатов">
      {group(true)}{group(false)}
      {!visible.length && <p className="p-3 text-muted">{archive && !filter ? "Архив пуст" : "Чатов не найдено"}</p>}
    </nav>
    {legacy && <div className="tabs"><button onClick={() => open("chat")}>Рабочая область</button>{tabs(page === "chat")}</div>}
    {!legacy && <button className="archive-toggle" aria-pressed={archive} onClick={() => {
      setArchive(!archive)
      setFilter("")
    }}><Archive size={17} />{archive ? "Все чаты" : "Архив"}<span>{chats.filter(c => c.archived).length}</span></button>}
    <div className="rail-foot">
      <button onClick={() => open("appearance")} aria-current={isTool ? "page" : undefined}>
        <Settings2 size={19} />Настройки<ChevronRight className="ml-auto" size={16} />
      </button>
      <button className="icon" aria-label="Выйти" title="Выйти" onClick={logout}><LogOut /></button>
    </div>
  </div>
  const query = search.trim().toLowerCase().replaceAll("ё", "е")
  const matches = sections.map(([title, keys]) => ({
    title, keys: keys.filter(id => (id !== "lab" || health.lab) && [title, tools[id][0], tools[id][2], tools[id][3]]
      .join(" ").toLowerCase().replaceAll("ё", "е").includes(query))
  })).filter(group => group.keys.length)
  const settingsNav = <nav className="settings-nav" aria-label="Настройки">
    <button className="settings-back" aria-label="Вернуться в чат" onClick={() => open("chat")}>
      <ArrowLeft />Вернуться в приложение
    </button>
    <div className="search"><Search />
      <input type="search" aria-label="Поиск по настройкам" value={search} placeholder="Поиск"
        onChange={event => setSearch(event.target.value)} onKeyDown={event => {
          if (event.key === "Enter" && matches.length) open(matches[0].keys[0])
        }} />
      {!search && <kbd>Ctrl K</kbd>}
    </div>
    <div className="settings-links">
      {matches.map(({ title, keys }) => <section key={title}>
        <h2>{title}</h2>
        {keys.map(id => {
          const [name, Icon] = tools[id]
          return <button key={id} aria-current={page === id ? "page" : undefined} onClick={() => open(id)}>
            <Icon />{name}
          </button>
        })}
      </section>)}
      {!matches.length && <p role="status">Разделов не найдено</p>}
    </div>
    <button className="settings-exit" onClick={logout}><LogOut />Выйти</button>
  </nav>
  if (!legacy && list.isPending) return <main className="center"><WindowControls /><Loading /></main>
  if (!legacy && list.data?.length === 0) return <main className="center"><WindowControls /><Button onClick={newChat}>Создать первый чат</Button>{action.isError && <SystemMessage text={action.error.message} />}</main>
  if (list.isError && !list.data) return <main className="center"><WindowControls /><SystemMessage text={list.error.message} retry={list.refetch} /></main>
  return <div className="shell" data-settings={isTool || undefined} style={appearance.style} data-theme={appearance.prefs.theme} data-motion={appearance.prefs.motion}>
    <a className="skip" href="#main">К содержимому</a>
    <aside>{isTool ? settingsNav : nav}</aside>
    {!isTool && <dialog aria-label="Навигация" ref={drawer} className="drawer" onClick={e => { if (e.target === e.currentTarget) drawer.current?.close() }}>{nav}</dialog>}
    <main id="main" ref={main} tabIndex={-1}>
      {!isTool && <header className="bar" onMouseDown={dragWindow}>
        <button className="icon mobile" aria-label="Открыть меню" onClick={() => drawer.current?.showModal()}><Menu /></button>
        {page !== "chat" && <button className="icon" aria-label="Вернуться в чат" title="Вернуться в чат" onClick={() => open("chat")}><ArrowLeft /></button>}
        <strong className="truncate">{label(chat)}</strong>
        <ThemeToggle className="icon chat-theme" prefs={appearance.prefs} change={appearance.change} />
        <WindowControls />
      </header>}
      {page === "chat" ? <Workspace key={chat.id} chat={chat} prefs={appearance.prefs} health={health} databases={databases}
        notices={notices[chat.id] ?? []} report={report} dismiss={dismiss}
        question={drafts[chat.id] ?? ""} edit={text => setDrafts(old => ({ ...old, [chat.id]: text }))}
        inspect={inspect} source={name => open("info", chat, name)} settings={() => open("providers")}
        policy={policy.data?.description} /> :
        <div className="scroll" key={page + chat.id}>
          <div className={isTool ? "tools" : "info"}>
            {page === "info" ? <>
              <h1>Информация о чате</h1>
              <Card>
                {rename ? <form className="row flex-wrap" onSubmit={e => {
                  e.preventDefault()
                  const title = String(new FormData(e.currentTarget).get("title")).trim()
                  if (title) update(chat, { title })
                }}>
                  <input className="grow" name="title" aria-label="Название чата" required maxLength={80} spellCheck={false} autoComplete="off"
                    autoFocus defaultValue={chat.title} onKeyDown={e => { if (e.key === "Escape") setRename(false) }} />
                  <Button disabled={action.isPending}>Сохранить</Button>
                  <Button type="button" variant="ghost" onClick={() => setRename(false)}>Отмена</Button>
                </form> : <h2>{label(chat)}{!legacy && <button className="icon" aria-label="Переименовать чат" title="Переименовать чат" onClick={() => setRename(true)}><Pencil /></button>}</h2>}
                <p className="text-muted">{chat.created && "Создан " + new Date(chat.created.replace(" ", "T") + "Z").toLocaleDateString("ru-RU") + " · "}История сохраняется на этом устройстве.</p>
              </Card>
              <div className="row flex-wrap justify-between">
                <h2><Database />База данных</h2>
                {!legacy && <Button variant="outline" onClick={databases}>{chat.source ? "Изменить подключение" : "Подключить базу"}</Button>}
              </div>
              {chat.source && !legacy && !health.sources?.[chat.source]
                ? <p className="empty-db">Привязанная база недоступна. Выберите другой файл или восстановите прежний.</p>
                : chat.source ? <Sources selected={table} chat={chat} onError={message => { report(message); open("chat") }} /> :
                <p className="empty-db">База данных не подключена</p>}
              {policy.data && <Card><h2><ShieldCheck />Защита данных</h2>
                <p>{policy.data.description}</p>
                <p className="text-muted">Минимальный размер группы — {policy.data.min_group}</p>
              </Card>}
            </> : <>
              <header className="settings-heading" onMouseDown={dragWindow}>
                <div><h1>{tools[page][0]}</h1><p>{tools[page][2]}</p></div>
                {page !== "appearance" && <button className="icon" aria-label="Обновить данные" title="Обновить данные"
                  onClick={() => client.invalidateQueries()}><RefreshCw /></button>}
                <WindowControls />
              </header>
              {page === "providers" && <Providers onConnected={() => open("chat")} />}
              {page === "sources" && <DataSources />}
              {page === "appearance" && <Appearance {...appearance} />}
              {page === "inspect" && <Inspector id={traceId} setId={setTraceId} audit={id => open("audit", chat, id)} />}
              {page === "audit" && <AuditLog key={traceId} request={traceId} inspect={inspect} />}
              {page === "benchmark" && <Benchmark revision={health.revision} />}
              {page === "lab" && health.lab && <Lab />}
            </>}
          </div>
        </div>}
    </main>
    <dialog className="picker" ref={confirmation} aria-label="Удаление чата">
      <div>
        <h2>Удалить чат?</h2>
        <p>Чат «{removing && label(removing)}» и вся его переписка будут удалены с этого устройства. Подключённая база останется на месте.</p>
        <div className="row mt-2 justify-end">
          <Button variant="ghost" autoFocus onClick={() => confirmation.current?.close()}>Отмена</Button>
          <Button className="danger" disabled={!removing || remove.isPending} onClick={() => removing && remove.mutate(removing.id)}>Удалить чат</Button>
        </div>
      </div>
    </dialog>
    <dialog ref={picker} className="picker" aria-label="Подключение базы данных"
      onClose={() => { if (action.isError) action.reset(); setPickerError("") }}
      onClick={e => { if (e.target === e.currentTarget) picker.current?.close() }}>
      <div>
        <div className="row justify-between"><h2>База данных</h2>
          <button className="icon" aria-label="Закрыть" onClick={() => picker.current?.close()}><X /></button>
        </div>
        <p className="mb-5 text-muted">Подключение только для чата «{label(chat)}». Доступ в режиме чтения.</p>
        {Object.entries(health.sources ?? {}).map(([id, name]) =>
          <button key={id} className="db-option" disabled={busy || action.isPending} aria-pressed={chat.source === id}
            onClick={() => chat.source === id ? picker.current?.close() : update(chat, { source: id })}>
            <Database size={19} />{name}<span>{chat.source === id ? "Подключена" : "SQLite"}</span>
          </button>)}
        {!Object.keys(health.sources ?? {}).length && <p className="mb-4 text-muted">Сохранённых источников пока нет. Выберите файл SQLite для подключения.</p>}
        {pickerError && <SystemMessage text={pickerError} dismiss={() => setPickerError("")} />}
        <div className="row flex-wrap mt-4 justify-between">
          <div className="row flex-wrap">
            <Button variant="outline" disabled={busy || action.isPending || pickFile.isPending}
              onClick={() => pickFile.mutate()}>
              <Plus size={16} />{pickFile.isPending ? "Проверка…" : "Добавить источник…"}
            </Button>
            <Button variant="ghost" onClick={() => { picker.current?.close(); open("sources") }}>
              Настройки источников
            </Button>
          </div>
          {chat.source && <Button variant="ghost" disabled={busy || action.isPending}
            onClick={() => update(chat, { source: null })}>Отключить базу</Button>}
        </div>
      </div>
    </dialog>
  </div>
}
