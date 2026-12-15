# PrivacyGate

Локальный защитный шлюз между корпоративной учётной базой (`SQLite`) и облачной языковой моделью. Система обрабатывает естественные вопросы сотрудников на русском языке, выполняет вычисления, морфологическое разрешение сущностей и анализ переписки локально, а в облако передаёт только обезличенный закрытый словарь разрешённых операций для планирования и выбора формы ответа.

## Архитектура

- [`crates/engine`](crates/engine) — read-only доступ к SQLite (`SQLx`), точные денежные расчёты (`rust_decimal`), нормализация и разрешение сущностей, извлечение событий из свободного текста, защита от косвенной идентификации (`DisclosureGuard`, `SafeIntent`, `ApprovedAggregate`, `Sensitive<T>`).
- [`crates/gateway`](crates/gateway) — единственный внешний HTTP-клиент (`reqwest` + `rustls`, без редиректов и прокси), побайтовая проверка исходящих запросов (`ValidatedPayload`), синхронный pre-send аудит в `.private/audit.jsonl` и журнал отказов политики в `.private/policy.jsonl`.
- [`src/`](src) — локальный сервер `Axum` на `http://127.0.0.1:8787` с Bearer-аутентификацией, проверкой `Host`, политикой CSP, OpenAPI (`utoipa`), хранением истории сессии в памяти и раздачей собранного `frontend/dist`.
- [`frontend/`](frontend) — веб-интерфейс оператора (React, TypeScript, Vite, Tailwind CSS, Recharts): рабочая область, инспектор безопасности, журнал аудита, источники данных и встроенное тестирование.
- [`scripts/argus.mjs`](scripts/argus.mjs) — независимый оракул и приёмочный набор для сквозной проверки API.

Подробные спецификации и объяснение модели приватности:
- [docs/API_CONTRACT.md](docs/API_CONTRACT.md)
- [docs/GATEWAY.md](docs/GATEWAY.md)
- [docs/ARGUS.md](docs/ARGUS.md)
- [docs/PRIVACY_EXPLANATION.md](docs/PRIVACY_EXPLANATION.md)

## Требования к окружению

- Rust (toolchain из `rustup`; в Windows используйте установленный MSVC или `stable-x86_64-pc-windows-gnu` с MinGW/WinLibs при отсутствии `link.exe`).
- Node.js 24+ (используется `node:sqlite` в `scripts/argus.mjs` и сборка `frontend/`).
- Локальный архив `uchebnye-dannye-v2.zip` в корне репозитория (распаковывается строго локально в `.private/uchebnye-dannye/`).

## Установка и подготовка

```powershell
# 1. Распаковать учебную базу в .private/, установить зависимости frontend и предзагрузить crates
.\scripts\setup.ps1
```

Если политика выполнения PowerShell запрещает запуск `.ps1`, выполните шаги вручную:
```powershell
Expand-Archive -LiteralPath uchebnye-dannye-v2.zip -DestinationPath .private
npm.cmd --prefix frontend ci
cargo fetch --locked
```

## Переменные окружения

См. шаблон [`.env.example`](.env.example). Приложение читает переменные окружения процесса (файл `.env` автоматически не загружается):

| Переменная | По умолчанию | Описание |
|---|---|---|
| `PRIVACYGATE_DB` | `.private/uchebnye-dannye/company.sqlite` | Путь к исходной базе SQLite (открывается read-only) |
| `REFERENCE_DATE` | `2026-12-01` | Опорная дата для вопросов со словом «сегодня» |
| `PRIVACYGATE_TOKEN` | генерируется в `.private/access-token` | Локальный Bearer-токен (24+ печатных ASCII-символа без пробелов) |
| `CLOUD_PROVIDER` | `mock` | Провайдер планирования и композиции: `mock` или `openai` |
| `CLOUD_BASE_URL` | `https://api.openai.com/v1` | Разрешён только указанный базовый URL |
| `CLOUD_MODEL` | `gpt-4.1-mini` | Допустимы `gpt-4.1-mini`, `gpt-4.1`, `gpt-4o-mini` |
| `CLOUD_API_KEY` | — | Серверный ключ API (обязателен при `CLOUD_PROVIDER=openai`) |
| `CLOUD_TIMEOUT_SECONDS` | `20` | Тайм-аут одной HTTP-попытки (1–60) |
| `CLOUD_MAX_RETRIES` | `0` | Число дополнительных попыток (0–2) |
| `PRIVACY_MIN_GROUP` | `5` | Минимальный размер группы для `DisclosureGuard` (целое >= 2) |

## Сборка и запуск

```powershell
# Сборка frontend + запуск backend на http://127.0.0.1:8787
npm.cmd --prefix frontend run build
cargo run --locked -p privacygate
```

Или через скрипты [`scripts/dev.ps1`](scripts/dev.ps1) и [`scripts/build.ps1`](scripts/build.ps1) (при необходимости укажите `$env:RUSTUP_TOOLCHAIN='stable-x86_64-pc-windows-gnu'`).

Если `PRIVACYGATE_TOKEN` не задан заранее, сервер сгенерирует токен в `.private/access-token`:

```powershell
Get-Content .private/access-token | Set-Clipboard
```

## Тестирование

```powershell
# Проверка форматирования, Clippy, Rust-тестов и Vitest
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm.cmd --prefix frontend test

# Сборка и Playwright E2E-тесты UI (на синтетических моках API)
npm.cmd --prefix frontend run build
npm.cmd --prefix frontend run test:e2e

# Проверка независимого оракула Argus без запуска сервера
node --no-warnings scripts/argus.mjs --oracle

# Сквозная приёмка Argus по локальному API (при запущенном backend и заданном PRIVACYGATE_TOKEN)
node --no-warnings scripts/argus.mjs --api
```

## Безопасность данных и Git

Каталог `.private/`, архив `uchebnye-dannye-v2.zip`, `.env`, журналы `.jsonl` и токены исключены из Git через `.gitignore`. Исходные строки корпоративной базы, персональные данные, эталонные ответы и содержимое `.private/` запрещено публиковать в репозитории и передавать во внешние сервисы.
