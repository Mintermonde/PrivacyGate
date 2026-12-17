# Сводный отчёт о приёмке RC.7 (Stage F · RC7_ACCEPTANCE_REPORT)

**Ветка:** `iteration-11`  
**Дата:** 2026-12-17  
**Все проверки ниже выполнены после финальной правки кода (`accounting::inventory` `count_only`).**

---

## 1. Матрица результатов тестирования

| Набор проверок | Команда / источник | Результат | Подробности |
|---|---|---|---|
| `cargo fmt --all -- --check` | `scripts/test.ps1` | **PASS** | Без замечаний форматирования |
| `cargo clippy --workspace --all-targets -- -D warnings` | `scripts/test.ps1` | **PASS** | 0 предупреждений |
| Rust Workspace unit & integration | `cargo test --workspace` | **PASS (83/83)** | `engine`: 34/34; `gateway`: 34/34 (+1 opt-in `polza_public_catalog` ignored); `privacygate`: 15/15 |
| Native Rust tests | `cargo test --locked --features native` | **PASS (15/15)** | Windows DPAPI + Tauri/API lifecycle |
| Frontend Vitest | `npm --prefix frontend test` | **PASS (5/5)** | Включая сохранение ввода при ошибке сети |
| Frontend TypeScript + Vite build | `npm --prefix frontend run build` | **PASS** | `tsc --noEmit` + Vite production bundle (593 мс) |
| Семантическая регрессия | `node --no-warnings scripts/semantic.mjs` | **PASS (185/185)** | Ранжирование, знаменатели, композиция, контекст, изоляция, сбои |
| Argus MockProvider (`--mock`) | `scripts/local-acceptance.ps1 -Provider mock` | **PASS (73/73)** | `open=6/6, independent=67/67, errors=0, fallbacks=0, elapsed_ms=2571`; `/api/benchmark/run`: 6/6 |
| Argus Ollama Strict (`qwen3:8b`, `--strict`) | `scripts/local-acceptance.ps1 -Provider ollama` | **PASS (73/73)** | `open=6/6, independent=67/67, errors=0, fallbacks=0, attempts=142, validated=142, paired_audit=142/142, elapsed_ms=113932`; `/api/benchmark/run`: 6/6 (`leaks=0, completeness=1.0`) |
| HTTP API vs Python Oracle (синтетика + R01–R06 + варианты) | `scripts/rc7_acceptance.py` | **PASS (58/58)** | Включая `R01`, цепочку `R02a–d`, `R03`, сжатый `Stock Count`, `NO_DATA`, `PARTIAL` |
| HTTP API vs Python Oracle (реальная БД локально) | `scripts/rc7_acceptance.py --real-db` | **PASS (58/58)** | Нулевая печать сырых данных или ПДн |
| Независимый Python Oracle + 1000 генеративных | `scripts/oracle.py` | **PASS (51+54+1000)** | `51/51` синтетика, `54/54` реальная БД, `1000/1000` генеративных |
| Мутационное тестирование | `scripts/mutation_test.py` | **PASS (22/22)** | Все 22 намеренных дефекта пойманы (`survived: []`) |
| Playwright E2E (`desktop` + `mobile`) | `npm --prefix frontend run test:e2e -- --workers=1` | **PASS (12/12)** | Последовательно, включая менеджер источников и темы |
| Платные облачные вызовы (Polza / OpenAI) | — | **NOT RUN (0 ₽)** | Отключены без отдельного подтверждения расхода баланса |

---

## 2. Проверка дефектов и ограничений (R01–R06)

- **R01 (Топ-5 должников + 40% + доля от всей задолженности):** **PASS** (отделён знаменатель `population`, учтён в `R01` тесте синтетики и реальной БД).
- **R02 (Многошаговое сужение `топ-3` -> `четверть` -> `исключи тех кто перечислит < N` -> `сравни с первоначальной выборкой`):** **PASS** (сохранение `baseline`, пост-сценарный предикат с инверсией, независимость от порядка).
- **R03 (Себестоимость на 100 ₽ выручки + контрфактическая прибыль при марже базового периода):** **PASS** (включая обобщённый вариант `на 1000 ₽` и `половина`).
- **R04–R06 (Ложные `COMPLETE`, избыточная таблица `Stock`, прозрачность ролей LLM):** **PASS** (`PARTIAL` для неподдерживаемых формул, 1-строчная сводка для подсчёта позиций `Stock`, разделение `mode_label` в `Inspector` и `Policy blocked` при `DisclosureGuard`).
