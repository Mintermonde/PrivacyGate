# Iteration 14 · RC.10 · PARTIAL

База `c4b60a4`, HEAD кода `6af4fa5`. [Барьер и доказательства](docs/RC9_PROTOTYPE.md). Экзамен: регламент и проверка первых попыток готовы, `python scripts/rc10_score.py --self-test` прошёл, закрытая серия не состоялась. Privacy: проверены синтетика и архив, допуск к рабочим данным не подтверждён. Аудит: 27 тел, 26 пар, 1 `UNKNOWN`. Desktop и portable заблокированы. Платных вызовов не было.

После целевых проверок один `scripts/test.ps1`: fmt и Clippy прошли, Rust 95 успешно, 3 пропущены, Vitest 7/7 с предупреждением об отсутствии `HTMLCanvasElement.getContext`.

# Iteration 13 · RC.9

База `17de48f`. [Аудит](docs/POST_RC8_ROOT_CAUSE_AUDIT.md) и [разбор тестов](docs/TEST_REPRESENTATIVENESS_AUDIT.md) сохранены в `8320bb0`. Согласованы [вариант B](docs/RC9_ARCHITECTURE_PROPOSAL.md) и [независимая приёмка](docs/RC9_ACCEPTANCE_STRATEGY.md). Переход к desktop зависит от проверки изоляции и сквозного прототипа. Закрытая выборка остаётся у владельца.

**Этап 1 — PARTIAL.** [Polza.AI](docs/RC9_PROTOTYPE.md#короткая-проверка-polzaai): три полные серии дали 0/4, 3/4 и 4/4 проверенных ответов. Финальная версия `ec14084` прошла четыре открытых вопроса, обе фазы и 8/8 пар аудита. Из 27 отправок одна осталась без завершающей записи при прерывании раннего запуска. Платные вызовы завершены. Desktop и portable остаются на RC.8.

[Локальная серия D](docs/RC9_PROTOTYPE.md#серия-d--обязательные-позиции-для-ставок-и-порядок-полей), код `b3333e0`: 7/7 проверенных разборов, 4/7 верных графов с вычислением, 7/7 пар аудита. Два отклонения знаменателя и одно несоответствие выхода. Для трёх одинаковых тел получены два корректных графа и один отклонённый. Версия desktop остаётся RC.8.

Этап 1, серия A — **PARTIAL**, 0/7. На контрольной паре воспроизведено совпадение `SafeSemanticRequest` RC.8. [Стенд](docs/RC9_PROTOTYPE.md) проверил AppContainer и запустил обе роли `qwen3:8b`. Пять отказов извлечения, два отказа схемы графа; переход к интеграции закрыт.

Серия B — **PARTIAL**, 0/7. С ограничением генерации исчезли ошибки декодирования, сохранились ошибки смысловых ролей. В контрольном приёмнике дополнительно проверены заголовки, уникальность запросов и отказ HTTP 503.

Серия C — **PARTIAL**, 0/7. Проверено 5/7 разборов, в двух остальных пропущено изменение. На реальных буферах подтверждены различимость факта и сценария и инвариантность при замене месяца и ставок. Отклонены 5/5 графов из-за повторных узлов.

# Iteration 12 · RC.8

A. На ветке `iteration-12` (от RC.7 `f4f7508`) завершён Stage A архитектурный аудит: см. [docs/RC8_ARCHITECTURE_AUDIT.md](docs/RC8_ARCHITECTURE_AUDIT.md). Воспроизведены по исходникам все 11 дефектов ручной приёмки RC.7 (включая `%` в денежном столбце по эвристике `Workspace.tsx:261`, коллизию `"закуп"` с `Shortage` в `intake.rs:256`, сброс диалога на `Ok(None)` в `report.rs:269` и `main.rs:482`, статические шаблоны `analyze_safe`/`review`, блокировку рекомендаций вне `Reason` и отсутствие аудита `NULL`/`0` закупочных цен).

B–E. Реализованы Cloud-first pipeline (`SafeSemanticRequest`, `SafeEvidenceBundle`, `validate_and_bind_synthesis` в `crates/gateway/src/cloud.rs` и `src/report.rs`), композиционный `Orders JOIN Debt`, аудит `NULL`/`0` закупочных цен, наследование контекста на `PARTIAL` и типизированные единицы `Grid.column_units`. Исправлены коллизия `ORDER_FILTER` (`"по заказу СС-0001"` в `crates/engine/src/intake.rs`) и выбор основного плейсхолдера в `mock_synthesis_response` (`crates/gateway/src/cloud.rs`).

F–H. К `383e33d` пройдены Playwright E2E 12/12, Node BigInt 58/58, регрессии, holdout и loopback 16/16. Зафиксированы версия `1.0.0-rc.8` и portable-упаковка.

I–K. На машине приёмки пройдены Decimal Oracle (54/54 учебная БД, 56/56 синтетика, 1000/1000 генеративных), мутации 22/22, API против Oracle (58/58 на каждой БД, ещё 30/30 RC.8 на учебной), Argus 73/73 и benchmark 6/6 в обоих режимах. Исправлены ошибки сигналов, валидации, аудита и учёта `usage`. Rust 88/88, Native 17/17, Vitest 7/7, semantic 185/185, composite 12/12. Привязанный чат: Mock 18/18, Ollama 26/26. Polza.AI проверена на синтетике, строгая приёмка **PARTIAL**. [Сравнение, бюджет, аудит](docs/RC8_ACCEPTANCE_REPORT.md) · [Сборка](RELEASE_NOTES.md).

---

# Iteration 11 · RC.7

A. Завершён архитектурный аудит RC.6 (`12ddf2f`), зафиксирован в [docs/RC7_ARCHITECTURE_AUDIT.md](docs/RC7_ARCHITECTURE_AUDIT.md). Подтверждены: отсутствие композиционного AST выражений (`Semantics` — только `lower`/`upper`), хрупкость префиксного `dialogue::resolve_turn`, ложные `COMPLETE` из-за неполных `Obligation`, ограниченность `Claim` / `Goal::Review` шестью фиксированными шаблонами, избыточная таблица в `accounting::inventory` при чистом `Count` и пробелы в независимом генеративном/мутационном покрытии. Production-код на этапе A не изменялся.

B. Проведён read-only аудит структуры и целостности 15 таблиц БД ([docs/DATA_INTEGRITY_AUDIT.md](docs/DATA_INTEGRITY_AUDIT.md), 0 битых FK реализации→заказы, зафиксированы `168` авансов без реализации и `6` беззакупочных позиций номенклатуры). Определены формальные метрики и раздельные знаменатели ([docs/METRIC_DEFINITIONS.md](docs/METRIC_DEFINITIONS.md)). Написан независимый Python `Decimal` Oracle ([scripts/oracle.py](scripts/oracle.py)) без импорта кода PrivacyGate: `54/54` инвариантов реальной БД (read-only), `51/51` синтетической БД, `1000/1000` генеративных проверок ([docs/INDEPENDENT_ORACLE_REPORT.md](docs/INDEPENDENT_ORACLE_REPORT.md)).

C. Реализован композиционный модуль типизированных выражений `crates/engine/src/expr.rs` (`Expr`, `ExprEnv`, `apply_scenario`, копеечная выверка остатка). Обобщён парсинг числительных, дробей (`четверть`/`половина`/`треть`/`a/b`), процентов, удельных отношений (`на каждые N ₽ выручки`), контрфактов маржи и пост-сценарных предикатов с инверсией отрицаний в `semantic.rs` / `intake.rs`. Расширены `dialogue::Context` (`BaselineSnapshot`) и `plan::Obligation` (`DerivedRatio`, `Scenario`, `Counterfactual`, `PostFilter`, `BaselineComparison`). В `accounting::inventory()` убрана избыточная выгрузка таблицы при чистом `Count`. Зафиксированы [docs/ANALYTICAL_ENGINE.md](docs/ANALYTICAL_ENGINE.md) и [docs/SEMANTIC_IR.md](docs/SEMANTIC_IR.md). Подтверждены `engine` (34/34), `gateway` (33/33), `privacygate` (`rc7_tests` R01–R03 + Stock count + non-COMPLETE PASS) и `semantic.mjs` (185/185).

D–E. Расширен закрытый словарь LLM (`SafeSignal`, `Goal::Analyze`, 7 аналитических вариантов `Claim`) с проверкой побайтовой грамматики в `ValidatedPayload::check` и жёсткой блокировкой `DisclosureGuard` до сети (`Policy blocked` для узких выборок с ПДн). Реализован сравнительный прогон `Mock` vs `Ollama qwen3:8b` (`0` fallback, `6` чистых записей аудита, `0` утечек, токены 162–181 вх. / 45–53 вых., 1.2–4.4 с; [docs/LLM_INTELLIGENCE_REPORT.md](docs/LLM_INTELLIGENCE_REPORT.md)). Обновлены `model.rs`, `pipeline.rs`, `report.rs` и `frontend/src/Security.tsx` (явные `mode_label`, `model_contribution`, неподтверждённые `obligations`). Добавлены тесты канареек Base64/hex/split-token (`intake.rs`, `privacy_tests.rs`). Зафиксирована [docs/SECURITY_ARCHITECTURE.md](docs/SECURITY_ARCHITECTURE.md).

F. Полный независимый приёмочный прогон после финальной правки пройден на 100%: `scripts/test.ps1` (`fmt`, `clippy -D warnings`, Rust Workspace `83/83`, Vitest `5/5`), `native` `15/15`, `semantic.mjs` `185/185`, `Argus Mock` `73/73` (`benchmark/run` 6/6), `Argus Ollama Strict qwen3:8b` `73/73` (`142/142` парный аудит, `0` fallback, `benchmark/run` 6/6, `leaks=0`), `rc7_acceptance.py` (`58/58` синтетика + `58/58` реальная БД локально), `oracle.py` (`51/51` + `54/54` + `1000/1000` генеративных), `mutation_test.py` (`22/22` пойманы), `Playwright E2E` (`12/12` последовательно `--workers=1`). Платные облачные вызовы не выполнялись (`0 ₽`). Зафиксированы [docs/MATH_CORRECTNESS_REPORT.md](docs/MATH_CORRECTNESS_REPORT.md) и [docs/RC7_ACCEPTANCE_REPORT.md](docs/RC7_ACCEPTANCE_REPORT.md).

G. Собрана финальная версия `PrivacyGate Desktop v1.0.0-rc.7` (`scripts/release.ps1`, `dist/v1.0.0-rc.7/desktop/PrivacyGate.exe`, `PrivacyGate-1.0.0-rc.7-x64.zip`, `WebView2Loader.dll` с подписью Microsoft, `SHA256SUMS.txt`). Выполнена проверка portable вне репозитория (`scripts/release-smoke.ps1` 3/3 WebView2 OK) и перенос профиля `RC.6 → RC.7` (`scripts/migration.mjs` PASS). Обновлены [RELEASE_NOTES.md](RELEASE_NOTES.md), [docs/DEMO_SCRIPT.md](docs/DEMO_SCRIPT.md), [PROGRESS.md](PROGRESS.md) и [HANDOFF.md](HANDOFF.md). Ветка `iteration-11` проверена на отсутствие утечек/секретов и отправлена в origin (без merge в `main`).

---

# Iteration 10 · RC.6

A. Аудит завершён на `c49ba30`: см. `docs/RC6_*AUDIT.md`, `docs/RC6_ROOT_CAUSE_ANALYSIS.md`. Ветку iteration-10 продвинули fast-forward от `19957df`, без merge. Снят локальный baseline T11–15. Платных запросов 0.

B. Контракты в `docs/SEMANTIC_ENGINE_V2.md`, `QUERY_PLAN_SPECIFICATION.md`, `DIALOGUE_CONTEXT.md`, `PRIVACY_SAFE_REASONING.md`, `SECURITY_ARCHITECTURE.md`. Решение: независимые области, общий оператор, модель после вычислений.

C. `engine::plan` — авторизованные ветви, предварительные обязательства, отбор и ранжирование, независимый знаменатель, итоги и ключи ссылок. Адаптеры долгов, заказов, склада и финансов клиентов. В `model.rs` добавлены секции и проверки.

D. `dialogue.rs`, `report.rs`, `main.rs`, `chats.rs`: разбор независимых областей, состояние в памяти с инвалидацией, предварительная авторизация и проверка исполнения. В привязанном чате Mock T11–15 проверены размеры, решения и число вызовов. SQL-приёмка впереди.

E. `gateway`, `report.rs`, `frontend/src`: одноразовая проверка гипотезы, форматирование и секции, независимые статусы. Ollama T11 и вариант — по одному вызову, T12–15 без HTTP. Реальное улучшение точности моделью не доказано.

F. Локальные проверки пройдены, см. `docs/RC6_TEST_REPORT.md`: 185 синтетических, SQL T01–15, Argus и Composite в двух режимах. Версия поднята до 1.0.0-rc.6 до финальных проверок. Расход 0 ₽.

G. Qwen Polza: синтетика и 19 ответов в чате пройдены. Пять POST, 0,00545374 ₽ usage при 0,625 ₽ резерва. `docs/CLOUD_VALIDATION_REPORT.md`, `docs/RC6_LLM_UTILITY_AUDIT.md`.

H. EXE и ZIP в `dist/v1.0.0-rc.6`, контрольные суммы в `SHA256SUMS.txt`. WebView2 3/3, перенос RC.5 → RC.6 PASS, 19/19 × Mock, Ollama, Polza. Итого 9 POST, 0,01008609 ₽. См. `docs/RELEASE_NOTES_RC6.md`.

I. Подготовлена `iteration-10` для отправки в origin. Дополнительный контроль EXE без ответов моделей — 19/19, 4 отказа до сети. Актуализированы установка, демо, матрица требований и передача. Общий статус PARTIAL: ограничения плана, локальных кандидатов IR и проверки полноты перечислены в `docs/REQUIREMENTS_MATRIX.md`. Платные проверки закрыты.
