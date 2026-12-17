# Отчёт об интеллектуальной полезности LLM (Stage D · LLM_INTELLIGENCE_REPORT)

**Модули:** [crates/gateway/src/lib.rs](../crates/gateway/src/lib.rs), [crates/gateway/src/privacy.rs](../crates/gateway/src/privacy.rs), [src/report.rs](../src/report.rs), [src/pipeline.rs](../src/pipeline.rs).

---

## 1. Модель участия LLM в RC.7

Принцип безопасности не изменён: исходные вопросы, имена контрагентов, телефоны, суммы, даты, содержимое БД и история диалогов **никогда** не покидают устройство.

Участие LLM расширено по сравнению с RC.6 за счёт закрытого словаря структурных признаков `SafeSignal` и обобщённого режима `Goal::Analyze`:
- **Передаваемый контекст во внешний шлюз (`ValidatedPayload`):** идентификаторы локальных инструментов `tool(op)` и закрытые ASCII-токены структурных свойств результата (`HighConcentration`, `ModerateConcentration`, `RepaymentScenario`, `PostFiltered`, `CounterfactualGain`, `CounterfactualGap`, `UnitRatioActive`, `PeriodGrowth`, `PeriodDecline`, `ZeroCostCaveat`, `CountOnly`, `BaselineCompared`, `InventoryRisk`). Никаких чисел ≥ 4 цифр, дат, символов `/ \ @ + %`, ПДн или кириллицы.
- **Выход модели:** выбор допустимого аналитического фокуса из расширенного закрытого набора `Claim` (`ScenarioSensitivity`, `ConcentrationDriver`, `CostStructure`, `CounterfactualVariance`, `BaselineShift`, `InventoryCoverage`, `NextStepNarrow` и др.), типа связи `Relation` и формата подачи `Presentation`.
- **Граница политики приватности (`DisclosureGuard`):** при нарушении `min_group >= 5`, риске концентрации или косвенной идентификации (`has_pii_scope` для узких выборок) передача `SafeSignal` в сеть жёстко блокируется (`Policy blocked`), а ответ формируется детерминированно локально.

---

## 2. Сравнение режимов (синтетический прогон `R01–R03 + стандартные + PARTIAL`)

Измерено на синтетической БД (`seed=20261217`, 10 запросов: `R01`, `R02a..d`, `R03`, `STD_REV`, `STD_CMP`, `STD_STOCK`, `STD_PARTIAL`):

| Запрос | Режим без модели / Mock (`mode_label`) | Ollama `qwen3:8b` (`mode_label`) | Токены (`qwen3:8b`) | Задержка (`qwen3:8b`) | Fallback |
|---|---|---|---:|---:|---|
| `R01` (Топ-5 должников, 40%) | `Local deterministic answer` | `Policy blocked` (`min_group`/`pii_scope`) | 0 | 0 мс | Нет |
| `R02a–d` (Сужение / четверть / порог / сравнение) | `Local deterministic answer` | `Policy blocked` (узкая выборка) | 0 | 0 мс | Нет |
| `R03` (Себестоимость на 100 ₽ + контрфакт августа) | `Cloud verification suggestion` | `Local LLM-assisted answer` (`CounterfactualVariance`) | 181 вх. / 53 вых. | 4399 мс | Нет (`1/1`) |
| `STD_REV` (Выручка за сентябрь 2026) | `Local deterministic answer` | `Local LLM-assisted answer` (`CostStructure`) | 162 вх. / 48 вых. | 1437 мс | Нет (`1/1`) |
| `STD_CMP` (Сравнение 2 месяцев) | `Local deterministic answer` | `Policy blocked` (многопериодный `plan`) | 0 | 0 мс | Нет |
| `STD_STOCK` (Складской подсчёт) | `Local deterministic answer` | `Local LLM-assisted answer` (`InventoryCoverage`) | 173 вх. / 45 вых. | 1238 мс | Нет (`1/1`) |
| `STD_PARTIAL` (Медиана/дисперсия) | `Partial result` | `Partial result` | 0 | 0 мс | Нет |

Журнал исходящих HTTP-запросов Ollama: `6` записей (включая `plan`/`analyze`), `0` утечек (`audit_leaks: false`). Платные облачные запросы не выполнялись (`0 ₽`).

---

## 3. Честная оценка полезности и ограничений

1. **Математическая точность одинакова во всех режимах:** все расчёты, фильтры, доли, сценарии и контрфакты выполняются детерминированным движком Rust + `Decimal`. Отключение или блокировка LLM не снижает числовую точность.
2. **Где модель даёт реальную пользу:** на разрешённых агрегатах (`min_group >= 5`, `COMPLETE`) `qwen3:8b` без fallback выбрала релевантный аналитический фокус (`CounterfactualVariance`, `CostStructure`, `InventoryCoverage`), обеспечив добавление предметных пояснений, допущений (учётная себестоимость, маржинальные драйверы) и проверяемых следующих шагов.
3. **Принципиальное ограничение безопасности:** для узких персонифицированных выборок (`Top-3` / `Top-5` должников с риском `DisclosureGuard`) передача даже закрытых структурных сигналов блокируется политикой (`Policy blocked`), поэтому такие запросы осознанно остаются в режиме `Local deterministic answer` ради исключения косвенной ре-идентификации и differencing-атак.
4. **Статусы в интерфейсе (`Inspector` / `Security.tsx`):** для каждого ответа явно отображаются `Local deterministic answer`, `Local LLM-assisted answer`, `Cloud LLM-assisted answer`, `Cloud verification suggestion`, `Model unavailable`, `Validation rejected`, `Policy blocked` или `Partial result`, а также список выполненных/невыполненных обязательств (`obligations`).
