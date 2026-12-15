# Отчёт о проверках (Промежуточная приёмка)

Дата проверки: 2026-12-15. Ветка: `iteration-01` (на базе `092039d`).

## 1. Сборка и статический анализ

| Проверка | Команда | Результат | Детали |
|---|---|---|---|
| Форматирование Rust | `cargo fmt --all -- --check` | FAIL | Расхождения форматирования в `crates/engine/src/entities.rs` |
| Линтер Rust | `cargo clippy --workspace --all-targets -- -D warnings` | FAIL | `crates/gateway/src/journal.rs:73:33` (`clippy::byte-char-slices`: `[b'\n']` → `*b"\n"`) |
| TypeScript + Vite сборка | `npm --prefix frontend run build` | PASS | `tsc --noEmit` и `vite build` завершились без ошибок (`dist/` собран за 730 ms) |

## 2. Unit- и E2E-тесты

| Набор | Команда | Результат | Детали |
|---|---|---|---|
| Crate `engine` | `cargo test -p engine` | 20 / 21 PASS | Падает `entities::tests::filters_survive_realistic_phrasing` (строка 664: лишний `clarify` на запросе по ФОТ за прошлый год по каждой организации) |
| Crate `gateway` | `cargo test -p gateway` | 11 / 12 PASS | Падает `tests::presentation_must_be_a_json_string` (строка 159: `Presentation` допускает объект `{"SummaryFirst":null}` через `#[derive(Deserialize)]`) |
| Crate `privacygate` | `cargo test -p privacygate` | 3 / 3 PASS | Проходят `pipeline::tests::model_cannot_expand_or_duplicate_operations`, `tests::private_routes_require_auth_and_loopback_host`, `benchmark::tests::no_partial_numbers` |
| Frontend Vitest | `npm --prefix frontend test` | 2 / 2 PASS | `tests/App.test.tsx` (авторизация и обработка ошибок/уточнений) |
| Frontend Playwright E2E | `npm --prefix frontend run test:e2e` | 4 / 4 PASS | `tests/ui.spec.ts` (2 desktop + 2 mobile сценария с моком API) |

## 3. Независимая приёмка Argus (`scripts/argus.mjs`)

- **Оракул (`node --no-warnings scripts/argus.mjs --oracle`):** PASS (`open=6`, `independent=67`).
- **Сквозной прогон API (`node --no-warnings scripts/argus.mjs --api`, `CLOUD_PROVIDER=mock`):**
  - Открытые эталоны: **4 / 6 PASS** (`open-01`, `open-03`, `open-18`, `open-25` — PASS; `open-13`, `open-22` — FAIL `status-clarify`).
  - Дополнительные вопросы: **41 / 67 PASS** (`passed: 45`, `failed: 28`, `partial: 0`, `unsupported: 0`, `blocked: 0`, `clarify: 18`, `errors: 0`, `elapsed_ms: 2452`).
  - Разбивка провалов (28):
    - `status-clarify` (18): `open-13`, `open-22`, `birthdays`, `case-dative`, `initials`, `phone-0`, `phone-1`, `phone-2`, `phone-3`, `missing`, `debt`, `advance`, `debt-top`, `reconciliation`, `reminder`, `invoice`, `address` (плюс уточнение на отсутствии клиента).
    - `fields` (6): `sales-compare`, `margin-2`, `markup-2`, `margin-8`, `markup-8`, `rank-amount`.
    - `cardinality` (4): `orders-org-0`, `orders-org-1`, `duplicates`, `order-debt`, `correspondence`. (Примечание: в сумме с `open-13`/`open-22` и т.д. всего 28 failed из 73.)

## 4. Аудит безопасности и чистоты репозитория

- Поиск секретов и реальных ПДн по отслеживаемым и неотслеживаемым файлам (исключая игнорируемые `.private/`, `uchebnye-dannye-v2.zip`, `master-promt.md`): совпадения найдены только в синтетических тестовых фикстурах (`@example.test`, `@example.invalid`, `+7(000)000-00-01`, `+7 000 111-22-33`, `80001112233`).
- `.private/`, `uchebnye-dannye-v2.zip`, `master-promt.md`, `.playwright-mcp/`, `target/`, `node_modules/` корректно исключены через `.gitignore`.
- Интеграция с реальным облачным API (`CLOUD_PROVIDER=openai`) не запускалась (ключ не предоставлен).
