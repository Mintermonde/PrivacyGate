# Передача работы · v1.0.0-rc.6

`iteration-10`, исходная версия RC.5 `c49ba30`. [Результаты и команды](RC6_TEST_REPORT.md) · [Сборка и хеши](RELEASE_NOTES_RC6.md) · [План](QUERY_PLAN_SPECIFICATION.md) · [Контекст](DIALOGUE_CONTEXT.md) · [Аудит модели](RC6_LLM_UTILITY_AUDIT.md) · [Статус требований](REQUIREMENTS_MATRIX.md).

Для бесплатной проверки после `scripts/test.ps1` и `cargo build --locked` выполните `node --no-warnings scripts/semantic.mjs`. Привязанный чат и исходный протокол проверяются отдельно. На машине приёмки доступен `node --no-warnings scripts/rc5.mjs --rc6 --native --local-questions` (Mock). Нужны собранный portable и локальная база. Платная проверка RC.6 завершена, не сбрасывайте каталоги резервов. Следующие задачи — в [корневом HANDOFF](../HANDOFF.md).

## Архив · v1.0.0-rc.5

- **Репозиторий:** `https://github.com/Mintermonde/PrivacyGate`
- **Ветка:** `iteration-09`. До начала работ выполнен fast-forward от `0ce65a3` к RC.4 `19957df` из `iteration-10`.
- [Изменения](RELEASE_NOTES_RC5.md) · [Семантика](SEMANTIC_ENGINE.md) · [Приёмка и SHA-256](TEST_REPORT.md) · [Облако и бюджет](CLOUD_VALIDATION_REPORT.md) · [Безопасность](SECURITY_VALIDATION_RC5.md).
- Для бесплатного повтора: `scripts/test.ps1`, `cargo build`, `node --no-warnings scripts/rc5.mjs`, затем `node --no-warnings scripts/rc5.mjs --variants`. Нужна локальная совместимая БД. По умолчанию T01–03 — аналоги; с `--local-questions` используются три формулировки, восстановленные на машине приёмки. В Git их нет. Для CI используются синтетические данные.
- Не сбрасывать `.private/rc5-budget`, не запускать платные сценарии при передаче. Ограничитель тестового процесса не действует на обычный пользовательский профиль. Полный Cloud Strict в лимит не помещается.
- Осталось проверить переносимость на чистом Windows x64, предупреждение GNU ld о манифестах и более широкий набор естественных формулировок.

## Что выполнено в RC.4 (iteration-10)

- **Диагностика сбоя Polza.AI (HTTP 503 и список из 2 моделей):**
  - В `crates/gateway/src/privacy.rs` и `lib.rs` маршрут `google-vertex/global/flex` с `allow_fallbacks:false` и `reasoning.effort="minimal"` жёстко применялся для `default_model`, а при любом HTTP не-200 `provider.rs` отбрасывал код статуса и возвращал `provider unavailable`.
  - В `frontend/src/Providers.tsx` использовался только браузерный `<datalist>` (фильтруемый текущим введённым префиксом `google/gemini-3.1-flash-lite`) без отдельного поиска и карточек каталога, а `reconfigure()` сбрасывал загруженный каталог и не переиспользовал ключ при смене модели того же провайдера.
- **Динамический каталог, совместимость и маршрутизация:**
  - Реализован разбор `CatalogEntry` / `CatalogRoute` с `pricing` (`₽/1М`), флагами `is_fz152_compliant` / `stores_data_in_russia` / `is_unofficial` и матрицей совместимости (`json_schema`, `json_object`, `max_tokens`, `max_completion_tokens`, `temperature`, `reasoning_efforts`) и лимитом `8 MiB` для ответа каталога Polza.
  - Для `polza` публичный каталог (`GET /api/v1/models?type=chat&include_providers=true&include_capabilities=true`) доступен по кнопке «Список» даже до подключения активного профиля (без ключа и списаний), а локальный curated fallback включает `google/gemini-3.5-flash-lite`, `google/gemini-3.1-flash-lite`, `z-ai/glm-5.3-flash`, `z-ai/glm-4.7-flash` и `openai/gpt-4o-mini`.
  - Убрана глобальная привязка к `google-vertex/global/flex`: добавлены `RoutingOptions` (`only_providers`, `allow_fallbacks=false`, `price_limit_enabled=true`, `max_prompt_rub=20`, `max_completion_rub=120`, `max_request_rub=0`, `data_residency_ru=false`) с сохранением в Windows DPAPI и проверкой каждого поля в `ValidatedPayload`.
  - Для моделей семейства GLM (`z-ai/glm-5.3-flash` с `efforts=["low","high","max"]`) неподдерживаемый `"effort":"minimal"` больше не отправляется; модели без `json_schema` и `json_object` (например, `z-ai/glm-4.5v`) отклоняются до отправки без перехода к свободному тексту.
- **Диагностика ошибок и UI:**
  - Добавлена безопасная классификация HTTP-ответов `400`, `401`, `402`, `403`, `404`, `429`, `503`, `5xx` и таймаутов (`auth_failed`, `insufficient_balance`, `access_forbidden`, `model_unavailable`, `route_unavailable`, `price_limit_exceeded`, `incompatible_parameter`, `rate_limited`, `provider_http_5xx`, `provider_timeout`) с записью `http_status` и `error_code` в `.private/audit.jsonl`, Inspector и `/api/providers/test` без раскрытия сырых ответов провайдера.
  - Исправлен перенос кнопки «Список» (`whitespace-nowrap`, `settings.css`), добавлены поиск в каталоге, отображение цен и совместимости, выбор маршрута и настройка `max_price`.
- **Сборка и проверки RC.4:**
  - Rust `65/65` (1 opt-in ignored), Native `13/13`, `fmt` & `clippy` PASS, Vitest `5/5`, Playwright `12/12`, Argus Mock Strict `73/73`, Argus Ollama Strict `73/73` (`142/142` парный аудит, `0` утечек), Composite Mock & Ollama `10/10`, `release.ps1` + `release-smoke.ps1` PASS.
