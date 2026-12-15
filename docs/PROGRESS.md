# Iteration 01 — Прогресс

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
   - Зафиксированы конкретные дефекты сборки/тестов (2 падающих unit-теста, 1 предупреждение Clippy, diff `rustfmt`, 28/73 провалов на `argus.mjs --api`) и пробелы документации (`docs/PRIVACY_EXPLANATION.md`, `README.md`).
   - Безопасные файлы зафиксированы в Git и отправлены в ветку `iteration-01`.
