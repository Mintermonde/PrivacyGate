# RC.11 · iteration-15 · PARTIAL

База `fecca2e` (с сохранённой диагностикой Astra). Релиз остаётся в статусе **PARTIAL** до независимой приёмки (закрытой серии и оценки вне синтетики); платные вызовы не выполнялись, слияние с `main` не проводилось.

- **Локализация и универсальное исправление (`src/lab/intent.rs`, `src/lab/graph.rs`):**
  - *Извлечение и представление семантики:* плоский перечень длинных русских фраз и неполная инструкция без явного флага `two_months` и взаимоисключающих правил направлений приводили к ложным срабатываниям `period_comparison` / `unit_profit_target_cost` на T01, T03, T04. Переведено на строгую JSON-схему (`task`, `two_months`, для `rate_scenario` — независимые `sales`/`cost` в порядке `рост`/`снижение`) без утечек параметров и без специальных обработчиков T01–T04.
  - *Планировщик и валидатор:* неструктурированный CSV `op ("," op){0,17}` при нулевом `<think>` в `extract.cpp` вызывал пропуск leaf-узлов `sales`/`cost`, смешение сценариев `change_*` и дубли. Введён JSON DAG `{"sources":[...],"steps":[...]}` с явным выбором источников и шагов при сохранении всех прежних 22 вариантов и отрицательных контролей (`Graph::validate` не ослаблен; расширен тестами некорректных JSON-графов).
- **Проверки и сборка (`dist/v1.0.0-rc.11/`):**
  - `PrivacyGate.exe`: `SHA256 = 5CAC4A1632B3A58CA9C21BE18B5064C24E43106F0C032EEDFFDF93A4E9CA1A2B` (`28623360` байт).
  - `PrivacyGate-1.0.0-rc.11-x64.zip`: `SHA256 = B536353055AF15F099E8275CB43672DCC9894472D33463257F558A50477B9D4D`.
  - Живой проход WebView2 + LPAC `qwen3:8b` + `scripts/rc11_oracle.py` (`scripts/release-smoke.ps1 -Lab`): запуски 1–3 WebView2 OK, T01–T04 `4/4` UI + Oracle PASS.
  - Контрастные примеры (`live_contrast_lab` на живой `qwen3:8b`): `6/6` PASS до сокращения списка до 3 репрезентативных кейсов в `src/lab.rs`.
  - Итоговая регрессия (`scripts/test.ps1` + `cargo test --locked --features "native,lab"`): `fmt`/`clippy` PASS, Rust `97` passed / `3` ignored, `native,lab` `21` passed / `3` ignored (`T01–T04 execution only PASS`), Vitest `7/7`.
- **Блокеры:** отсутствие независимого закрытого прогона внешним тестировщиком и проверки на не-синтетических корпоративных сценариях.

# RC.10 · iteration-14 · PARTIAL

База `c4b60a4`, HEAD проверяемого кода `6af4fa5`. [Протокол RC.10](docs/RC9_PROTOTYPE.md) · [Передача экзамена](docs/RC9_ACCEPTANCE_STRATEGY.md#8-передача-внешнему-тестировщику--iteration-14). Приёмку блокируют неполное покрытие T01–T04, отсутствие независимой закрытой серии и неподтверждённое совокупное раскрытие вне синтетики. Интеграции, сборки и пути к portable RC.10 нет. Новых расходов нет.

Исходную попытку с неопределённой доставкой оставить без изменений. Не удалять резервы. Ни отсутствие завершения, ни `failed` не разрешают автоматический повтор. Для новой облачной серии нужны отдельное разрешение и отдельный учёт.

# RC.9 · iteration-13 · PARTIAL

**Этап 1, прототип на синтетике.** База RC.8 `17de48f`, аудит `8320bb0`, критерии `7480b9d`. [Протокол, ограничения и воспроизведение](docs/RC9_PROTOTYPE.md) · [Вариант B](docs/RC9_ARCHITECTURE_PROPOSAL.md) · [Независимая приёмка](docs/RC9_ACCEPTANCE_STRATEGY.md).

Ветка содержит тестовый маршрут `crates/gateway/src/rc9.rs` и Windows-стенд `scripts/rc9/`. Для воспроизведения нужны закреплённые версии модели, библиотеки и заголовков. `scripts/test.ps1` не запускает живую серию. Приложение и portable остаются на RC.8; результаты прежних проверок не переносятся на новый маршрут.

**Polza.AI, `ec14084`:** 4/4 проверенных ответов на синтетике, 8/8 пар в последней серии. План и аналитическое решение выбрала модель, вычисления и русское изложение выполнены локально. Платная сессия завершена. `python scripts/rc9/check_polza.py` подтверждает 27 тел, но возвращает ошибку: в прерванном запуске одна отправка без завершающего события. Не дописывать его задним числом.

**Локальный планировщик, `b3333e0`:** в серии D у `qwen3:8b` прошли 7/7 разборов, 4/7 графов и 7/7 пар аудита. Два графа потеряли требуемое основание знаменателя, один не прошёл проверку соответствия выходной меры. При одинаковых байтах получались как принятые, так и отклонённые графы. Полный набор на одной версии и маршруте остаётся непроверенным.

До подтверждения всех условий на одной версии прототипа интеграция в desktop закрыта. Не использовать отказ или локальную подмену графа как успех модели. Не запускать Polza.AI без отдельного бюджета. Не создавать и не запрашивать закрытую выборку владельца.

---

# RC.8 · iteration-12

**Текущий этап:** Финальная сборка `PrivacyGate Desktop v1.0.0-rc.8`. Локальная приёмка и Ollama пройдены. Общий статус **PARTIAL**: реальный Polza.AI не прошёл строгую приёмку. См. [протокол и ограничения](docs/RC8_ACCEPTANCE_REPORT.md).
**Базовый коммит:** `f4f7508` (от `iteration-11`, RC.7) / контрольные точки `b4e85f2`, `57f386a`, `a6c9b9b`.  
**Релизные артефакты (`dist/v1.0.0-rc.8/`):** `desktop/PrivacyGate.exe`, `desktop/WebView2Loader.dll`, `PrivacyGate-1.0.0-rc.8-x64.zip`, `SHA256SUMS.txt`.  
**Ключевые документы RC.8:** [docs/RC8_ARCHITECTURE_AUDIT.md](docs/RC8_ARCHITECTURE_AUDIT.md), [docs/RC8_ACCEPTANCE_REPORT.md](docs/RC8_ACCEPTANCE_REPORT.md), [docs/PRIVACY_EXPLANATION.md](docs/PRIVACY_EXPLANATION.md), [RELEASE_NOTES.md](RELEASE_NOTES.md).

## План этапов RC.8
- **A (done):** Архитектурный аудит RC.7 и точное установление причин 11 дефектов.
- **B (done):** Cloud-first Semantic Architecture (`SafeSemanticRequest` + `SafeEvidenceBundle` + проверяемый аналитический синтез LLM).
- **C (done):** Универсальный вычислительный движок (независимые фильтры, `Orders JOIN Debt`, закупочная стоимость vs дефицит, исправление `ORDER_FILTER`, аудит `NULL`/`0` цен, маржинальные/затратные сценарии).
- **D–E (done):** Полноценное наследование контекста диалога (включая `PARTIAL` и смену формата), аналитический вывод (факты / вычисления / гипотезы / рекомендации / пробелы).
- **F–H (done):** Независимая проверка (`semantic.mjs` 185/185, `composite.mjs mock` 12/12, Node BigInt Oracle 58/58, loopback LLM 0 утечек 16/16), типизированные `column_units` в `Grid`, компактные таблицы и дедупликация предупреждений.
- **I–K:** На машине приёмки с `383e33d` выполнены Python Oracle, сравнение API с учебной БД, мутации, Argus Mock/Ollama (73/73 каждый), RC.8 Mock 18/18 и Ollama 26/26. Доработаны валидация, учёт запросов и проверка фактических тел. Проверены реальные обращения к Polza.AI на синтетике. Остались нестабильность транспорта и отказы синтеза, см. отчёт. Не удалять `.private/rc8-budget`, не возобновлять платные вызовы без нового согласования.

---

# RC.7 · iteration-11 (архив)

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
