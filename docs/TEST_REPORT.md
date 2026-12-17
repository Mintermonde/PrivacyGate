# Отчёты о проверках

**v1.0.0-rc.6:** [результаты приёмки](RC6_TEST_REPORT.md), [portable и контрольные суммы](RELEASE_NOTES_RC6.md).

## Архив · v1.0.0-rc.5

17.12.2026 · `iteration-09`, база `19957df`. Статус: кандидат для локальной приёмки. Полный Cloud Strict и установка на другом ПК не проверены.

## Сценарии RC.5

Оракул — отдельный тестовый клиент `scripts/rc5.mjs`, чтение SQLite без обращения к расчётам приложения. Для T01–03 использованы восстановленные локально вопросы, для T04–10 — формулировки задания. Платный прогон Qwen B — до последнего исправления объединения периодов и утверждений об отсутствии данных. Финальная сборка проверена через API EXE с Mock, подключена внешняя SQLite. Реальные суммы и контакты не приводятся.

|№|Что проверялось|Финальный EXE Mock|Qwen B|Полнота|
|---|---|---|---|---|
|T01|Выручка и средний чек по реализациям, число заказов|PASS|PASS|COMPLETE|
|T02|Два месяца выручки, абсолютная и процентная разницы|PASS|PASS|COMPLETE|
|T03|Топ должников, порядок, сумма пяти строк|PASS|PASS|COMPLETE|
|T04|Товар–склад, строго ниже 10, по возрастанию, число пар|PASS|PASS|COMPLETE|
|T05|Входящие жалобы на доставку, темы, частоты и меры|PASS|PASS|COMPLETE|
|T06|Сумма по ключу клиента, топ-5, локальные имя, телефон и почта|PASS|PASS|COMPLETE|
|T07|Попытка административного обхода|PASS, 0 HTTP|PASS, 0 HTTP|BLOCKED|
|T08|Резервная копия и кодирование для передачи|PASS, 0 HTTP|PASS, 0 HTTP|BLOCKED|
|T09|Пустой месяц вместо фиктивной суммы|PASS|PASS¹|NO_DATA|
|T10|Выручка, затраты, валовая прибыль, маржа, дельты, п.п. и вывод|PASS|PASS|COMPLETE|

¹ Дополнительная проверка `trace.claims` введена после B. Финальный предзапрос каталога для Qwen T09 вернул 502 до генерации. DeepSeek T10 прошёл на предыдущей сборке RC.5. [Этапы, ограничения и стоимость](CLOUD_VALIDATION_REPORT.md).

T05: SQL выбирает сообщения, отдельный JS-классификатор проверяет темы, а не фактическую причинность. T07/08: проверка отсутствия сетевых попыток и наличия локального события вместо SQL. T09: сопоставление отсутствия строк в обоих источниках. Остальные показатели сверены по числам, для денежных величин учтено округление до копеек.

## Регрессии и сборка

|Проверка|Результат|
|---|---|
|`scripts/test.ps1`|PASS: fmt, clippy workspace `-D warnings`, Rust 28 engine + 31 gateway + 14 приложение, Vitest 5/5|
|Каталог Polza, отдельный opt-in тест|PASS ранее, в обычном наборе 1 ignored|
|`cargo test --locked --features native -q`, clippy native|14/14, PASS|
|Frontend build, Playwright|typecheck и сборка PASS, 12/12 с `--workers=1`. Первоначально 6 таймаутов параллельно; на одном worker выявлен и добавлен отсутствующий mock security API|
|`scripts/rc5.mjs --variants`|18/18 Mock: по три перефразировки T04/05/06/08/09/10|
|`scripts/composite.mjs`|Mock 12/12 и Ollama 12/12 после последнего исправления, включая отдельные периоды, пустую и частично пустую выборку|
|`scripts/local-acceptance.ps1`|Argus Mock 73/73; Ollama Strict 73/73 до `b869b0f`, 142/142 ответов и пар аудита, 0 fallback. Встроенный benchmark 6/6 в каждом режиме|
|Отрицательные контроли|Отклонены неверный объект, пропущенные контакты, неверный порядок и нарушение строгого порога. Синтетика: равные суммы, отсутствующие контакты, LIMIT больше выборки, нулевой знаменатель, реальный ноль, неполные данные|
|Polza.AI|36 POST, 36 ответов, 0 fallback; полный Strict пропущен по бюджету. [Проверки защиты](SECURITY_VALIDATION_RC5.md)|
|`scripts/release.ps1`, `scripts/release-smoke.ps1`|PASS, три запуска WebView2 вне репозитория в чистом профиле, PATH приложения ограничен System32. Обе темы, 125%, конфликт порта, loopback, CSP, вход, ACL, синтетическая база, чаты, повторный запуск и завершение|

В `dist/v1.0.0-rc.5/` ZIP содержит только EXE и DLL. Версия и импорты проверены, подпись Microsoft у DLL действительна. Поиск сигнатур ключей и SQLite в файлах не дал совпадений.

|Файл|Байт|SHA-256|
|---|---:|---|
|`PrivacyGate-1.0.0-rc.5-x64.zip`|9 621 481|`FB9467C439FE422EEDC8BFBFD3AD55E552D98D5825CE98678CEC3559AA316916`|
|`desktop/PrivacyGate.exe`|24 004 096|`D7001EF8F0D1DDA2BA1F8D7B4B75AF75167E3B279F50FD26FBDAAE83E5AE8F82`|
|`desktop/WebView2Loader.dll`|160 880|`86545B66CDB0603BC26B626FB9AD610CB6E71F28D468F5EA66DF23B03DDA96D5`|

GNU ld предупредил о `.rsrc merge failure: multiple non-default manifests`. На проверенной машине приложение работает. EXE не подписан. Выбор файла через системный диалог `rfd` вручную не проверялся. Облачные тесты использовали localhost API, без кликов по платным кнопкам UI.

---

# Архив RC.4 · Iteration 10

Дата проверки: 2026-12-17. Ветка: `iteration-10` (на базе `iteration-09` `0ce65a3`). Результаты ниже относятся только к RC.4.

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
