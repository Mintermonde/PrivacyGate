# Матрица требований (Iteration 04)

| Требование ТЗ | Статус | Подтверждение / факты | Известные ограничения |
|---|---|---|---|
| Read-only доступ к SQLite, 15 таблиц, `Posted`/`DeletionMark`, `reference_date` из конфига | Выполнено | `src/data.rs` открывает БД с `read_only(true)`, `query_only=ON`, проверяет 15 таблиц; `REFERENCE_DATE=2026-12-01` | — |
| Точные вычисления (`rust_decimal`), учёт, склад, зарплата | Выполнено | `crates/engine` использует `Decimal`; 23/23 unit-теста, `argus.mjs --api` 73/73 с `MockProvider` | — |
| Entity Resolver (падежи, ё/е, телефоны, инициалы, дубли, неоднозначность) | Выполнено | `crates/engine/src/entities.rs`, `intake.rs`, `customers.rs` — все сценарии Argus проходят | — |
| Обработка свободного текста и рабочие документы | Выполнено | `crates/engine/src/text.rs`, `customers.rs` — переписка, счёт, сверка, напоминание проходят | — |
| Outbound Gateway, allowlist, SSRF/DNS-rebinding защита, побайтовая проверка, JSONL-аудит | Выполнено | `crates/gateway`: `ValidatedPayload`, единый `OpenAiCompatible`, allowlist, `no_proxy`, `Policy::none()`, pre-send `.private/audit.jsonl`, 13/13 unit-тестов | — |
| Privacy Engine (типы, минимизация, косвенная идентификация, fail-closed) | Выполнено | `Sensitive<T>`, `SafeIntent`, `RequestScopedRef`, `ApprovedAggregate`, `DisclosureGuard` (`min_group`, концентрация, вычитание) | Не заявляется сертификация по 152-ФЗ |
| Поддержка провайдеров (P0/P1/P2), Ollama + облачные агрегаторы, смена в runtime | Выполнено / Частично | Реестр 15 провайдеров (`registry.rs`), `OpenAiCompatible`, UI-раздел «LLM-провайдеры», смена без пересборки; Ollama `qwen3:8b` проверен на живых запросах | Платные облачные провайдеры (`OpenAI`, `OpenRouter`, `Vibecode.moe`, РФ-агрегаторы) не запускались без API-ключа (отмечены как настроенные/контрактные) |
| Локальный Axum API и OpenAPI (`utoipa`) | Выполнено | `src/main.rs`: 11 базовых + 4 `/api/providers*` эндпоинта, Bearer auth, loopback guard, CSP, 4/4 unit-теста | — |
| Frontend (Workspace, Inspector, Audit Log, Data Sources, Benchmark, LLM-провайдеры) | Выполнено | `frontend/`: `tsc --noEmit`, `vite build`, Vitest 2/2, Playwright E2E 4/4 | — |
| Независимое тестирование (`argus.mjs`) | Выполнено | `--oracle` PASS; `--api` с `MockProvider` 73/73 PASS; прогон с `Ollama qwen3:8b` зафиксирован в `TEST_REPORT.md` | — |
| Документация и публикация | Выполнено | Обновлены `README.md`, `.env.example`, `GATEWAY.md`, `PRIVACY_EXPLANATION.md`, `REQUIREMENTS_MATRIX.md`, `TEST_REPORT.md`, `PROGRESS.md` | — |
