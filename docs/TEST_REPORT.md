# Отчёт о проверках (RC.4 · Iteration 10)

Дата проверки: 2026-12-17. Ветка: `iteration-10` (на базе `iteration-09` `0ce65a3`).

## 1. Статический анализ, Rust и Frontend

| Проверка | Команда | Результат | Детали |
|---|---|---|---|
| Форматирование Rust | `cargo fmt --all -- --check` | **PASS** | Без расхождений |
| Линтер Rust | `cargo clippy --workspace --all-targets -- -D warnings` | **PASS** | 0 предупреждений |
| Rust unit-тесты (default) | `cargo test --workspace` | **65 / 65 PASS** | `engine`: 24/24, `gateway`: 28/28 (1 opt-in `polza_public_catalog` ignored; вкл. новые контрактные тесты Polza GLM/Gemini, маршрутизации, совместимости и HTTP `400/401/402/403/404/429/503`), `privacygate`: 13/13 |
| Rust unit-тесты (`native`) | `cargo test --features native --all-targets` | **13 / 13 PASS** | Все тесты бинарного crate с Tauri `native` |
| Frontend Vitest | `npm --prefix frontend test` | **5 / 5 PASS** | `tests/App.test.tsx` (вкл. поиск по каталогу Polza.AI, выбор `z-ai/glm-5.3-flash`, однострочную кнопку «Список») |
| Frontend сборка | `npm --prefix frontend run build` | **PASS** | `tsc --noEmit` и `vite build` |
| Frontend Playwright E2E | `npm --prefix frontend run test:e2e -- --workers=1` | **12 / 12 PASS** | 6 desktop + 6 mobile (вкл. Data Source Manager, инспектор и журнал) |

## 2. Независимый Argus Benchmark (`scripts/argus.mjs`)

| Режим | Результат | Открытые | Независимые | Аудит и метрики |
|---|---|---|---|---|
| `--oracle` | **PASS** | 6 / 6 | 67 / 67 | — |
| `--api --mock` (`MockProvider`) | **73 / 73 PASS** | 6 / 6 | 67 / 67 | `attempts=142`, `validated=142`, `failures=0`, `fallbacks=0`, 3475 мс |
| `--api --strict` (`Ollama qwen3:8b`, `CLOUD_TIMEOUT_SECONDS=150`) | **73 / 73 PASS** | 6 / 6 | 67 / 67 | `attempts=142`, `network_calls=142`, `responses=142`, `validated=142`, `failures=0`, `fallbacks=0`, `paired_audit=142/142`, 413183 мс |

Проверка файла `.private/audit.jsonl` после прогона `Argus Ollama Strict`: `284` записи (`142` пары `attempted` → `received` HTTP 200), `0` символов кириллицы в `request_body`, `0` email/токенов/заголовков авторизации.

## 3. Составные запросы (`scripts/composite.mjs`) и контрактные тесты Polza.AI

| Проверка | Режим | Результат | Детали |
|---|---|---|---|
| `composite.mjs mock` (`01–09`, `12`) | `MockProvider` | **10 / 10 PASS** | Полнота операций, периоды, дедупликация, `partial`, блокировка |
| `composite.mjs ollama` (`01–09`, `12`) | `Ollama qwen3:8b` | **10 / 10 PASS** | `source=model`, 0 fallback |
| HTTP-ошибки `400, 401, 402, 403, 404, 429, 503` (`crates/gateway/src/tests.rs`) | Loopback `wiremock` | **PASS** | Классификация (`incompatible_parameter`, `auth_failed`, `insufficient_balance`, `access_forbidden`, `model_unavailable`, `rate_limited`, `route_unavailable`) + `http_status` + `error_code` в аудите без утечки сырого тела ответа |
| Маршрутизация и совместимость GLM / Flash-Lite (`crates/gateway/src/tests.rs`) | Loopback `wiremock` | **PASS** | Адаптивные `max_tokens`, исключение неподдерживаемого `reasoning.effort="minimal"` для `z-ai/glm-5.3-flash`, отказ для модели без JSON-вывода (`z-ai/glm-4.5v`) |
| Публичный каталог Polza (`polza_public_catalog`, бесплатно без ключа) | Реальный `GET /api/v1/models` | **Наблюдения зафиксированы** | При первом запросе получены `258` моделей за `556 мс` (подтверждены `google/gemini-3.5-flash-lite`, `google/gemini-3.1-flash-lite`, `z-ai/glm-5.3-flash`, `z-ai/glm-4.7-flash` и цены `₽/1М`); при повторном запуске API Polza.AI кратковременно вернул HTTP 500, диагностированный как `provider_http_5xx:500` с сохранением локального каталога curated defaults |

## 4. Desktop-сборка и контрольные суммы (`v1.0.0-rc.4`)

- **Сборка:** `.\scripts\release.ps1` — **PASS**.
- **Smoke-проверка вне репозитория:** `.\scripts\release-smoke.ps1` — **PASS** (3 прохода WebView2, чистый профиль с защитой ACL/DPAPI, embedded UI, CSP, отказ неавторизованному API, синтетическая SQLite, сохранение чатов, корректное завершение).
- **Артефакты (`dist/v1.0.0-rc.4/`):**
  - `PrivacyGate.exe` (`23 827 456` байт) — SHA-256: `AF2085294A117239112D5D6DA602F262434624FB9D7EEF14E555CA1AA8EDAF7E`
  - `PrivacyGate-1.0.0-rc.4-x64.zip` (`9 546 493` байт) — SHA-256: `90804D736FF87483FC89E5DF0D6B64A7210A43E584F926C312448941C06AD9D2`
  - `WebView2Loader.dll` (`160 880` байт, подписан Microsoft) — SHA-256: `86545B66CDB0603BC26B626FB9AD610CB6E71F28D468F5EA66DF23B03DDA96D5`

## 5. Ограничения проверки

- Платная генерация (`POST /chat/completions`) в реальном облаке Polza.AI и других облачных агрегаторах не запускалась (соблюдён запрет на платные запросы без согласования).
- Интерактивное нажатие на системный диалог Windows (`rfd::AsyncFileDialog`) в окне WebView2 не автоматизируется в headless-режиме.
