# RC.7 · iteration-11

**Текущий этап:** Stage A завершён, переход к Stage B (аудит целостности БД и независимый Python Oracle).  
**Базовый коммит:** `12ddf2f` (от `iteration-10`).  
**Ключевые документы этапа A:** [docs/RC7_ARCHITECTURE_AUDIT.md](docs/RC7_ARCHITECTURE_AUDIT.md).

## План этапов RC.7
- **A (done):** Архитектурный аудит RC.6 и фиксация первопричин R01–R06.
- **B (next):** Read-only аудит структуры и целостности БД + независимый Python `Decimal` Oracle (`docs/DATA_INTEGRITY_AUDIT.md`, `docs/METRIC_DEFINITIONS.md`, `docs/INDEPENDENT_ORACLE_REPORT.md`).
- **C:** Универсальный композиционный движок выражений (`Expr`), раздельные знаменатели, структурный контекст диалога.
- **D:** Содержательная безопасная проекция и композиция LLM + контур локального IR-ассистирования с валидацией.
- **E:** Исключение ложных `COMPLETE`, подавление лишних таблиц при `Count`, статусы `Inspector`.
- **F:** Независимая приёмка (≥50 реальная БД локально, ≥50 синтетика, ≥1000 генеративных, ≥20 мутационных, Argus, Playwright, Rust/Vitest).
- **G:** Сборка `v1.0.0-rc.7` EXE + portable ZIP + SHA-256, проверка вне репозитория, итоговая документация и push `iteration-11`.

---

# RC.6 · iteration-10 (история)

**I. Текущее состояние: PARTIAL.** Контрольная сборка `ab1a0fb`, изменения после неё — приёмочный сценарий и документация. Начать с [матрицы](docs/REQUIREMENTS_MATRIX.md), [отчёта](docs/RC6_TEST_REPORT.md) и [установки](docs/INSTALL_WINDOWS.md). Бесплатная синтетика: `cargo build --locked`, `node --no-warnings scripts/semantic.mjs`.
