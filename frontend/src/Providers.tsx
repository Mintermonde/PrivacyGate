import { useEffect, useMemo, useState } from "react"
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import { CheckCircle2, Play, RefreshCw, Search, ShieldAlert, ShieldCheck } from "lucide-react"
import { useApi, type CatalogEntry, type ProviderProfile, type RoutingOptions, type SupportLevel } from "./api"
import { Button, Failure, Loading } from "./components/ui"

const retentionLabel: Record<ProviderProfile["retention_policy"], string> = {
  local_only: "Локальный профиль",
  zero_data_retention: "Zero Data Retention",
  opt_out_supported: "Условия не подтверждены",
  unknown: "Неизвестно — без гарантий хранения",
}

const compatLabel: Record<ProviderProfile["compatibility_status"], string> = {
  verified: "Проверен в работе",
  contract_tested: "Локальные контрактные тесты; реальный API не проверен",
  configured_unverified: "Настроен, не проверен",
}

const DEFAULT_ROUTING: RoutingOptions = {
  only_providers: [],
  allow_fallbacks: false,
  price_limit_enabled: true,
  max_prompt_rub: 20,
  max_completion_rub: 120,
  max_request_rub: 0,
  data_residency_ru: false,
}

function structuredBadge(schema: SupportLevel | undefined, jsonObj: SupportLevel | undefined, known: boolean) {
  if (!known) return "неизвестно (нужен список или строгий fallback)"
  if (schema === "supported") return "JSON Schema подтверждён"
  if (schema === "unsupported" && jsonObj === "unsupported") return "не поддерживается (отклонён)"
  if (jsonObj === "supported") return "только json_object (строгая локальная проверка)"
  return "неизвестно (применяется json_object)"
}

function formatPrice(p?: string | null, c?: string | null) {
  if (!p && !c) return null
  const fmt = (v?: string | null) => v ? Number(v).toFixed(2).replace(/\.00$/, "") : "?"
  return `${fmt(p)} / ${fmt(c)} ₽ за 1М`
}

export function Providers({ onConnected }: { onConnected?: () => void }) {
  const api = useApi()
  const client = useQueryClient()
  const state = useQuery({ queryKey: ["providers"], queryFn: api.providers })
  const [providerId, setProviderId] = useState("")
  const [model, setModel] = useState("")
  const [baseUrl, setBaseUrl] = useState("")
  const [apiKey, setApiKey] = useState("")
  const [timeoutSecs, setTimeoutSecs] = useState(20)
  const [retries, setRetries] = useState(0)
  const [tempZero, setTempZero] = useState(true)
  const [customApproved, setCustomApproved] = useState(false)
  const [catalogSearch, setCatalogSearch] = useState("")
  const [showCatalog, setShowCatalog] = useState(false)
  const [routing, setRouting] = useState<RoutingOptions>(DEFAULT_ROUTING)

  useEffect(() => {
    if (!state.data || providerId) return
    const { active } = state.data
    setProviderId(active.provider)
    setModel(active.model)
    setBaseUrl(active.base_url)
    setTimeoutSecs(active.timeout_secs)
    setRetries(active.retries)
    setTempZero(active.temperature_zero)
    setRouting(active.routing ?? DEFAULT_ROUTING)
  }, [state.data, providerId])

  const selected = state.data?.registry.find(p => p.id === providerId)

  function pickProvider(id: string) {
    fetchModels.reset()
    testConn.reset()
    setCustomApproved(false)
    setCatalogSearch("")
    setProviderId(id)
    if (id === "polza") setRetries(0)
    setApiKey("")
    setRouting(DEFAULT_ROUTING)
    const profile = state.data?.registry.find(p => p.id === id)
    if (profile) {
      setModel(profile.default_model)
      setBaseUrl(profile.base_url)
      setTimeoutSecs(profile.default_timeout_secs)
    }
  }

  const save = useMutation({
    mutationFn: () =>
      api.selectProvider({
        provider_id: providerId,
        base_url: providerId === "custom" ? baseUrl.trim() : undefined,
        model: model.trim() || undefined,
        api_key: apiKey.trim() || undefined,
        timeout_secs: timeoutSecs,
        retries,
        temperature_zero: tempZero,
        custom_admin_approved: customApproved,
        routing: providerId === "polza" ? routing : undefined,
      }, state.data!.active.revision),
    onSuccess: async () => {
      testConn.reset()
      setApiKey("")
      await Promise.all(["providers", "health"].map(key => client.invalidateQueries({ queryKey: [key] })))
      onConnected?.()
    },
  })

  const refresh = () => client.invalidateQueries({ queryKey: ["providers"] })
  const testConn = useMutation({ mutationFn: api.testProvider, onSettled: refresh })
  const fetchModels = useMutation({
    mutationFn: (rev: string) => api.providerModels(rev, providerId),
    onSuccess: () => { setShowCatalog(true); void refresh() },
    onSettled: refresh,
  })

  const current = !!state.data && state.data.active.provider === providerId
    && state.data.active.base_url === baseUrl.trim().replace(/\/+$/, "")

  const catalogEntries = useMemo<CatalogEntry[]>(() => {
    if (fetchModels.data?.provider === providerId && fetchModels.data.catalog?.length) {
      return fetchModels.data.catalog
    }
    if (providerId === "polza" && state.data?.polza_catalog?.length) {
      return state.data.polza_catalog
    }
    if (current && state.data?.catalog?.length) {
      return state.data.catalog
    }
    return (selected?.supported_models ?? []).map(id => ({
      id,
      name: id,
      curated: true,
      max_tokens: providerId === "ollama" || providerId === "polza",
      max_completion_tokens: providerId !== "ollama" && providerId !== "polza",
      temperature: true,
      json_schema: selected?.supports_json_schema ? "supported" : "unknown",
      json_object: selected?.supports_json_mode ? "supported" : "unknown",
      reasoning: false,
      reasoning_efforts: [],
      routes: [],
    }))
  }, [fetchModels.data, providerId, state.data?.polza_catalog, state.data?.catalog, current, selected])

  const filteredCatalog = useMemo(() => {
    const q = catalogSearch.trim().toLowerCase()
    const list = q
      ? catalogEntries.filter(e => e.id.toLowerCase().includes(q) || e.name.toLowerCase().includes(q))
      : catalogEntries
    return list.slice(0, 50)
  }, [catalogEntries, catalogSearch])

  const currentEntry = useMemo(
    () => catalogEntries.find(e => e.id === model.trim()),
    [catalogEntries, model],
  )
  const selectedRoute = routing.only_providers[0] ?? ""
  const activeRouteInfo = currentEntry?.routes.find(r => r.name === selectedRoute)
  const effectivePromptCost = activeRouteInfo?.prompt_per_million ?? currentEntry?.prompt_per_million
  const effectiveCompletionCost = activeRouteInfo?.completion_per_million ?? currentEntry?.completion_per_million
  const priceExceeded = providerId === "polza" && routing.price_limit_enabled && (
    (effectivePromptCost != null && Number(effectivePromptCost) > routing.max_prompt_rub)
    || (effectiveCompletionCost != null && Number(effectiveCompletionCost) > routing.max_completion_rub)
  )

  if (state.isPending) return <Loading />
  if (state.isError) return <Failure error={state.error} retry={state.refetch} />

  const { active, registry } = state.data
  const canFetchModels = !!selected?.supports_models_endpoint
    && ((providerId === "polza") || current)
    && !save.isPending && !fetchModels.isPending

  return <div className="providers">
    {state.data?.restore_failed && <p role="alert" className="system-message">Не удалось восстановить часть подключений. Проверьте доступность провайдеров и учётную запись Windows. Сохранённые профили остались на диске.</p>}
    <section>
      <h2>Подключение</h2>
      <div className="setting-line">
        <span>Активная модель<small>{active.display_name} · Сетевых вызовов за сеанс — {active.attempts ?? 0}</small></span>
        <strong>{active.model}</strong>
      </div>
      <div className="setting-line">
        <span>API-ключ<small>{state.data.persistent
          ? "Профили и ключи защищены учётной записью Windows"
          : "Подключения доступны до остановки сервера"}</small></span>
        <span>{active.has_api_key ? "Задан" : "Не задан"}</span>
      </div>
    </section>
    <section>
      <h2>Параметры модели</h2>
      <div className="setting-line">
        <label htmlFor="provider-select">Провайдер / агрегатор</label>
        <select id="provider-select" className="mt-2 w-full" value={providerId}
          onChange={e => pickProvider(e.target.value)}>
          {registry.map(p => (
            <option key={p.id} value={p.id}>
              {p.display_name}
            </option>
          ))}
        </select>
      </div>

      <div className="setting-line">
        <label htmlFor="model-input">Идентификатор модели<small>Введите вручную или выберите из каталога ({catalogEntries.length})</small></label>
        <div className="row model-field">
          <input id="model-input" className="w-full" value={model} onChange={e => {
            setModel(e.target.value)
            setRouting(r => ({ ...r, only_providers: [] }))
          }} list="model-suggestions" placeholder="Например: qwen3:8b, z-ai/glm-5.3-flash" />
          <datalist id="model-suggestions">
            {catalogEntries.map(m => (
              <option key={m.id} value={m.id}>{m.name !== m.id ? m.name : undefined}</option>
            ))}
          </datalist>
          {selected?.supports_models_endpoint && (
            <Button type="button" variant="outline" className="shrink-0 whitespace-nowrap"
              disabled={!canFetchModels} onClick={() => fetchModels.mutate(active.revision)}>
              <RefreshCw className={fetchModels.isPending ? "motion-safe:animate-spin" : ""} />Список
            </Button>
          )}
        </div>
      </div>

      {(catalogEntries.length > 0 || showCatalog) && (
        <div className="py-2">
          <div className="row justify-between text-xs text-muted">
            <button type="button" className="underline hover:text-ink" onClick={() => setShowCatalog(v => !v)}>
              {showCatalog ? "Скрыть каталог моделей" : `Выбрать из каталога (${catalogEntries.length})`}
            </button>
            {fetchModels.isSuccess && <span>Загружено моделей: {fetchModels.data?.models.length ?? catalogEntries.length}</span>}
          </div>
          {showCatalog && (
            <div className="mt-2 grid gap-2 rounded-lg border border-black/10 p-2 dark:border-white/15">
              <div className="relative">
                <Search size={15} className="absolute top-2.5 left-2.5 text-muted" />
                <input aria-label="Поиск модели в каталоге" type="search" className="w-full pl-8 text-xs"
                  value={catalogSearch} onChange={e => setCatalogSearch(e.target.value)}
                  placeholder="Поиск по названию или ID (например: glm, gemini, deepseek)" />
              </div>
              {filteredCatalog.length === 0
                ? <p className="p-2 text-xs text-muted">Совпадений не найдено. Можно ввести точный ID модели вручную выше.</p>
                : <div className="grid max-h-56 gap-1 overflow-y-auto">
                  {filteredCatalog.map(entry => {
                    const price = formatPrice(entry.prompt_per_million, entry.completion_per_million)
                    const incompatible = entry.json_schema === "unsupported" && entry.json_object === "unsupported"
                    return (
                      <button key={entry.id} type="button" disabled={incompatible}
                        onClick={() => {
                          setModel(entry.id)
                          setRouting(r => ({ ...r, only_providers: [] }))
                        }}
                        className={`flex items-center justify-between gap-2 rounded-md px-2 py-1.5 text-left text-xs transition hover:bg-black/5 dark:hover:bg-white/10 ${model === entry.id ? "font-semibold ring-1 ring-primary" : ""} ${incompatible ? "opacity-50" : ""}`}>
                        <span className="min-w-0 truncate">
                          <span className="block truncate">{entry.name}</span>
                          <span className="text-[11px] text-muted">{entry.id}</span>
                        </span>
                        <span className="shrink-0 text-right text-[11px] text-muted">
                          {price && <span className="block">{price}</span>}
                          <span>{entry.json_schema === "supported" ? "JSON Schema" : incompatible ? "Несовместима" : entry.json_object === "supported" ? "json_object" : "Неизв."}</span>
                        </span>
                      </button>
                    )
                  })}
                </div>}
            </div>
          )}
        </div>
      )}

      {providerId === "polza" && (
        <>
          <div className="setting-line">
            <label htmlFor="route-select">Маршрут поставщика<small>Без скрытой смены поставщика (allow_fallbacks)</small></label>
            <select id="route-select" className="mt-2 w-full" value={selectedRoute}
              onChange={e => setRouting(r => ({ ...r, only_providers: e.target.value ? [e.target.value] : [] }))}>
              <option value="">Авто (официальные совместимые маршруты)</option>
              {(currentEntry?.routes ?? []).map(r => (
                <option key={r.name} value={r.name}>
                  {r.name} · {formatPrice(r.prompt_per_million, r.completion_per_million) ?? "цена н/д"} · {r.json_schema === "supported" ? "Schema" : r.json_object === "supported" ? "JSON" : "нет JSON"}{r.is_unofficial ? " · неофиц." : ""}{r.is_fz152_compliant ? " · ФЗ-152" : ""}
                </option>
              ))}
            </select>
          </div>
          <label className="setting-line">
            <span>Лимит стоимости max_price<small>Единицы Polza: ₽ за 1М токенов и ₽ за запрос</small></span>
            <input className="switch" type="checkbox" checked={routing.price_limit_enabled}
              onChange={e => setRouting(r => ({ ...r, price_limit_enabled: e.target.checked }))} />
          </label>
          {routing.price_limit_enabled && (
            <div className="grid grid-cols-3 gap-2 py-2 text-xs">
              <label>Вход ₽/1М
                <input aria-label="Макс. цена входа ₽/1М" type="number" min={0} max={10000} className="mt-1 w-full"
                  value={routing.max_prompt_rub} onChange={e => setRouting(r => ({ ...r, max_prompt_rub: Math.max(0, Number(e.target.value) || 0) }))} />
              </label>
              <label>Выход ₽/1М
                <input aria-label="Макс. цена выхода ₽/1М" type="number" min={0} max={10000} className="mt-1 w-full"
                  value={routing.max_completion_rub} onChange={e => setRouting(r => ({ ...r, max_completion_rub: Math.max(0, Number(e.target.value) || 0) }))} />
              </label>
              <label>Запрос ₽
                <input aria-label="Макс. цена запроса ₽" type="number" min={0} max={1000} className="mt-1 w-full"
                  value={routing.max_request_rub} onChange={e => setRouting(r => ({ ...r, max_request_rub: Math.max(0, Number(e.target.value) || 0) }))} />
              </label>
            </div>
          )}
          <label className="setting-line">
            <span>Резервные маршруты Polza<small>Запрещены по умолчанию (allow_fallbacks)</small></span>
            <input className="switch" type="checkbox" checked={routing.allow_fallbacks}
              onChange={e => setRouting(r => ({ ...r, allow_fallbacks: e.target.checked }))} />
          </label>
          <label className="setting-line">
            <span>Обработка в РФ (data_residency=ru)<small>Требовать маршруты РФ при наличии</small></span>
            <input className="switch" type="checkbox" checked={routing.data_residency_ru}
              onChange={e => setRouting(r => ({ ...r, data_residency_ru: e.target.checked }))} />
          </label>
        </>
      )}

      {providerId === "custom" && (
        <div className="grid gap-3 py-3">
          <div>
            <label htmlFor="custom-url">HTTPS Base URL (только корпоративный OpenAI-compatible endpoint)</label>
            <input id="custom-url" className="mt-2 w-full" value={baseUrl}
              onChange={e => setBaseUrl(e.target.value)} placeholder="https://llm.company.example/v1" />
          </div>
          <label className="row text-sm font-normal">
            <input type="checkbox" checked={customApproved} onChange={e => setCustomApproved(e.target.checked)} />
            Подтверждаю адрес. Требуется отдельное разрешение администратора на сервере.
          </label>
        </div>
      )}

      {selected?.requires_api_key && (
        <div className="setting-line">
          <label htmlFor="api-key-input">API-ключ<small>После сохранения ключ не отображается</small></label>
          <input id="api-key-input" type="password" className="mt-2 w-full" value={apiKey}
            autoComplete="off" spellCheck={false}
            onChange={e => setApiKey(e.target.value)} placeholder={active.provider === providerId && active.has_api_key && state.data?.persistent
              ? "Оставьте пустым, чтобы использовать сохранённый ключ" : "Введите ключ провайдера"} />
        </div>
      )}

      <div className="setting-line">
        <label htmlFor="timeout-input">Время ожидания, с</label>
        <input id="timeout-input" type="number" min={1} max={selected?.max_timeout_secs ?? 60}
          className="mt-2 w-full" value={timeoutSecs} onChange={e => setTimeoutSecs(Number(e.target.value))} />
      </div>
      <div className="setting-line">
        <label htmlFor="retries-input">Повторные попытки<small>{providerId === "polza" ? "Для Polza.AI отключены" : "От 0 до 2 при ошибке соединения"}</small></label>
        <input id="retries-input" type="number" min={0} max={2} disabled={providerId === "polza"}
          className="mt-2 w-full" value={retries} onChange={e => setRetries(Number(e.target.value))} />
      </div>
      <label className="setting-line">
        <span>Детерминированная генерация<small>Использовать температуру 0</small></span>
        <input className="switch" type="checkbox" checked={tempZero} onChange={e => setTempZero(e.target.checked)} />
      </label>
    </section>
    <section>
      {selected && (
        <div className="provider-details">
          <p><strong>Адрес</strong> · {providerId === "custom" ? (baseUrl || "не задан") : selected.base_url}</p>
          <p><strong>Совместимость</strong> · {compatLabel[selected.compatibility_status]} · Структурированный вывод:{" "}
            {structuredBadge(
              activeRouteInfo?.json_schema ?? currentEntry?.json_schema,
              activeRouteInfo?.json_object ?? currentEntry?.json_object,
              !!currentEntry,
            )} · Tool Calling: {selected.supports_tool_calling ? "да" : "нет"}</p>
          {(effectivePromptCost || effectiveCompletionCost) && (
            <p><strong>Стоимость в каталоге</strong> · {formatPrice(effectivePromptCost, effectiveCompletionCost)} (вх / вых){current && active.active_routes?.length ? ` · Активный маршрут: ${active.active_routes.join(", ")}` : ""}</p>
          )}
          {priceExceeded && (
            <p className="text-amber-600"><strong>Внимание:</strong> цена выбранной модели/маршрута выше лимита max_price ({routing.max_prompt_rub}/{routing.max_completion_rub} ₽/1М). Поднимите лимит вручную или выберите более дешёвый маршрут.</p>
          )}
          <p className="row">
            {selected.retention_policy !== "local_only"
              ? <ShieldAlert size={16} className="text-amber-600" />
              : <ShieldCheck size={16} className="text-primary" />}
            <span><strong>Хранение данных</strong> · {retentionLabel[selected.retention_policy]} — {selected.privacy_notes}</span>
          </p>
        </div>
      )}

      <div className="row flex-wrap justify-end">
        <Button type="button" disabled={save.isPending} onClick={() => save.mutate()}>
          Подключить нейросеть
        </Button>
        <Button type="button" variant="outline" disabled={!current || model.trim() !== active.model || save.isPending || testConn.isPending} onClick={() => testConn.mutate(active.revision)}>
          <Play />{providerId === "polza" ? "Проверить подключение (1 платный запрос без данных БД)" : "Проверить подключение (без данных БД)"}
        </Button>
      </div>

      {!current && providerId !== "polza" && <p className="text-sm">После подключения можно загрузить список моделей и проверить соединение.</p>}
      {!current && providerId === "polza" && <p className="text-sm">Список моделей Polza.AI можно загрузить без ключа (бесплатно); для проверки генерации сначала нажмите «Подключить нейросеть».</p>}
      {save.isError && <Failure error={save.error} />}
      {save.isSuccess && <p className="row text-sm text-emerald-700"><CheckCircle2 size={16} />Провайдер и модель обновлены.</p>}
      {fetchModels.isError && <Failure error={fetchModels.error} />}
      {testConn.isError && <Failure error={testConn.error} />}
      {current && testConn.variables === active.revision && testConn.data && (
        <div className="rounded-lg border border-emerald-200 bg-emerald-50 p-3 text-sm text-emerald-950">
          {testConn.data.message} Провайдер: <strong>{testConn.data.provider}</strong> ({testConn.data.model}),
          задержка: <strong>{testConn.data.latency_ms} мс</strong>
          {testConn.data.prompt_tokens != null && `, токены: ${testConn.data.prompt_tokens} вх / ${testConn.data.completion_tokens ?? 0} вых`}.
          {providerId === "polza" && (testConn.data.cost_rub != null ? ` Стоимость: ${testConn.data.cost_rub} ₽.` : " Стоимость не получена. Сверьте списание в Polza.AI.")}
        </div>
      )}
    </section>
  </div>
}
