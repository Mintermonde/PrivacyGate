# Отчёт о проверках (RC.3 · Iteration 09)

Дата проверки: 2026-12-17. Ветка: `iteration-09` (на базе `iteration-08` `78e0162`).

## 1. Статический анализ, Rust и Frontend

| Проверка | Команда | Результат | Детали |
|---|---|---|---|
| Форматирование Rust | `cargo fmt --all -- --check` | **PASS** | Без расхождений |
| Линтер Rust | `cargo clippy --workspace --all-targets -- -D warnings` | **PASS** | 0 предупреждений |
| Rust unit-тесты (default) | `cargo test --workspace` | **62 / 62 PASS** | `engine`: 24/24 (вкл. `composite_queries_preserve_all_operations_and_distinct_periods`), `gateway`: 25/25 (1 opt-in `polza_public_catalog` ignored; вкл. `invalid_structured_llm_response_and_duplicate_fact_reference_are_rejected_and_classified`), `privacygate`: 13/13 (вкл. `bind_merges_single_row_metrics_without_duplication`) |
| Rust unit-тесты (`native`) | `cargo test --features native --all-targets` | **13 / 13 PASS** | Все тесты бинарного crate с Tauri `native` |
| Frontend Vitest | `npm --prefix frontend test` | **4 / 4 PASS** | `tests/App.test.tsx` |
| Frontend сборка | `npm --prefix frontend run build` | **PASS** | `tsc --noEmit` и `vite build` |
| Frontend Playwright E2E | `npm --prefix frontend run test:e2e -- --workers=1` | **12 / 12 PASS** | 6 desktop + 6 mobile (вкл. регрессию Data Source Manager и инспектора) |

## 2. Независимый Argus Benchmark (`scripts/argus.mjs`)

| Режим | Результат | Открытые | Независимые | Аудит и метрики |
|---|---|---|---|---|
| `--oracle` | **PASS** | 6 / 6 | 67 / 67 | — |
| `--api --mock` (`MockProvider`) | **73 / 73 PASS** | 6 / 6 | 67 / 67 | `attempts=142`, `validated=142`, `failures=0`, `fallbacks=0`, 2869 мс |
| `--api --strict` (`Ollama qwen3:8b`) | **73 / 73 PASS** | 6 / 6 | 67 / 67 | `attempts=142`, `network_calls=142`, `responses=142`, `validated=142`, `failures=0`, `fallbacks=0`, `paired_audit=142/142`, 132475 мс |

Проверка файла `.private/audit.jsonl` после прогона `Argus Ollama Strict`: `284` записи (`142` пары `attempted` → `received` HTTP 200), `0` символов кириллицы в `request_body`, `0` email/токенов/заголовков авторизации.

## 3. Набор составных запросов естественного языка (`scripts/composite.mjs` и контрактные тесты)

Синтетическая 15-табличная SQLite (`scripts/composite.mjs`) + негативные контрактные тесты `gateway`:

| Проверка | Режим | Результат | Детали |
|---|---|---|---|
| Сценарии `01–09`, `12` (`composite.mjs mock`) | `MockProvider` | **10 / 10 PASS** | Полнота всех операций, раздельные периоды, дедупликация, `partial` + `unsupported`, пустой период, локальная блокировка |
| Сценарии `01–09`, `12` (`composite.mjs ollama`) | `Ollama qwen3:8b` | **10 / 10 PASS** | Все поддерживаемые и `partial`-сценарии выполнены реальной моделью (`source=model`, 0 fallback; `12` заблокирован локально) |
| Сценарии `10–11` (`crates/gateway/src/tests.rs`) | Loopback `wiremock` | **PASS** | Отклонение невалидного JSON (`schema_mismatch`) и дублирования ссылок/индексов (`duplicate_or_missing_fact` / `unknown_predicate`) |

## 4. Desktop-сборка и контрольные суммы (`v1.0.0-rc.3`)

- **Сборка:** `.\scripts\release.ps1` — **PASS**.
- **Smoke-проверка вне репозитория:** `.\scripts\release-smoke.ps1` — **PASS** (3 прохода WebView2, чистый профиль с защитой ACL/DPAPI, embedded UI, CSP, отказ неавторизованному API, синтетическая SQLite, сохранение чатов, корректное завершение).
- **Артефакты (`dist/v1.0.0-rc.3/`):**
  - `PrivacyGate.exe` (`23 620 608` байт) — SHA-256: `628E746336C156B12A19D640A0D89D62781311F266296119612FACBC44C08222`
  - `PrivacyGate-1.0.0-rc.3-x64.zip` (`9 468 652` байт) — SHA-256: `9E8D658EA5B5257CD2F6CA97642E93D91E32C0C5A3EB7871B42C9ACD9FF82257`
  - `WebView2Loader.dll` (`160 880` байт, подписан Microsoft) — SHA-256: `86545B66CDB0603BC26B626FB9AD610CB6E71F28D468F5EA66DF23B03DDA96D5`

## 5. Ограничения проверки

- Платные облачные провайдеры (`Polza.AI`, `OpenAI`, `OpenRouter` и др.) на живых запросах не запускались (соблюдён запрет на платные API-вызовы).
- Физическое взаимодействие с системным диалогом Windows (`rfd::AsyncFileDialog`) в окне WebView2 не автоматизируется в headless-режиме; путь Tauri/API/UI проверен модульно и сквозно.
