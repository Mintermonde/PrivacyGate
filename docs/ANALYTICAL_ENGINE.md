# Универсальный аналитический движок (Stage C · ANALYTICAL_ENGINE)

**Основные модули:**
- [crates/engine/src/expr.rs](../crates/engine/src/expr.rs) — типизированный AST выражений и сценарный вычислитель (`Expr`, `ExprEnv`, `apply_scenario`).
- [crates/engine/src/plan.rs](../crates/engine/src/plan.rs) — ранжирование, независимые знаменатели (`Selection`) и верификация обязательств (`Obligation`, `Step`, `Branch`).
- [crates/engine/src/accounting.rs](../crates/engine/src/accounting.rs) — расчёты по реализациям, себестоимости, прибыльности, удельным отношениям, контрфактам маржи и складским остаткам.
- [crates/engine/src/customers.rs](../crates/engine/src/customers.rs) — расчёты задолженности, переплат/авансов и сценарного погашения с пост-сценарными фильтрами.

---

## 1. Архитектурный конвейер

```text
Естественный язык → intake / semantic / dialogue::resolve_turn
                   → Branch::authorize (Permit + Step[] + Obligation[])
                   → Read-only SQLx агрегация + rust_decimal::Decimal
                   → expr::eval / expr::apply_scenario
                   → validate_fact / verify(Obligation[]) → Verified Facts
```

Никакой текст пользователя или выход LLM не порождает динамический SQL и не вызывает `eval`.

---

## 2. Типизированные выражения (`crates/engine/src/expr.rs`)

Поддерживаемые примитивы `Expr`:
- Базовые метрики и области видимости (`Metric(MetricRef, ScopeLevel)`), константы (`Const(Decimal)`).
- Бинарная арифметика с проверкой переполнения и деления на ноль (`Add`, `Sub`, `Mul`, `Div`).
- Агрегаты выборки (`Sum`, `Average`, `Count`, `CountDistinct`, `Min`, `Max`).
- Аналитические производные (`Percentage`, `Ratio { num, den, per }`, `AbsoluteChange`, `RelativeChange`).
- Условные выражения и производные метрики (`Conditional`, `DerivedMetric`).
- Сценарная проекция (`ScenarioProjection { base, factor, label }`).

---

## 3. Порядок выполнения и разделение знаменателей

Вся обработка ведётся строго в фиксированной последовательности:
1. Исходная фильтрация документов (`Posted`, `DeletionMark`, даты, контрагент/организация).
2. Группировка и агрегация по полной совокупности (`Population`: `selection.population`, `selection.total`).
3. Фильтрация по базовым порогам (`lower`/`upper` -> `Matched`: `selection.matched`, `selection.matched_sum`).
4. Сортировка и ограничение выборки (`TopN`: `selection.shown_sum`, `selection.keys`).
5. Применение сценария к выбранным строкам (`apply_scenario`: расчёт `projected = base * factor`).
6. Пост-сценарный предикат (`Predicate { target: ProjectedValue, op, value }`) — отсекает контрагентов по ожидаемому платежу, **не** искажая исходный знаменатель общей задолженности `selection.total`.
7. Выверка копеечного остатка (`remaining = round2(base) - round2(projected)`).
8. Проверка всех обязательств (`Obligation::Scenario`, `DerivedRatio`, `Counterfactual`, `PostFilter`, `BaselineComparison`).

При запросе чистого подсчёта складских позиций (`Stock` + `Count` без `limit` и без запроса списка) `accounting::inventory()` возвращает компактную сводку `["Дата", "Количество позиций", "Суммарный остаток"]` вместо выгрузки полной номенклатурной таблицы.
