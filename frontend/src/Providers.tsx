import { useEffect, useState } from "react"
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import { CheckCircle2, Play, RefreshCw, ShieldAlert, ShieldCheck } from "lucide-react"
import { useApi, type ProviderProfile } from "./api"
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

  useEffect(() => {
    if (!state.data || providerId) return
    const { active } = state.data
    setProviderId(active.provider)
    setModel(active.model)
    setBaseUrl(active.base_url)
    setTimeoutSecs(active.timeout_secs)
    setRetries(active.retries)
    setTempZero(active.temperature_zero)
  }, [state.data, providerId])

  const selected = state.data?.registry.find(p => p.id === providerId)

  function pickProvider(id: string) {
    fetchModels.reset()
    testConn.reset()
    setCustomApproved(false)
    setProviderId(id)
    if (id === "polza") setRetries(0)
    setApiKey("")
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
      }, state.data!.active.revision),
    onSuccess: async () => {
      fetchModels.reset()
      testConn.reset()
      setApiKey("")
      await Promise.all(["providers", "health"].map(key => client.invalidateQueries({ queryKey: [key] })))
      onConnected?.()
    },
  })

  const refresh = () => client.invalidateQueries({ queryKey: ["providers"] })
  const testConn = useMutation({ mutationFn: api.testProvider, onSettled: refresh })
  const fetchModels = useMutation({ mutationFn: api.providerModels, onSettled: refresh })

  if (state.isPending) return <Loading />
  if (state.isError) return <Failure error={state.error} retry={state.refetch} />

  const { active, registry } = state.data
  const current = active.provider === providerId && active.base_url === baseUrl.trim().replace(/\/+$/, "")
  const models = current && fetchModels.variables === active.revision && fetchModels.data?.provider === providerId
    && fetchModels.data.base_url === active.base_url ? fetchModels.data.models : selected?.supported_models ?? []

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
        <label htmlFor="model-input">Идентификатор модели</label>
        <div className="row model-field">
          <input id="model-input" className="w-full" value={model} onChange={e => setModel(e.target.value)}
            list="model-suggestions" placeholder="Например: qwen3:8b или gpt-4.1-mini" />
          <datalist id="model-suggestions">
            {models.map(m => (
              <option key={m} value={m} />
            ))}
          </datalist>
          {selected?.supports_models_endpoint && (
            <Button type="button" variant="outline" disabled={!current || save.isPending || fetchModels.isPending}
              onClick={() => fetchModels.mutate(active.revision)}>
              <RefreshCw className={fetchModels.isPending ? "motion-safe:animate-spin" : ""} />Список
            </Button>
          )}
        </div>
      </div>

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
            onChange={e => setApiKey(e.target.value)} placeholder={current && active.has_api_key && active.model === model && state.data?.persistent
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
          <p><strong>Совместимость</strong> · {compatLabel[selected.compatibility_status]} · JSON Schema: {selected.supports_json_schema && (providerId !== "polza" || model === selected.default_model) ? "да" : "fallback json_object"} · Tool Calling: {selected.supports_tool_calling ? "да" : "нет"}</p>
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

      {!current && <p className="text-sm">После подключения можно загрузить список моделей и проверить соединение.</p>}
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
