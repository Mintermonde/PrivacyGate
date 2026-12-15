# Передача работы (Handoff)

- **Репозиторий:** `https://github.com/Mintermonde/PrivacyGate`
- **Ветка:** `iteration-01`
- **Локальные данные:** `.private/uchebnye-dannye/company.sqlite` и `examples.json` остаются строго локально в `.private/`. Не публиковать и не выводить исходные строки в контекст/логи.

## Текущее состояние

Сквозной стек (`crates/engine`, `crates/gateway`, `src`, `frontend`, `scripts/argus.mjs`) собран и запускается в режиме `CLOUD_PROVIDER=mock`. Frontend полностью собирается и проходит unit + Playwright E2E тесты. В Rust-части и бизнес-логике остаются точечные незавершённые места от прерванной сессии.

## Приоритетные задачи для следующего участника

1. **Починить базовые проверки качества (`scripts/test.ps1`):**
   - `cargo fmt --all`: отформатировать `crates/engine/src/entities.rs`.
   - `cargo clippy --workspace --all-targets -- -D warnings`: исправить `crates/gateway/src/journal.rs:73` (`[b'\n']` → `*b"\n"`).
   - `crates/gateway/src/tests.rs::presentation_must_be_a_json_string`: `Presentation` в `crates/gateway/src/lib.rs` реализует стандартный `#[derive(Deserialize)]`, поэтому `serde_json` принимает объект `{"SummaryFirst":null}` вместо строго JSON-строки. Добавить кастомный/строковый десериализатор или проверку.
   - `crates/engine/src/entities.rs::filters_survive_realistic_phrasing`: исправить ложное срабатывание `clarify` на запросе «Каков фонд оплаты труда за прошлый год по каждой организации?».

2. **Довести точность `crates/engine` на наборе `scripts/argus.mjs --api`:**
   - Сейчас с `MockProvider`: `open=4/6` (падают `open-13`, `open-22` со статусом `clarify`), `independent=41/67` (всего 45/73 PASS, 28 FAIL: 18 `clarify`, 6 `fields`, 4 `cardinality`).
   - Основные точки доработки:
     - Перестать требовать `clarify` там, где сущность не требуется или однозначно разрешается (`open-13`, `open-22`, `birthdays`, `case-dative`, `initials`, `phone-0..3`, `missing`, `debt`, `advance`, `debt-top`, `reconciliation`, `reminder`, `invoice`, `address`).
     - Исправить заголовки/поля (`fields`) для `sales-compare`, `margin-2`, `markup-2`, `margin-8`, `markup-8`, `rank-amount`.
     - Исправить кратность строк (`cardinality`) для `orders-org-0`, `orders-org-1`, `duplicates`, `order-debt`, `correspondence`.

3. **Доработки архитектуры и безопасности:**
   - В `src/pipeline.rs` использовать `gateway.compose_answer()` с `Presentation` (`SummaryFirst`, `TableFirst`, `Steps`) вместо `compose()`.
   - Добавить в `engine`/`pipeline` контроль `min_group` / косвенной идентификации (пока `min_group` только отдаётся в `/api/privacy/policy` и хранится в `Gateway`).
   - При наличии `CLOUD_API_KEY` провести реальный прогон с `CLOUD_PROVIDER=openai` и сверить трафик с `.private/audit.jsonl`.

4. **Документация для сдачи:**
   - Создать `docs/PRIVACY_EXPLANATION.md` (одностраничное объяснение для жюри по разделу 17 мастер-промпта).
   - Дополнить корневой `README.md` инструкциями по установке, переменным окружения, запуску и тестированию.
