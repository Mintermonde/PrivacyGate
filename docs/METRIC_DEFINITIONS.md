# Формальные определения экономических и аналитических метрик (METRIC_DEFINITIONS)

Все денежные и процентные вычисления выполняются в точной десятичной арифметике (`rust_decimal::Decimal` в Rust, `decimal.Decimal` в Python Oracle) со стратегией округления банковского/коммерческого стандарта полу-вверх (`MidpointAwayFromZero` / `ROUND_HALF_UP` до 2 знаков при форматировании вывода). Промежуточные вычисления ведутся без преждевременного округления.

---

## 1. Базовые фильтры действительности документов

Для любой таблицы `T`:
- если присутствует `Posted`: `lower(CAST(T.Posted AS TEXT)) IN ('1','1.0','true')`;
- если присутствует `DeletionMark`: `lower(CAST(T.DeletionMark AS TEXT)) IN ('0','0.0','false')`.

Фильтрация по периоду для документов по умолчанию включительная: `substr(Date, 1, 10) BETWEEN from AND to`.

---

## 2. Основные экономические метрики

1. **Выручка (`Revenue`):**
   $$\text{Revenue}(from, to) = \sum_{r \in \text{ActiveRealizations}(from..to)} \text{СуммаДокумента}(r)$$
   При детализации по товарам/группам/складам используются строки связанного заказа (`Document_ЗаказКлиента_Товары.Сумма`) при сверке суммы строк с шапкой реализации.
2. **Себестоимость реализованной продукции (`Cost`):**
   $$\text{Cost}(from, to) = \sum_{r \in \text{ActiveRealizations}(from..to)} \sum_{l \in \text{Lines}(r.\text{Order})} l.\text{Количество} \times i.\text{ЦенаЗакупки}$$
   где `i` — позиция `Catalog_Номенклатура`.
3. **Валовая прибыль (`Profit`):**
   $$\text{Profit} = \text{Revenue} - \text{Cost}$$
4. **Рентабельность / маржа (`Margin`, %):**
   $$\text{Margin} = \begin{cases} \frac{\text{Profit}}{\text{Revenue}} \times 100\%, & \text{если } \text{Revenue} \neq 0 \\ \text{не определена}, & \text{иначе} \end{cases}$$
5. **Торговая наценка (`Markup`, %):**
   $$\text{Markup} = \begin{cases} \frac{\text{Profit}}{\text{Cost}} \times 100\%, & \text{если } \text{Cost} \neq 0 \\ \text{не определена}, & \text{иначе} \end{cases}$$
6. **Удельный показатель на \(N\) единиц базы (например, себестоимость на 100 ₽ выручки):**
   $$\text{UnitRatio}(A, B, N) = \begin{cases} \frac{A}{B} \times N, & \text{если } B \neq 0 \\ \text{не определено}, & \text{иначе} \end{cases}$$
7. **Средний чек (`Average` по реализациям):**
   $$\text{Average} = \frac{\text{Revenue}}{|\text{DistinctActiveRealizations}|}$$
   (отличать от среднего размера заказа \(\text{OrdersSum} / |\text{ActiveOrders}|\)).
8. **Задолженность покупателей (`Debt`) и переплата (`Credit`):**
   По каждому контрагенту (и/или заказу) нарастающим итогом по дату `to`:
   $$\text{Balance}(to) = \sum_{r \in \text{Realizations}(\le to)} r.\text{СуммаДокумента} - \sum_{p \in \text{Payments}(\le to)} p.\text{СуммаДокумента}$$
   - Дебиторская задолженность: контрагенты с \(\text{Balance}(to) > 0\); \(\text{TotalDebt} = \sum_{\text{Balance}>0} \text{Balance}\).
   - Переплата (авансы): контрагенты с \(\text{Balance}(to) < 0\); \(\text{TotalCredit} = \sum_{\text{Balance}<0} |\text{Balance}|\).
   - Начальное сальдо периода `[from, to]`: \(\text{Balance}(from - 1\text{ день})\).
9. **Складской остаток (`Stock`) на дату `to` (включительно):**
   $$\text{Stock}(w, m, to) = \sum_{e \in \text{Register}(\text{Period} \le to)} \text{sign}(e.\text{RecordType}) \times e.\text{Количество}$$
   где \(\text{sign}(\text{Receipt}) = +1\), \(\text{sign}(\text{Expense}) = -1\). Сравнение даты `substr(Period, 1, 10) <= to` строго включительное.
10. **Фонд оплаты труда (`Payroll`):**
    Сумма `Начислено`, `НДФЛ`, `КВыплате` из `Document_НачислениеЗарплаты` за указанные месяцы (`Период`).

---

## 3. Совокупности, знаменатели и сценарная проекция

Для корректного исключения смешения знаменателей различаются четыре уровня выборки:

1. **Общая совокупность (`Population`):** все объекты базового класса (например, все должники с \(\text{net} > 0\)). Сумма: \(S_{\text{pop}}\).
2. **Отфильтрованная выборка (`Matched`):** объекты, прошедшие пользовательские фильтры (по сумме, периоду, типу контрагента и т.п.). Сумма: \(S_{\text{matched}}\).
3. **Ограниченная выборка (`Shown` / `Top-N`):** первые \(N\) строк после сортировки и `LIMIT`. Сумма: \(S_{\text{shown}}\).
4. **Предыдущая выборка диалога (`PriorSelection`):** сохранённый набор ключей и базовых сумм предшествующего шага.

### Правила производных долей и сценариев:
- Доля Top-\(N\) в совокупности должников: \(S_{\text{shown}} / S_{\text{pop}} \times 100\%\) (или относительно \(S_{\text{matched}}\), если сравнивается с отфильтрованной группой — знаменатель всегда явно указывается в результате).
- **Сценарный возврат долга** при ставке \(p \in [0, 1]\) (например, `40%` \(\Rightarrow 0.40\), `четверть` \(\Rightarrow 0.25\)):
  - по каждому участнику: \(\text{ExpectedPayment}_i = \text{Base}_i \times p\), остаток долга: \(\text{Remaining}_i = \text{Base}_i \times (1 - p)\);
  - по группе: \(\text{ExpectedTotal} = \sum_{i \in S} \text{ExpectedPayment}_i\);
  - пост-сценарный фильтр (например, «исключи тех, кто перечислит меньше 250 тыс.») применяется строго к \(\text{ExpectedPayment}_i\), сохраняя сопоставимость с исходной выборкой.
- **Контрфактическая прибыль / выручка** при ставке маржи базового периода \(m_0 = \text{Profit}_0 / \text{Revenue}_0\):
  $$\text{ProjectedProfit}_1 = \text{Revenue}_1 \times m_0, \qquad \Delta\text{Profit} = \text{ProjectedProfit}_1 - \text{Profit}_1$$
  $$\text{NeededRevenue}_1 = \begin{cases} \frac{\text{Profit}_0}{m_1}, & \text{если } m_1 > 0 \\ \text{не определено}, & \text{иначе} \end{cases}$$
