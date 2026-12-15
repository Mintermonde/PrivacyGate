import { useEffect, useState } from "react"
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import { CheckCircle2, Cpu, KeyRound, Play, RefreshCw, ShieldAlert, ShieldCheck } from "lucide-react"
import { useApi, type ProviderProfile } from "./api"
import { Button, Card, Failure, Loading } from "./components/ui"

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

export function Providers() {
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
    onSuccess: () => {
      fetchModels.reset()
      testConn.reset()
      setApiKey("")
      client.invalidateQueries({ queryKey: ["providers"] })
      client.invalidateQueries({ queryKey: ["health"] })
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

  return <div className="stack">
    <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
      <Card><span className="text-xs text-muted">Активный провайдер</span><strong>{active.display_name}</strong></Card>
      <Card><span className="text-xs text-muted">Активная модель</span><strong>{active.model}</strong></Card>
      <Card><span className="text-xs text-muted">Сетевые вызовы</span><strong>{active.attempts}</strong></Card>
      <Card><span className="text-xs text-muted">API-ключ</span><strong>{active.has_api_key ? "Задан" : "Не задан"}</strong></Card>
    </div>

    <Card>
      <h2><Cpu />Настройка активного провайдера</h2>
      <div className="grid gap-4 md:grid-cols-2">
        <div>
          <label htmlFor="provider-select">Провайдер / агрегатор</label>
          <select id="provider-select" className="mt-2 w-full" value={providerId}
            onChange={e => pickProvider(e.target.value)}>
            {registry.map(p => (
              <option key={p.id} value={p.id}>
                [{p.priority}] {p.display_name}
              </option>
            ))}
          </select>
        </div>

        <div>
          <label htmlFor="model-input">Идентификатор модели</label>
          <div className="row mt-2">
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
          <div className="md:col-span-2 grid gap-3 rounded-lg border p-3">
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
          <div>
            <label htmlFor="api-key-input"><KeyRound size={15} className="inline mr-1" />API-ключ (только запись, в UI не возвращается)</label>
            <input id="api-key-input" type="password" className="mt-2 w-full" value={apiKey}
              autoComplete="off" spellCheck={false}
              onChange={e => setApiKey(e.target.value)} placeholder="Введите ключ провайдера" />
          </div>
        )}

        <div className="grid grid-cols-2 gap-3">
          <div>
            <label htmlFor="timeout-input">Таймаут (сек)</label>
            <input id="timeout-input" type="number" min={1} max={selected?.max_timeout_secs ?? 60}
              className="mt-2 w-full" value={timeoutSecs} onChange={e => setTimeoutSecs(Number(e.target.value))} />
          </div>
          <div>
            <label htmlFor="retries-input">Повторы (0–2)</label>
            <input id="retries-input" type="number" min={0} max={2}
              className="mt-2 w-full" value={retries} onChange={e => setRetries(Number(e.target.value))} />
          </div>
        </div>

        <label className="row text-sm font-normal md:col-span-2">
          <input type="checkbox" checked={tempZero} onChange={e => setTempZero(e.target.checked)} />
          Детерминированная генерация (temperature = 0)
        </label>
      </div>

      {selected && (
        <div className="rounded-lg bg-slate-50 p-3 text-sm grid gap-1">
          <p><strong>Base URL:</strong> {providerId === "custom" ? (baseUrl || "не задан") : selected.base_url}</p>
          <p><strong>Совместимость:</strong> {compatLabel[selected.compatibility_status]} · JSON Schema: {selected.supports_json_schema ? "да" : "fallback json_object"} · Tool Calling: {selected.supports_tool_calling ? "да" : "нет"}</p>
          <p className="row">
            {selected.retention_policy !== "local_only"
              ? <ShieldAlert size={16} className="text-amber-600" />
              : <ShieldCheck size={16} className="text-primary" />}
            <span><strong>Хранение данных:</strong> {retentionLabel[selected.retention_policy]} — {selected.privacy_notes}</span>
          </p>
        </div>
      )}

      <div className="row flex-wrap">
        <Button type="button" disabled={save.isPending} onClick={() => save.mutate()}>
          Применить без пересборки
        </Button>
        <Button type="button" variant="outline" disabled={!current || model.trim() !== active.model || save.isPending || testConn.isPending} onClick={() => testConn.mutate(active.revision)}>
          <Play />Проверить подключение (без данных БД)
        </Button>
      </div>

      {!current && <p className="text-sm">Примените настройки, чтобы загрузить список моделей и проверить подключение.</p>}
      {save.isError && <Failure error={save.error} />}
      {save.isSuccess && <p className="row text-sm text-emerald-700"><CheckCircle2 size={16} />Провайдер и модель обновлены.</p>}
      {fetchModels.isError && <Failure error={fetchModels.error} />}
      {testConn.isError && <Failure error={testConn.error} />}
      {current && testConn.variables === active.revision && testConn.data && (
        <div className="rounded-lg border border-emerald-200 bg-emerald-50 p-3 text-sm text-emerald-950">
          {testConn.data.message} Провайдер: <strong>{testConn.data.provider}</strong> ({testConn.data.model}),
          задержка: <strong>{testConn.data.latency_ms} мс</strong>
          {testConn.data.prompt_tokens != null && `, токены: ${testConn.data.prompt_tokens} вх / ${testConn.data.completion_tokens ?? 0} вых`}.
        </div>
      )}
    </Card>
  </div>
}
