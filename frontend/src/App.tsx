import { useRef, useState } from "react"
import { QueryClient, QueryClientProvider, useIsFetching, useQuery, useQueryClient } from "@tanstack/react-query"
import {
  ArrowRight, CalendarDays, ClipboardList, Cpu, Database, Eye, EyeOff, FlaskConical, KeyRound,
  LockKeyhole, LogOut, Menu, PanelsTopLeft, RefreshCw, ScanLine, Server, X,
} from "lucide-react"
import { Api, createApi, useApi, type Health } from "./api"
import { Button, date, Failure, Loading } from "./components/ui"
import { Workspace } from "./Workspace"
import { AuditLog, Inspector } from "./Security"
import { Benchmark, Sources } from "./Reports"
import { Providers } from "./Providers"

const pages = {
  work: ["Рабочая область", PanelsTopLeft, "Задайте вопрос о данных на естественном языке."],
  inspect: ["Инспектор", ScanLine, "Проследите путь запроса от вопроса до локального ответа."],
  audit: ["Журнал аудита", ClipboardList, "Исходящие запросы, их содержимое и статус отправки."],
  sources: ["Источники данных", Database, "Подключение, проверка схемы и содержимое базы."],
  benchmark: ["Тестирование", FlaskConical, "Проверка качества ответов и безопасности трафика."],
  providers: ["LLM-провайдеры", Cpu, "Выбор модели, агрегатора и проверка подключения без данных БД."],
} as const
type Page = keyof typeof pages

function Logo() {
  return <div className="row text-[22px] font-extrabold tracking-tight text-white">
    <img alt="" src="/shield.svg" width="31" height="35" /> PrivacyGate
  </div>
}

function Login({ enter, message }: { enter: (token: string) => void; message: string }) {
  const [visible, setVisible] = useState(false)
  return <main className="grid min-h-dvh bg-white lg:grid-cols-2">
    <div className="cover">
      <Logo />
      <img className="hidden max-h-[50vh] w-full lg:block" src="/gate.svg" alt="" />
      <div className="hidden lg:block">
        <p className="mb-3 text-3xl font-bold tracking-tight">Защищённая аналитика</p>
        <p className="max-w-md leading-6 text-slate-300">Изучайте данные, проверяйте решения политики безопасности и отслеживайте исходящие запросы.</p>
      </div>
    </div>
    <section className="grid place-items-center px-6 py-10">
      <form className="grid w-full max-w-[390px] gap-6" autoComplete="off" onSubmit={e => {
        e.preventDefault()
        const key = e.currentTarget.elements.namedItem("token") as HTMLInputElement
        if (key.value.trim()) enter(key.value.trim())
      }}>
        <div className="tile size-13"><KeyRound size={25} /></div>
        <div><h1>Вход в PrivacyGate</h1>
          <p className="mt-2 text-muted">Введите токен локального оператора.</p>
        </div>
        <div>
          <label htmlFor="token">Токен доступа</label>
          <div className="relative mt-2">
            <input id="token" name="token" type={visible ? "text" : "password"} className="w-full pr-12" required
              autoComplete="off" spellCheck={false} placeholder="Введите токен" pattern=".*\S.*" />
            <Button className="absolute top-0 right-0" variant="ghost" size="icon" type="button"
              onClick={() => setVisible(!visible)} aria-label={visible ? "Скрыть токен" : "Показать токен"}>
              {visible ? <EyeOff /> : <Eye />}
            </Button>
          </div>
        </div>
        {message && <Failure error={new Error(message)} />}
        <Button type="submit">Войти <ArrowRight /></Button>
        <p className="row text-[13px] text-muted"><LockKeyhole size={16} />Токен хранится только в памяти этой вкладки.</p>
      </form>
    </section>
  </main>
}

export function App({ initialToken }: { initialToken?: string }) {
  const [message, setMessage] = useState("")
  const [token, setToken] = useState(initialToken)
  function logout(reason = "") {
    setMessage(reason)
    setToken(undefined)
  }
  if (!token) return <Login message={message} enter={setToken} />
  return <Session token={token} logout={logout} />
}

function Session({ token, logout }: { token: string; logout: (reason?: string) => void }) {
  const [client] = useState(() => new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnWindowFocus: false, networkMode: "always" }, mutations: { networkMode: "always" } },
  }))
  const [api] = useState(() => createApi(token, () => {
    client.clear()
    logout("Доступ запрещён. Проверьте токен.")
  }))
  return <QueryClientProvider client={client}>
    <Api.Provider value={api}><Authenticated logout={() => { api.close(); client.clear(); logout() }} /></Api.Provider>
  </QueryClientProvider>
}

function Authenticated({ logout }: { logout: () => void }) {
  const health = useQuery({ queryKey: ["health"], queryFn: useApi().health, refetchInterval: 60000 })
  if (health.isPending) return <main className="center"><Loading>Проверяем доступ…</Loading></main>
  if (health.isError) return <main className="center">
    <Failure error={health.error} retry={health.refetch} /><Button variant="link" onClick={logout}>Вернуться ко входу</Button>
  </main>
  return <Shell health={health.data} logout={logout} />
}

function Shell({ health, logout }: { health: Health; logout: () => void }) {
  const [page, setPage] = useState<Page>("work")
  const [id, setId] = useState("")
  const [source, setSource] = useState("")
  const drawer = useRef<HTMLDialogElement>(null)
  const main = useRef<HTMLElement>(null)
  const client = useQueryClient()
  const fetching = useIsFetching()
  function open(next: Page) {
    drawer.current?.close()
    setPage(next)
    window.scrollTo(0, 0)
    main.current?.focus({ preventScroll: true })
  }
  function inspect(request: string) {
    setId(request)
    open("inspect")
  }
  const nav = <div className="sidebar">
    <div className="row justify-between px-3"><Logo />
      <button className="lg:hidden" aria-label="Закрыть меню" onClick={() => drawer.current?.close()}><X /></button>
    </div>
    <nav aria-label="Разделы">
      <p className="eyebrow mb-3 px-3 text-slate-400">Консоль оператора</p>
      {(Object.keys(pages) as Page[]).map(key => {
        const [title, Icon] = pages[key]
        return <button key={key} aria-current={page === key ? "page" : undefined}
          onClick={() => { setSource(""); setId(""); open(key) }}><Icon size={19} />{title}</button>
      })}
    </nav>
    <div className="mt-auto">
      <div className="mb-4 border-b border-white/10 px-3 pb-6">
        <p className="row font-semibold"><Server size={17} />{health.provider}{health.model ? ` · ${health.model}` : ""}</p>
        <p className="row mt-2 text-xs text-slate-300">
          <span className={`size-2 rounded-full ${health.connected ? "bg-mint" : "bg-amber-400"}`} />
          {health.connected ? "База подключена" : "Нет связи с базой"}
        </p>
        {typeof health.attempts === "number" && (
          <p className="mt-1 text-xs text-slate-400">Сетевых вызовов: {health.attempts}</p>
        )}
      </div>
      <button onClick={logout}><LogOut size={18} />Выйти</button>
    </div>
  </div>
  return <div className="lg:pl-64">
    <a className="skip" href="#main">К содержимому</a>
    <aside className="fixed inset-y-0 left-0 hidden w-64 lg:block">{nav}</aside>
    <dialog aria-label="Навигация" ref={drawer} onClick={e => { if (e.target === e.currentTarget) drawer.current?.close() }}>{nav}</dialog>
    <header className="row min-h-16 justify-between border-b bg-white px-3 sm:px-8">
      <Button variant="ghost" size="icon" className="lg:hidden" aria-label="Открыть меню" onClick={() => drawer.current?.showModal()}><Menu /></Button>
      <span className="font-extrabold tracking-tight lg:hidden">PrivacyGate</span>
      <span className="hidden items-center gap-2 font-semibold lg:flex"><LockKeyhole size={16} className="text-primary" />Локальный контур</span>
      <div className="row">
        <span className="hidden items-center gap-2 text-[13px] text-muted sm:flex"><CalendarDays size={16} />Опорная дата: {date(health.reference_date)}</span>
        <Button variant="ghost" size="icon" title="Обновить данные" aria-label="Обновить данные"
          disabled={fetching > 0} onClick={() => client.invalidateQueries()}><RefreshCw className={fetching ? "motion-safe:animate-spin" : ""} /></Button>
      </div>
    </header>
    <main id="main" ref={main} tabIndex={-1} className="mx-auto max-w-[1380px] px-4 py-6 outline-none sm:p-8 xl:p-10">
      <h1>{pages[page][0]}</h1>
      <p className="mt-2 mb-6 text-muted">{pages[page][2]}</p>
      <p className="mb-4 text-xs text-muted sm:hidden">Опорная дата: {date(health.reference_date)}</p>
      {page === "work" && <Workspace inspect={inspect} source={name => { setSource(name); open("sources") }} />}
      {page === "inspect" && <Inspector id={id} setId={setId} audit={request => { setId(request); open("audit") }} />}
      {page === "audit" && <AuditLog key={id} request={id} inspect={inspect} />}
      {page === "sources" && <Sources selected={source} />}
      {page === "benchmark" && <Benchmark />}
      {page === "providers" && <Providers />}
    </main>
  </div>
}
