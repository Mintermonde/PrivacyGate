# Отчёт о проверках (Iteration 04)

Дата проверки: 2026-12-15. Ветка: `iteration-04` (на базе `main` `912e094`).

## 1. Сборка и статический анализ

| Проверка | Команда | Результат | Детали |
|---|---|---|---|
| Форматирование Rust | `cargo fmt --all -- --check` | PASS | Без расхождений |
| Линтер Rust | `cargo clippy --workspace --all-targets -- -D warnings` | PASS | 0 предупреждений |
| TypeScript + Vite сборка | `npm --prefix frontend run build` | PASS | `tsc --noEmit` и `vite build` завершились без ошибок |

## 2. Unit- и E2E-тесты

| Набор | Команда | Результат | Детали |
|---|---|---|---|
| Crate `engine` | `cargo test --workspace` (`engine`) | 23 / 23 PASS | Бизнес-логика, Entity Resolver, `DisclosureGuard`, `Sensitive<T>` |
| Crate `gateway` | `cargo test --workspace` (`gateway`) | 13 / 13 PASS | Включая `registry_and_ssrf_url_validation`, `ValidatedPayload`, `proptest`, `wiremock` |
| Crate `privacygate` | `cargo test --workspace` (`privacygate`) | 4 / 4 PASS | `pipeline`, `benchmark`, `private_routes_require_auth_and_loopback_host` |
| Frontend Vitest | `npm --prefix frontend test` | 2 / 2 PASS | `tests/App.test.tsx` |
| Frontend Playwright E2E | `npm --prefix frontend run test:e2e` | 4 / 4 PASS | `tests/ui.spec.ts` (2 desktop + 2 mobile) |

## 3. Независимая приёмка Argus (`scripts/argus.mjs`)

| Режим | Результат | Открытые | Независимые | Время |
|---|---|---|---|---|
| `--oracle` | PASS | 6 / 6 | 67 / 67 | — |
| `--api` (`CLOUD_PROVIDER=mock`) | **73 / 73 PASS** | 6 / 6 | 67 / 67 | 3154 мс |
| `--api` (`CLOUD_PROVIDER=ollama`, `qwen3:8b`, `127.0.0.1:11434`) | **73 / 73 PASS** | 6 / 6 | 67 / 67 | 582960 мс |

- **Проверка Ollama на синтетике до прогона:** структурированный JSON Schema (`reasoning_effort: "none"`, 3096 мс, `prompt_tokens: 45, completion_tokens: 18`) и tool calling (646 мс, `finish_reason: "tool_calls"`) — PASS.
- **Проверка `.private/audit.jsonl` после прогона Ollama:** 102 записи, все на `http://127.0.0.1:11434/v1/chat/completions`, кириллица (`hasCyrillic=false`), `@` (`hasAt=false`) и последовательности 4+ цифр в сообщениях (`has4Digits=false`) отсутствуют.
- **Платные облачные провайдеры** (`OpenAI`, `OpenRouter`, `Vibecode.moe`, российские агрегаторы) проверены контрактными и SSRF-тестами; живые платные запросы без ключа не выполнялись.
