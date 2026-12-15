# PrivacyGate

Интеллектуальный шлюз между корпоративной учётной базой SQLite и языковыми моделями (локальной Ollama и облачными OpenAI-compatible провайдерами/агрегаторами).

## Возможности

- **Детерминированное локальное ядро (`crates/engine`)**: read-only доступ к SQLite, расчёты на `rust_decimal`, Entity Resolver для русского языка (падежи, ё/е, телефоны, инициалы, дубли), `DisclosureGuard` (`min_group`, концентрация, защита от вычитания).
- **Единый шлюз (`crates/gateway`)**: `ValidatedPayload` с побайтовой проверкой перед отправкой, SSRF/DNS-rebinding защита, запрет редиректов и прокси, pre-send JSONL-аудит (`.private/audit.jsonl` и `.private/policy.jsonl`).
- **Реестр провайдеров (P0/P1/P2)**: `MockProvider`, `Ollama` (`http://127.0.0.1:11434/v1`), `OpenAI`, `OpenRouter`, `Vibecode.moe`, российские API-агрегаторы (`ProxyAPI`, `AITUNNEL`, `Polza.AI`, `RouterAI`, `GPTunneL`, `GenAPI`, `VseGPT`, `LLMLink`, `НейроГейт`) и `Custom OpenAI-Compatible API` (с подтверждением администратора).
- **Локальный сервер (`src/`) и UI (`frontend/`)**: Axum API + React/TypeScript/Tailwind/Recharts, смена провайдера и модели без пересборки, Инспектор безопасности, Журнал аудита и Тестирование.

## Требования

- Rust (edition 2024, `cargo`, `rustfmt`, `clippy`)
- Node.js 24+ и `npm`
- Для локальной LLM: Ollama (`http://127.0.0.1:11434`, например `qwen3:8b`)
- Архив/база заказчика в `.private/uchebnye-dannye/company.sqlite` (исключена из Git)

## Установка и запуск

```powershell
# 1. Установка зависимостей и распаковка локальных данных
.\scripts\setup.ps1

# 2. Сборка frontend и запуск сервера (MockProvider по умолчанию)
.\scripts\dev.ps1
```

Пример запуска с локальной Ollama (`qwen3:8b`):

```powershell
$env:PRIVACYGATE_TOKEN = "local-operator-token-24chars"
$env:CLOUD_PROVIDER = "ollama"
$env:CLOUD_MODEL = "qwen3:8b"
$env:CLOUD_BASE_URL = "http://127.0.0.1:11434/v1"
.\scripts\dev.ps1
```

Сервер доступен на `http://127.0.0.1:8787`.

## Тестирование

```powershell
# Полная проверка Rust (fmt, clippy, unit-тесты) и frontend (Vitest)
.\scripts\test.ps1

# Сборка frontend и E2E Playwright
npm --prefix frontend run build
npm --prefix frontend run test:e2e

# Независимая приёмка Argus (требует запущенный сервер и PRIVACYGATE_TOKEN)
node --no-warnings scripts/argus.mjs --oracle
node --no-warnings scripts/argus.mjs --api
```
