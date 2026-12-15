# Отчёт о проверках (Iteration 03)

Дата проверки: 2026-12-15. Ветка: `iteration-03` (на базе `main` `c4f46f5`).

## 1. Сборка и статический анализ

| Проверка | Команда | Результат | Детали |
|---|---|---|---|
| Форматирование Rust | `cargo fmt --all -- --check` | PASS | Без расхождений |
| Линтер Rust | `cargo clippy --workspace --all-targets -- -D warnings` | PASS | 0 предупреждений |
| TypeScript + Vite сборка | `npm --prefix frontend run build` | PASS | `tsc --noEmit` и `vite build` завершились без ошибок |

## 2. Unit- и E2E-тесты

| Набор | Команда | Результат | Детали |
|---|---|---|---|
| Crate `engine` | `cargo test --workspace` (`engine`) | 23 / 23 PASS | Включая `privacy::tests::*` и новые проверки в `intake::tests::separate_tasks_from_mentions` |
| Crate `gateway` | `cargo test --workspace` (`gateway`) | 12 / 12 PASS | Все тесты шлюза, firewall и журнала проходят |
| Crate `privacygate` | `cargo test --workspace` (`privacygate`) | 4 / 4 PASS | `pipeline`, `benchmark`, `private_routes_require_auth_and_loopback_host` |
| Frontend Vitest | `npm --prefix frontend test` | 2 / 2 PASS | `tests/App.test.tsx` |
| Frontend Playwright E2E | `npm --prefix frontend run test:e2e` | 4 / 4 PASS | `tests/ui.spec.ts` (2 desktop + 2 mobile) |

## 3. Независимая приёмка Argus (`scripts/argus.mjs`)

- **Оракул (`node --no-warnings scripts/argus.mjs --oracle`):** PASS (`open=6`, `independent=67`).
- **Сквозной прогон API (`node --no-warnings scripts/argus.mjs --api`, `CLOUD_PROVIDER=mock`):**
  - Открытые эталоны: **6 / 6 PASS** (`open-01`, `open-03`, `open-13`, `open-18`, `open-22`, `open-25`).
  - Дополнительные вопросы: **67 / 67 PASS** (`passed: 73`, `failed: 0`, `partial: 0`, `unsupported: 0`, `blocked: 0`, `errors: 0`, `elapsed_ms: 2238`).
  - Исправленные причины 3 прежних провалов:
    1. `open-13` (`fields`): в `crates/engine/src/customers.rs::customer_kind` добавлено распознавание формулировок организаций-покупателей (`фирм`, `организац` + `покупател`/`клиент`, а также `заказ/от/у/среди организац` при `q.org.is_none()`), чтобы `Ю%` не смешивался с физлицами и ИП.
    2. `debt-top` (`cardinality`): в `crates/engine/src/intake.rs::parse_limit` добавлен разбор числительных словами (`один`–`десять`) перед ранжирующими словами (`крупнейших`, `должников` и т.п.).
    3. `order-debt` (`cardinality`): в `crates/engine/src/intake.rs::intent` запросы об остатке оплаты (`осталось оплатить`, `к оплате`, `остаток долга/задолженности`) направляются в `Debt` вместо `Stock`.

## 4. Аудит безопасности

- `git diff` проверен: изменения затрагивают только `crates/engine/src/customers.rs`, `crates/engine/src/intake.rs` и документацию, секреты и данные заказчика отсутствуют.
- Интеграция с реальным облачным API (`CLOUD_PROVIDER=openai`) не запускалась (ключ не предоставлен).
