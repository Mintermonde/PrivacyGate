# RC.13 · iteration-17 · готово к ручной проверке

База `00f44b1`, код `b08d32f`. Выручка определяет состав и порядок рейтинга. Остальные показатели привязаны к локальному ключу клиента и периоду продаж; сальдо учитывает платежи по дату в заголовке. При запросе текущего долга используется опорная дата. Пропуски не заменяются нулём. Риски и рекомендации для именного рейтинга рассчитываются локально, сроки просрочки по сальдо не определяются.

В начале ответа показаны вывод и разница между альтернативами; сценарии собраны в одну таблицу. Методика, источники и диагностика раскрываются отдельно. Коды отказа Analyze описаны в `docs/API_CONTRACT.md`. Рабочий профиль Polza не менялся. Реальный отказ провайдера без его ответа подтвердить нельзя; проверка выполнена через Mock и локальный loopback.

- `cargo build --locked --bin privacygate`, `python -B scripts/rc13_oracle.py`: 8/8 на синтетике, 8/8 с `--demo` на локальной базе только для чтения. Для `--demo` нужна локальная переменная `PRIVACYGATE_RC13_EXPECTED_GAP` с контрольной разницей в рублях через точку. `rc12_oracle.py`: 7/7. Отдельно проверены перестановка одноимённых клиентов, пропуски цен, разные даты, отказ плана, переплата и полное погашение.
- fmt, Clippy, сборка UI, Vitest 8/8; workspace 104 прошли / 3 пропущены, native,lab 26 / 3 (T01–T04 только исполнение). `scripts/release-smoke.ps1`: запуск вне репозитория, WebView2 3/3, один блок сценариев и отсутствие переполнения окна на проверенном стенде. Сохранилось предупреждение линкера о нескольких манифестах `.rsrc`.
- `dist/v1.0.0-rc.13/PrivacyGate-1.0.0-rc.13-x64.zip` SHA-256 `238A81D64EEC0DF9D4621426B95BC80E332F120D8D032E5F5BAD891EE1C41294`. EXE `118CBE1C9909253141A8A6624DA61AFCC4FCA306D69008CFFABCEC469E95EB83`. Сверить `SHA256SUMS.txt`, распаковать оба файла в пустую папку и запустить `PrivacyGate.exe`. Платных вызовов не было. Ручной экзамен остаётся открытым.

# RC.12 · iteration-16 · локальные проверки PASS, выпуск PARTIAL

База `714fb54`, код `4d471b1`. Обычный чат: прогноз для одной базы и до двух альтернатив, проверка всех ставок, обязательных результатов, победителя и ролей синтеза. Дробные ставки больше не подставляют организацию по числовому суффиксу. При обрезке ответа — `TRUNCATED` / `PARTIAL`. Минимум раскрытия сохранён: один клиент блокирует синтез, положительная проверка использует пять равных вкладов.

- `cargo build --locked --bin privacygate`, `python -B scripts/rc12_oracle.py`: 7/7 через API на синтетике, независимый SQL/Decimal. `rc12_rate_scenarios` и финансовое сравнение RC.11 в формате Polza на loopback прошли. Без платных вызовов и изменения рабочего профиля. Реальный провайдер и независимый экзамен не проверялись.
- fmt, Clippy, сборка UI, Vitest 7/7; workspace 100 прошли / 3 пропущены, native,lab 23 / 3 (T01–T04 только исполнение). `scripts/release.ps1` и `scripts/release-smoke.ps1`: запуск вне репозитория, WebView2 3/3 и контрольные суммы PASS. Линкер предупредил о нескольких манифестах `.rsrc`.
- `dist/v1.0.0-rc.12/PrivacyGate-1.0.0-rc.12-x64.zip` SHA-256 `8C7042CAD7481C3CE9D6B41E8F9DE8903B2A553E1AFF8881EFF4935B58BB6BB4`. EXE `A272D012C186A8F1985731DBE65CB27F110A4F54C6EE0776FE307678991A5C9F`. Сверить `SHA256SUMS.txt`, распаковать оба файла в пустую папку, запустить `PrivacyGate.exe`.

# RC.11 · iteration-15 · PARTIAL

База `f749612` (предыдущая `fecca2e` / `a5d8678`). Релиз остаётся в статусе **PARTIAL** до ручной платной облачной серии и независимой приёмки (закрытой серии и оценки вне синтетики); платные вызовы не выполнялись, слияние с `main` не проводилось.

- **Cloud Routing, JSON DAG & Semantic Completeness (`crates/engine`, `crates/gateway`, `src/report.rs`):**
  - *Обычный маршрут `/api/chat/query`:* планировщик в `crates/gateway/src/cloud.rs` и `src/report.rs` переведён с legacy `ordered_indices` на самостоятельное построение ацикличного типизированного JSON DAG (`sources` + `steps` над закрытым перечнем примитивов и разрешённых операций домена `permitted_ops()`); изоляция `/api/lab/query` (`src/lab.rs`, синтетика и LPAC) сохранена без изменений.
  - *Семантическая полнота:* в `crates/engine/src/intake.rs` и `semantic.rs` обобщённо поддержаны понятия эффективности заработка, отдачи/доходности, финансового результата (`Profit`, `Margin`) и расхождения выручки с финансовым результатом (`asks_cost`, `asks_efficiency`, `asks_financial_result`, `asks_divergence`) без привязки к конкретной тестовой фразе; аналитические уточнения (`стала ли...`, `может ли...`) не вызывают ложный `unsupported_clauses`.
  - *Совместимость `json_object` (Polza `deepseek/deepseek-v4.1-flash-1214`) и честный `PARTIAL`:* в `PLAN_SYS`/`SYNTH_SYS` явно включены имена полей и enum для моделей без `json_schema`, добавлены `strip_json_fences`, допуск пустых `tool_calls: []`/`refusal: ""` в `provider.rs::read_completion` и бюджет `768` токенов на план (`lib.rs`) без ослабления `#[serde(deny_unknown_fields)]` и проверки плейсхолдеров. В `src/report.rs` передаются плейсхолдеры обоих периодов (`Reference*` + целевой) и при `!overall_ok` выставляется `Status::Partial` / `coverage = "PARTIAL"`.
- **Локализация и универсальное исправление Lab (`src/lab/intent.rs`, `src/lab/graph.rs`):**
  - *Извлечение и представление семантики:* плоский перечень длинных русских фраз и неполная инструкция без явного флага `two_months` и взаимоисключающих правил направлений приводили к ложным срабатываниям `period_comparison` / `unit_profit_target_cost` на T01, T03, T04. Переведено на строгую JSON-схему (`task`, `two_months`, для `rate_scenario` — независимые `sales`/`cost` в порядке `рост`/`снижение`) без утечек параметров и без специальных обработчиков T01–T04.
  - *Планировщик и валидатор:* неструктурированный CSV `op ("," op){0,17}` при нулевом `<think>` в `extract.cpp` вызывал пропуск leaf-узлов `sales`/`cost`, смешение сценариев `change_*` и дубли. Введён JSON DAG `{"sources":[...],"steps":[...]}` с явным выбором источников и шагов при сохранении всех прежних 22 вариантов и отрицательных контролей (`Graph::validate` не ослаблен; расширен тестами некорректных JSON-графов).
- **Проверки и актуальная сборка (`dist/v1.0.0-rc.11/`, от `f749612`):**
  - `desktop/PrivacyGate.exe`: `SHA256 = 8AF4ABC0773C01A9798C639A4174944A55A05E988E97CE3C7557EDD77C0F0C95` (`28678656` байт).
  - `desktop/WebView2Loader.dll`: `SHA256 = 86545B66CDB0603BC26B626FB9AD610CB6E71F28D468F5EA66DF23B03DDA96D5`.
  - `PrivacyGate-1.0.0-rc.11-x64.zip`: `SHA256 = 45486FC7F14F912F133372758AB3F2598B916144FB9A7F64A882D474C7F60704`.
  - *Вне репозитория и loopback:* `scripts/release-smoke.ps1` (WebView2 pass 1–3, embedded UI, ACL, mock) PASS; запуск распакованного `PrivacyGate.exe` из `%TEMP%` со сквозным `POST /api/chat/query` на loopback HTTP mock подтвердил `COVERAGE=COMPLETE`, `PLAN_OPS=Revenue,Profit,Margin`, `PLAN_VALID=True`, `ANSWER_VALID=True`, `HAS_ORDERED_INDICES=False` и отсутствие raw-текста/дат/сумм в трафике; в `cargo test` подтверждён Polza `deepseek/deepseek-v4.1-flash-1214` (`json_object`) loopback-маршрут (`rc11_desktop_polza_json_mode_efficiency_and_divergence_dag_no_false_complete`) и перевод невалидного ответа в `PARTIAL`.
  - *Rust checks (на актуальном коде `f749612`):* `fmt`/`clippy` PASS; `engine` 34/34, `gateway` 43/43 (2 ignored), `privacygate` 21/21 (1 ignored), `native,lab` 22/22 (3 ignored).
- **Блокеры:** отсутствует живой прогон на реальном ключе Polza.AI (`deepseek/deepseek-v4.1-flash-1214`) и независимая закрытая приёмка внешним тестировщиком.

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
