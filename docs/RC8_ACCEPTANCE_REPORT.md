# Отчёт о приёмке и релизе RC.8 (`RC8_ACCEPTANCE_REPORT`)

**Версия:** `PrivacyGate Desktop v1.0.0-rc.8` (`iteration-12`)  
**Дата:** 2026-12-17  
**Статус:** **PARTIAL** (все доступные проверки Rust, Frontend, Playwright, WebView2 portable, синтетических интеграционных наборов, loopback LLM-полезности и независимого Node BigInt-оракула пройдены после финальной правки; проверки с Python, реальной Ollama `qwen3:8b`, локальной учебной БД `.private/uchebnye-dannye/company.sqlite` и `git push` заблокированы отсутствием этих компонентов в текущем окружении).

---

## 1. Исправленные дефекты на этапе завершения RC.8

1. **`crates/engine/src/intake.rs` (`order_filter`):** фраза `"по заказу СС-0001"` ошибочно подпадала под триггер `order_filter` (`"по заказ"` без компаратора порога), добавляя операцию `Orders` к `Debt` и ломая тест `intake::tests::separate_tasks_from_mentions`. Заменено на позиционный шаблон `ORDER_FILTER`, требующий компаратор или пороговое условие.
2. **`crates/gateway/src/cloud.rs` (`mock_synthesis_response`):** при `fact.incomplete = true` (когда таблица пуста и передаются только служебные счётчики `NullCostCount`/`ZeroCostCount`) симулятор выбирал первый плейсхолдер (`0`) как основной агрегат. Исправлен выбор основного плейсхолдера и формулировка для частичного разбора.
3. **Версионирование и упаковка `v1.0.0-rc.8`:** обновлены `Cargo.toml`, `Cargo.lock`, `tauri.conf.json`, `windows.rc`, `scripts/release.ps1` и `scripts/release-smoke.ps1`.

---

## 2. Фактические результаты проверок (после финальной правки)

| Проверка | Команда / источник | Результат | Подробности |
|---|---|---|---|
| `cargo fmt --all -- --check` | `scripts/test.ps1` | **PASS** | Без замечаний форматирования |
| `cargo clippy --workspace --all-targets -- -D warnings` | `scripts/test.ps1` | **PASS** | 0 предупреждений |
| Rust Workspace tests | `scripts/test.ps1` | **PASS (86/86)** | `engine`: 34/34; `gateway`: 35/35 (+1 opt-in `polza_public_catalog` ignored); `privacygate`: 17/17 |
| Native Rust tests | `cargo test --locked --features native` | **PASS (17/17)** | Windows DPAPI + Tauri/API lifecycle |
| Frontend Vitest | `npm --prefix frontend test` | **PASS (7/7)** | Единицы колонок, скрытие деталей, дедупликация предупреждений, `no_table`, транспонирование, Polza UI |
| Frontend Build | `npm --prefix frontend run build` | **PASS** | `tsc --noEmit` + Vite production bundle |
| Playwright E2E (`desktop` + `mobile`) | `npm --prefix frontend run test:e2e -- --workers=1` | **PASS (12/12)** | Изоляция чатов, менеджер источников, desktop auth/theme, одноразовый фрагмент |
| Семантическая регрессия | `node --no-warnings scripts/semantic.mjs` | **PASS (185/185)** | Ранжирование, знаменатели, композиция, контекст, изоляция, сбои |
| Композиционный benchmark (Mock) | `node --no-warnings scripts/composite.mjs mock` | **PASS (12/12)** | Межпериодные и многошаговые композиции, `NO_DATA`, `PARTIAL`, `BLOCKED` |
| Проверка RC.7 дефектов, holdout и HTTP-утечек | Временный Node-стенд (`check_rc8.mjs` в scratch) | **PASS (16/16)** | 11 регрессий RC.7, 5 holdout-перефразировок, `NULL` vs `0` цен, loopback 2-phase LLM (`network_calls=2`, `plan_valid=true`, `answer_valid=true`, `fallback=false`), 0 утечек в исходящем HTTP-теле и `/api/audit/export` |
| Независимый Node BigInt Oracle | Временный Node-стенд (`oracle_node.mjs` в scratch) | **PASS (58/58)** | 11 мес. Выручка/Прибыль/Маржа/Средний чек/ФОТ, остатки с границей даты, топ-4 должников 37%, контрфакт октябрь/август |
| Сборка Portable и WebView2 Smoke | `scripts/release.ps1` + `scripts/release-smoke.ps1` | **PASS (3/3)** | Portable EXE + ZIP + SHA-256 вне репозитория, DPI 1.25x, занятый порт, ACL, сохранение чата/истории/настроек |

---

## 3. Невыполненные / заблокированные проверки в текущем окружении

| Проверка | Причина блокировки |
|---|---|
| `python scripts/rc8_acceptance.py --provider both` | В среде отсутствует интерпретатор Python (только Windows Store stub) и не установлена/не запущена Ollama (`127.0.0.1:11434`). |
| `scripts/oracle.py` и `scripts/mutation_test.py` | В среде отсутствует Python. |
| `scripts/argus.mjs` / `scripts/local-acceptance.ps1` | В `.private/` отсутствует учебная БД `.private/uchebnye-dannye/company.sqlite` (папка `.private/` пуста). |
| Платные облачные запросы (Polza / OpenAI) | Не выполнялись (`0 ₽`): требуется отдельное разрешение владельца API-ключа. |
| `git commit` и `git push` в `iteration-12` | Каталог `D:\PrivacyGate-main` распакован без `.git` (отсутствует git-репозиторий и привязанный remote). |

---

## 4. Оценка интеллектуального вклада облачной/внешней LLM

- **Архитектура Cloud-first (`crates/gateway/src/cloud.rs`, `src/report.rs`):** для всех аналитических запросов без ПДн модель участвует в двух этапах:
  1. `interpret_semantic_plan` (`SafeSemanticRequest` -> `ValidatedCloudPlan`): выбирает порядок операций, фокус (`AnalyticalFocus`), формат таблицы (`TablePreference`), межтабличное объединение `Orders JOIN Debt` и дополнительные проверки.
  2. `synthesize_analytical_answer` (`SafeEvidenceBundle` -> `ValidatedSynthesis`): модель самостоятельно генерирует русский аналитический текст (`headline`, `facts`, `analysis`, `hypotheses`, `recommendations`, `data_gaps`) с плейсхолдерами `{{F0}}..{{Fn}}` вместо выбора из фиксированного списка шаблонов.
- **Проверка и подстановка:** `validate_and_bind_synthesis` отклоняет любые неавторизованные числа (≥ 2 цифр), символы валют/`%`, чужие плейсхолдеры и SQL/URL; тест `rc8_loopback_llm_uses_placeholders_blocks_pii_and_rejects_hallucinations` подтвердил принятие валидного ответа и отклон галлюцинаций (`999999 ₽` -> `REJECTED`).
- **Ограничение текущего запуска:** поведение проверено на `MockProvider` и локальном HTTP loopback-стенде, но **не проверено на реальной нейросети (`Ollama qwen3:8b` или облачный провайдер)** из-за отсутствия Ollama в окружении и запрета несогласованных платных вызовов.
