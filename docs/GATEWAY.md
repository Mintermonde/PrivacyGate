# Шлюз PrivacyGate (Iteration 04)

`Gateway::from_env()` по умолчанию использует `CLOUD_PROVIDER=mock`. Смена провайдера и модели возможна как через переменные окружения (`.env.example`), так и в runtime через UI («LLM-провайдеры») и эндпоинты `/api/providers*` без пересборки.

## Поддерживаемые провайдеры и реестр (`crates/gateway/src/registry.rs`)

| ID | Название | Приоритет | Base URL | Политика хранения |
|---|---|---|---|---|
| `mock` | MockProvider | P0 | `mock://local` | Только локально (без сети) |
| `ollama` | Ollama (loopback) | P0 | `http://127.0.0.1:11434/v1` | Только локально (`reasoning_effort: "none"`) |
| `openai` | OpenAI | P0 | `https://api.openai.com/v1` | `store:false`, обучение отключено по API |
| `openrouter` | OpenRouter | P0 | `https://openrouter.ai/api/v1` | Требуется ZDR/opt-out в кабинете |
| `vibecode` | Vibecode.moe | P0 | `https://vibecode.moe/v1` | Неизвестно (без гарантий хранения) |
| `proxyapi` | ProxyAPI | P1 | `https://api.proxyapi.ru/v1` | Неизвестно |
| `aitunnel` | AITUNNEL | P1 | `https://api.aitunnel.ru/v1` | Неизвестно |
| `polza` | Polza.AI | P1 | `https://polza.ai/api/v1` | Неизвестно |
| `routerai` | RouterAI | P1 | `https://routerai.ru/api/v1` | Неизвестно |
| `gptunnel` | GPTunneL | P1 | `https://gptunnel.ru/v1` | Неизвестно |
| `genapi` | GenAPI | P1 | `https://proxy.gen-api.ru/v1` | Неизвестно |
| `vsegpt` | VseGPT | P1 | `https://api.vsegpt.ru/v1` | Неизвестно |
| `llmlink` | LLMLink | P1 | `https://api.llmapi.ai/v1` | Неизвестно |
| `neurongate` | НейроГейт (NeuronGate) | P1 | `https://neurongate.net/v1` | Неизвестно |
| `custom` | Custom OpenAI-Compatible | P2 | задаётся администратором | Неизвестно (требуется подтверждение) |

## Безопасность и Outbound Firewall

- Единый адаптер `OpenAiCompatible` (`crates/gateway/src/provider.rs`) работает для всех реальных провайдеров.
- **SSRF / DNS rebinding / редиректы:** облачные сервисы обязаны использовать `https://`, хост из allowlist (или публичный не-приватный IP после DNS-проверки для `custom` с `custom_admin_approved=true`), отключены системные прокси (`no_proxy()`) и редиректы (`Policy::none()`), IP фиксируется через `resolve_to_addrs`. HTTP разрешён исключительно для loopback Ollama (`127.0.0.1` / `localhost` / `[::1]`).
- **ValidatedPayload (`crates/gateway/src/privacy.rs`):** побайтовая проверка всего исходящего JSON-тела. Допускаются только закрытый словарь операций, безопасные структурные флаги (`ctx:periods=...;filter=...;count=...`), фиксированные инструкции и строгая JSON-схема (`json_schema` или `json_object`).
- **Аудит:** `.private/audit.jsonl` (SHA-256 и полное тело каждой сетевой попытки до отправки; ошибка записи блокирует отправку) и `.private/policy.jsonl` (отказы политики). API-ключи хранятся в `SecretString` и никогда не попадают в UI и журналы.
- **Без скрытого fallback на Mock:** при ошибке реального провайдера запрос не перенаправляется в `MockProvider`; система фиксирует предупреждение и выполняет детерминированное локальное оформление.
