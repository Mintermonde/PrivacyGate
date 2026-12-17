# RC.7 · iteration-11

**Текущий этап:** Stage G завершён (`PrivacyGate Desktop v1.0.0-rc.7`, ветка `iteration-11` полностью проверена и готова).  
**Базовый коммит:** `12ddf2f` (от `iteration-10`).  
**Релизные артефакты (локально в `dist/v1.0.0-rc.7`):** `PrivacyGate.exe`, `PrivacyGate-1.0.0-rc.7-x64.zip`, `SHA256SUMS.txt`.  
**Ключевые документы RC.7:** [RELEASE_NOTES.md](RELEASE_NOTES.md), [docs/RC7_ACCEPTANCE_REPORT.md](docs/RC7_ACCEPTANCE_REPORT.md), [docs/MATH_CORRECTNESS_REPORT.md](docs/MATH_CORRECTNESS_REPORT.md), [docs/RC7_ARCHITECTURE_AUDIT.md](docs/RC7_ARCHITECTURE_AUDIT.md), [docs/DATA_INTEGRITY_AUDIT.md](docs/DATA_INTEGRITY_AUDIT.md), [docs/METRIC_DEFINITIONS.md](docs/METRIC_DEFINITIONS.md), [docs/INDEPENDENT_ORACLE_REPORT.md](docs/INDEPENDENT_ORACLE_REPORT.md), [docs/ANALYTICAL_ENGINE.md](docs/ANALYTICAL_ENGINE.md), [docs/SEMANTIC_IR.md](docs/SEMANTIC_IR.md), [docs/LLM_INTELLIGENCE_REPORT.md](docs/LLM_INTELLIGENCE_REPORT.md), [docs/SECURITY_ARCHITECTURE.md](docs/SECURITY_ARCHITECTURE.md), [docs/DEMO_SCRIPT.md](docs/DEMO_SCRIPT.md).

## План этапов RC.7
- **A (done):** Архитектурный аудит RC.6 и фиксация первопричин R01–R06.
- **B (done):** Read-only аудит структуры и целостности БД + независимый Python `Decimal` Oracle (`54/54`, `51/51`, `1000/1000`).
- **C (done):** Универсальный композиционный движок выражений (`Expr`), раздельные знаменатели, структурный контекст диалога, проверка `R01–R03` и `semantic.mjs` (185/185).
- **D–E (done):** Содержательная безопасная проекция (`SafeSignal`, `Goal::Analyze`), честный замер `Mock` vs `Ollama qwen3:8b`, закрытие ложных `COMPLETE`, статусы `Inspector` и canary-тесты.
- **F (done):** Матрица независимой приёмки (`83/83` Rust, `15/15` Native, `5/5` Vitest, `185/185` semantic, `73/73` Argus Mock & Ollama Strict, `58/58`+`58/58` API vs Oracle, `1000/1000` генеративных, `22/22` мутаций, `12/12` Playwright).
- **G (done):** Сборка `1.0.0-rc.7` EXE/ZIP, portable smoke вне репозитория (`3/3`), миграция `RC.6 → RC.7` (`PASS`), `RELEASE_NOTES.md`, проверка диффа и push `iteration-11` (без merge в `main`).
- **D:** Содержательная безопасная проекция и композиция LLM + контур локального IR-ассистирования с валидацией.
- **E:** Исключение ложных `COMPLETE`, подавление лишних таблиц при `Count`, статусы `Inspector`.
- **F:** Независимая приёмка (≥50 реальная БД локально, ≥50 синтетика, ≥1000 генеративных, ≥20 мутационных, Argus, Playwright, Rust/Vitest).
- **G:** Сборка `v1.0.0-rc.7` EXE + portable ZIP + SHA-256, проверка вне репозитория, итоговая документация и push `iteration-11`.

---

# RC.6 · iteration-10 (история)

**I. Текущее состояние: PARTIAL.** Контрольная сборка `ab1a0fb`, изменения после неё — приёмочный сценарий и документация. Начать с [матрицы](docs/REQUIREMENTS_MATRIX.md), [отчёта](docs/RC6_TEST_REPORT.md) и [установки](docs/INSTALL_WINDOWS.md). Бесплатная синтетика: `cargo build --locked`, `node --no-warnings scripts/semantic.mjs`.
