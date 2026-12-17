# RC.7 · iteration-11

**Текущий этап:** Stage C завершён, переход к Stage D (интеллектуальная полезность LLM и безопасная семантическая проекция).  
**Базовый коммит:** `12ddf2f` (от `iteration-10`).  
**Ключевые документы этапов A–C:** [docs/RC7_ARCHITECTURE_AUDIT.md](docs/RC7_ARCHITECTURE_AUDIT.md), [docs/DATA_INTEGRITY_AUDIT.md](docs/DATA_INTEGRITY_AUDIT.md), [docs/METRIC_DEFINITIONS.md](docs/METRIC_DEFINITIONS.md), [docs/INDEPENDENT_ORACLE_REPORT.md](docs/INDEPENDENT_ORACLE_REPORT.md), [docs/ANALYTICAL_ENGINE.md](docs/ANALYTICAL_ENGINE.md), [docs/SEMANTIC_IR.md](docs/SEMANTIC_IR.md).

## План этапов RC.7
- **A (done):** Архитектурный аудит RC.6 и фиксация первопричин R01–R06.
- **B (done):** Read-only аудит структуры и целостности БД + независимый Python `Decimal` Oracle (`54/54`, `51/51`, `1000/1000`).
- **C (done):** Универсальный композиционный движок выражений (`Expr`), раздельные знаменатели, структурный контекст диалога, проверка `R01–R03` и `semantic.mjs` (185/185).
- **D (next):** Содержательная безопасная проекция и композиция LLM + контур локального IR-ассистирования с валидацией.
- **D:** Содержательная безопасная проекция и композиция LLM + контур локального IR-ассистирования с валидацией.
- **E:** Исключение ложных `COMPLETE`, подавление лишних таблиц при `Count`, статусы `Inspector`.
- **F:** Независимая приёмка (≥50 реальная БД локально, ≥50 синтетика, ≥1000 генеративных, ≥20 мутационных, Argus, Playwright, Rust/Vitest).
- **G:** Сборка `v1.0.0-rc.7` EXE + portable ZIP + SHA-256, проверка вне репозитория, итоговая документация и push `iteration-11`.

---

# RC.6 · iteration-10 (история)

**I. Текущее состояние: PARTIAL.** Контрольная сборка `ab1a0fb`, изменения после неё — приёмочный сценарий и документация. Начать с [матрицы](docs/REQUIREMENTS_MATRIX.md), [отчёта](docs/RC6_TEST_REPORT.md) и [установки](docs/INSTALL_WINDOWS.md). Бесплатная синтетика: `cargo build --locked`, `node --no-warnings scripts/semantic.mjs`.
