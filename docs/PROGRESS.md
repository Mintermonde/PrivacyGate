# PrivacyGate — прогресс

**Iteration 09** (`iteration-09`, от `78e0162`): Windows x64 Desktop `v1.0.0-rc.3`. Исправлена потеря операций в составных запросах (`Semantic Privacy Compiler`), устранён fallback Qwen3:8b в фазе Compose (переход от общего массива `claims` к обязательным полям `fact_0..fact_{n-1}` и типизированному полю `relation`), добавлена дедупликация периодов/операций, объединение совместимых таблиц без дублирования строк, статус `partial` при неподдерживаемых фрагментах и диагностика `failure_stage`/`rejection_reason`/`fallback_used` в Inspector. Argus Mock & Ollama Strict — 73/73 (0 fallback, парный аудит Ollama 142/142), Composite Benchmark Mock & Ollama — 10/10, Rust 62/62, Native 13/13, Vitest 4/4, Playwright 12/12. [Отчёт](TEST_REPORT.md) · [установка](INSTALL_WINDOWS.md) · [передача](HANDOFF.md).

**Iteration 08** (`iteration-08`, от `ece66fa`): Windows x64 Desktop `v1.0.0-rc.2`. Tauri 2 открывает существующий React в WebView2, Axum работает в том же процессе. Подготовлены portable ZIP, контрольные суммы и автоматическая проверка реального окна с изолированной базой. Профиль RC.1 сохранён. Резервный режим браузера собирается с `-Browser`. Mock и Ollama Strict — по 73/73, парный аудит Ollama 142/142. [Отчёт](TEST_REPORT.md) · [установка](INSTALL_WINDOWS.md) · [передача](HANDOFF.md).

**Iteration 07** (`iteration-07`, от `b269b3b`): проверен редизайн Iteration 06. Исправлены работа с архивом, проверка ревизий, видимость fallback, интерактивное приветствие и запуск браузера. Заголовки и содержимое истории в Windows защищены DPAPI. Собран автономный `v1.0.0-rc.1`, протестированы занятый порт и повторный запуск. Mock и Ollama Strict — по 73/73. Polza.AI: каталог проверен без ключа, платный smoke ожидает настройки и согласования. [Отчёт](TEST_REPORT.md) · [установка](INSTALL_WINDOWS.md) · [демо](DEMO_SCRIPT.md).

**Iteration 05** (ветка `iteration-05`, база `9c5d8ff`): план анализа и DSL утверждений, одноразовые ссылки на локальные факты, парный аудит всех HTTP-попыток, защита конфигурации, строгая приёмка Argus и сопоставление полей benchmark. В UI явно видны источник ответа и состояние провайдера. Текущие результаты — в [TEST_REPORT.md](TEST_REPORT.md); прежние прогоны ниже относятся только к своим итерациям.

1. **Preflight (выполнено):** исходный архив распакован локально в `.private/uchebnye-dannye/`, проверена структура 15 таблиц `company.sqlite`. Рабочая ветка `iteration-01` от коммита `092039d`.
2. **Архитектура и контракты (выполнено):** зафиксированы [API_CONTRACT.md](API_CONTRACT.md), [GATEWAY.md](GATEWAY.md), [ARGUS.md](ARGUS.md), [AGENTS.md](../AGENTS.md), `.env.example`, `.github/workflows/checks.yml` и скрипты в `scripts/`.
3. **Реализация модулей (частично завершена предыдущей сессией):**
   - `crates/engine`: `intake.rs`, `dates.rs`, `entities.rs`, `accounting.rs`, `customers.rs`, `text.rs`, `lib.rs` (read-only SQLx, `rust_decimal`, типизированные операции).
   - `crates/gateway`: `lib.rs`, `privacy.rs` (`ValidatedPayload` с побайтовой проверкой), `provider.rs` (`MockProvider` и `OpenAi` через `reqwest` + `rustls`), `journal.rs` (pre-send JSONL в `.private/audit.jsonl` и `.private/policy.jsonl`), `tests.rs`, `privacy_tests.rs`.
   - `src/`: `main.rs` (Axum API + `ServeDir("frontend/dist")` + Bearer auth + loopback guard + CSP), `data.rs`, `model.rs`, `pipeline.rs`, `benchmark.rs`.
   - `frontend/`: React + TypeScript + Vite + Tailwind + Recharts (`App.tsx`, `Workspace.tsx`, `Security.tsx`, `Reports.tsx`, `Chart.tsx`, `api.ts`, `components/ui.tsx`), Vitest и Playwright.
   - `scripts/argus.mjs`: независимый оракул (`--oracle`) и API-приёмка (`--api`) на 6 открытых + 67 независимых тестах.
4. **Промежуточная приёмка и восстановление контекста (выполнено):**
   - Проведена инвентаризация всех созданных и неотслеживаемых файлов.
   - Выполнены проверки Rust (`fmt`, `clippy`, `test`), frontend (`vitest`, `tsc`/`vite build`, `playwright`), секретов/ПДн и сквозного прогона `argus.mjs --api` с `MockProvider`.
   - Безопасные файлы зафиксированы в Git и отправлены в ветку `iteration-01`.
5. **Iteration 02 (слито в `main`):** устранены ошибки `fmt`, `clippy`, падавшие unit-тесты, добавлен модуль `privacy` в `engine`, точность Argus доведена до `70/73`.
6. **Iteration 03 (слито в `main`):** воспроизведены и устранены 3 оставшиеся ошибки Argus (`open-13`, `debt-top`, `order-debt`), достигнуто `73/73` в режиме `MockProvider`.
7. **Iteration 04 (выполнено):**
   - Реализован `Provider Registry` (`crates/gateway/src/registry.rs`) для 15 провайдеров (P0: `mock`, `ollama`, `openai`, `openrouter`, `vibecode`; P1: `proxyapi`, `aitunnel`, `polza`, `routerai`, `gptunnel`, `genapi`, `vsegpt`, `llmlink`, `neurongate`; P2: `custom`) и единый адаптер `OpenAiCompatible` с SSRF/DNS-rebinding защитой.
   - Обновлены `crates/gateway/src/privacy.rs` (`reasoning_effort: "none"`, `json_schema`/`json_object`, безопасные структурные флаги `ctx:`), `src/pipeline.rs` (`LlmMetrics`, участие LLM в `Plan` и `Compose` без скрытого fallback на `MockProvider`) и `src/main.rs` (`/api/providers*` без пересборки).
   - Добавлен UI-раздел «LLM-провайдеры» (`frontend/src/Providers.tsx`) и отображение модели, задержки, токенов и сетевых вызовов.
   - Проверены: Rust `40/40`, `fmt`/`clippy` PASS, `frontend` build/Vitest/Playwright PASS, `Argus` `73/73` на `MockProvider` и `73/73` на локальной `Ollama (qwen3:8b)` с аудитом `.private/audit.jsonl` (0 утечек).
8. **Iteration 08 (выполнено — RC.2 и Data Source Manager):**
   - Восстановлены и доведены незакоммиченные изменения Astra (`build.rs`, `src/chats.rs`, `src/main.rs`, `src/native.rs`, `src/benchmark.rs`, `.gitignore`).
   - Реализован Data Source Manager: эндпоинты `/api/sources`, `/api/sources/{id}/check`, `/api/sources/{id}` (`PATCH`/`DELETE`), хранение путей и имён под DPAPI (`selected_databases`, `source_names`), UI-раздел «Источники данных» (`frontend/src/DataSources.tsx`), интеграция `pick_database` и кнопки «База данных» в чате (`Shell.tsx`) без перезапуска сервера.
   - Проверки: `fmt`/`clippy` PASS, Rust `59/59`, Native `12/12`, Vitest `4/4`, Playwright `12/12`, Argus Mock `73/73`, `release.ps1` + `release-smoke.ps1` PASS.
