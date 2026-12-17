use crate::{
    Operation::*,
    Request,
    expr::{CmpOp, Predicate, ValueTarget},
};
use regex::Regex;
use rust_decimal::Decimal;
use std::sync::LazyLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CounterfactualTarget {
    ProfitAtRefMargin,
    RevenueForRefProfit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateVariant {
    pub sales_delta: Decimal,
    pub cost_delta: Decimal,
    pub sales_unchanged: bool,
    pub cost_unchanged: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScenarioKind {
    DebtRepayment {
        rate: Decimal,
        rate_label: String,
    },
    MarginCounterfactual {
        metric: CounterfactualTarget,
        target_period: Option<(String, String)>,
        ref_period: Option<(String, String)>,
    },
    RateScenario {
        variants: Vec<RateVariant>,
        compare_alternatives: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScenarioSpec {
    pub kind: ScenarioKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitRatioSpec {
    pub per: Decimal,
    pub base_label: String,
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub enum Group {
    #[default]
    Detail,
    Customer,
    ItemWarehouse,
    Reason,
    Period,
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub enum Aggregate {
    #[default]
    Sum,
    Count,
    Average,
    Min,
    Max,
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub enum Sort {
    Asc,
    Desc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricTarget {
    Default,
    OrdersSum,
    OrdersCount,
    Debt,
    StockQty,
    Revenue,
    Profit,
    Margin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricFilter {
    pub target: MetricTarget,
    pub pred: Predicate,
}

#[derive(Default, Clone)]
pub struct Semantics {
    pub ambiguous_profit: bool,
    pub goals: crate::plan::Goals,
    pub selected: Vec<String>,
    pub exclude_warehouse: Option<String>,
    pub group: Group,
    pub aggregate: Aggregate,
    pub sort: Option<Sort>,
    // Decimal bounds, true means inclusive. Never serialized.
    lower: Option<(Decimal, bool)>,
    upper: Option<(Decimal, bool)>,
    pub metric_filters: Vec<MetricFilter>,
    pub phone: bool,
    pub email: bool,
    pub delivery: bool,
    pub recommend: bool,
    pub explain: bool,
    pub wants_risks: bool,
    pub wants_compact: bool,
    pub wants_no_table: bool,
    pub cost: bool,
    pub asks_cost: bool,
    pub asks_efficiency: bool,
    pub asks_financial_result: bool,
    pub asks_divergence: bool,
    pub cost_price_audit: bool,
    pub counterfactual_cost_structure: bool,
    pub customer_orders_debt_join: bool,
    pub revenue_cohort: bool,
    pub compare: bool,
    pub blocked: bool,
    pub scenario: Option<ScenarioSpec>,
    pub unit_ratio: Option<UnitRatioSpec>,
    pub post_filter: Option<Predicate>,
    pub compare_baseline: bool,
    pub uncaptured_formula: bool,
}
impl Semantics {
    pub fn accepts(&self, n: Decimal) -> bool {
        self.lower.is_none_or(|(a, eq)| n > a || eq && n == a)
            && self.upper.is_none_or(|(b, eq)| n < b || eq && n == b)
    }
    pub fn filtered(&self) -> bool {
        self.lower.is_some() || self.upper.is_some()
    }
    pub fn ascending(&self) -> bool {
        self.sort == Some(Sort::Asc)
    }
    pub fn double_threshold(&mut self) -> Option<()> {
        if self.lower.is_some() == self.upper.is_some() {
            return None;
        }
        let (n, _) = self.lower.as_mut().or(self.upper.as_mut())?;
        *n = n.checked_mul(Decimal::from(2))?;
        Some(())
    }

    pub(crate) fn replace_bounds_from(&mut self, other: &Self) {
        self.lower = other.lower;
        self.upper = other.upper;
    }
}

pub(crate) fn refine(q: &mut Request) {
    let s = q.text.clone();
    let has = |words: &[&str]| words.iter().any(|w| s.contains(w));
    let ir = &mut q.semantic;
    ir.blocked = crate::prohibited(&s);
    if ir.blocked {
        return;
    }
    ir.phone = has(&["телефон", "контакты"])
        && !has(&["без телефон", "не показывай телефон", "без контакт"]);
    ir.email = has(&["почт", "email", "e-mail", "контакты"])
        && !has(&[
            "без почт",
            "без электронной почт",
            "без email",
            "не показывай почт",
            "без контакт",
        ]);
    ir.recommend = has(&[
        "рекоменд",
        " меры",
        "мер по",
        "совет",
        "как улучш",
        "предложи",
        "что сделать",
        "какие действия",
    ]);
    ir.explain = has(&[
        "объясни",
        "почему",
        "эффективн",
        "обосну",
        "в чем причин",
        "может ли",
        "могут ли",
        "стала ли",
        "стал ли",
        "ухудш",
        "улучш",
        "взаимосвяз",
        "за счет чего",
    ]);
    ir.wants_risks = has(&["риск", "уязвим", "опасн", "слаб мест", "узкие мест"]);
    ir.wants_compact = has(&["кратко", "коротко", "компакт", "основн"]);
    ir.wants_no_table = has(&["без таблиц", "только текст", "словами без таблиц"]);
    ir.compare = has(&["сравн", "изменени", "прирост", "динамик", "разниц"]) || q.periods.len() > 1;
    ir.cost_price_audit = has(&[
        "закупочн",
        "нулев цен",
        "отсутств цен",
        "не заполнен",
        "без закупоч",
        "проверь цен",
    ]);
    ir.cost = (s.contains("себестоим")
        || ir.cost_price_audit
        || has(&["структур затрат", "структуры затрат"]))
        && !q.ops.contains(&Markup);
    ir.asks_efficiency = has(&[
        "эффективн",
        "зарабатыв",
        "окупаем",
        "отдач",
        "рентабельн",
        "маржинал",
        "доходност",
        "прибыльност",
    ]);
    ir.asks_financial_result = (s.contains("финансов") && s.contains("результат"))
        || has(&["прибыл", "результативност", "итог работ"]);
    ir.asks_cost = ir.cost;
    ir.goals.share = has(&[
        "долю",
        "доля",
        "доли",
        "какой процент",
        "какую часть",
        "сколько это процент",
        "сколько процент",
        "процент от",
        "процентов от",
        "концентрац",
    ]);
    ir.goals.conclusion = has(&["вывод", "концентрац", "интерпрет"]);
    ir.goals.selected_sum = has(&[
        "суммарн",
        "вместе",
        "сумму выбран",
        "их общ",
        "общий долг топ",
        "итог по",
        "какую сумму",
        "сколько можно ожидать",
        "сколько они верн",
        "сколько перечисл",
    ]);
    ir.goals.total = has(&[
        "общую дебитор",
        "общей задолж",
        "общей дебитор",
        "общая задолж",
        "от всей задолж",
        "от общего долг",
        "всей задолженности",
        "всей компании",
    ]);
    if ir.cost && !q.ops.contains(&Profit) {
        q.ops.push(Profit);
    }
    let asc = has(&[
        "возрастан",
        "от меньш",
        "сначала меньш",
        "по нараста",
        "наименьш",
        "по увеличен",
    ]);
    let desc = has(&["убыва", "от больш", "сначала больш", "по снижен"]);
    if asc && desc || q.periods.len() > 1 && s.contains(" или ") {
        q.clarify = Some("Уточните один порядок сортировки и границы периодов.".into());
    }
    ir.sort = if asc {
        Some(Sort::Asc)
    } else if desc {
        Some(Sort::Desc)
    } else {
        None
    };
    let clients = has(&[
        "клиентов",
        "покупателей",
        "контрагентов",
        "по клиентам",
        "по покупателям",
        "по контрагентам",
        "каждого клиент",
        "каждому клиент",
    ]);
    if clients
        && !s.contains("заказ")
        && q.ops
            .iter()
            .any(|op| matches!(op, Profit | Margin | Revenue))
    {
        ir.group = Group::Customer;
        ir.sort.get_or_insert(Sort::Desc);
        ir.revenue_cohort = q.ops.contains(&Revenue)
            && q.ops.len() > 1
            && q.ops
                .iter()
                .all(|op| matches!(op, Revenue | Profit | Margin | Average | Markup | Debt))
            && (has(&[
                "по выруч",
                "по оборот",
                "наибольшей выруч",
                "максимальной выруч",
            ]) || q.limit.is_none());
        if ir.revenue_cohort {
            q.ops.sort_by_key(|op| *op != Revenue);
            let sales = q
                .op_periods
                .iter()
                .find(|(op, _)| *op == Revenue)
                .map_or_else(|| q.periods.clone(), |(_, p)| p.clone());
            if sales.is_empty() && !has(&["за все время", "за весь период"])
                || sales.len() > 1
                || q.op_periods
                    .iter()
                    .any(|(op, p)| *op != Debt && *p != sales)
            {
                q.clarify = Some("Уточните единый период продаж для рейтинга.".into());
            }
            if q.ops.contains(&Debt) {
                let as_of = if has(&["текущ", "сегодня", "сейчас"]) {
                    q.today.to_string()
                } else {
                    q.op_periods
                        .iter()
                        .find(|(op, _)| *op == Debt)
                        .and_then(|(_, p)| p.first())
                        .map_or_else(|| q.today.to_string(), |p| p.1.clone())
                };
                q.op_periods = vec![(Debt, vec![("0001-01-01".into(), as_of)])];
            }
            q.periods = sales;
        }
        ir.ambiguous_profit = has(&[
            "прибыльных",
            "прибыльные",
            "прибыльность",
            "прибыльнее",
            "выгодных",
        ]) && !has(&["валов", "маржинал", "рентабельн"]);
        if ir.ambiguous_profit && q.clarify.is_none() {
            q.clarify=Some("По какому показателю ранжировать клиентов: по валовой прибыли в рублях или по маржинальности в процентах? Последний квартал трактуется как завершённый календарный квартал.".into());
        }
    } else if clients
        && s.contains("заказ")
        && !has(&[
            "долг",
            "задолж",
            "жалоб",
            "уникальн",
            "крупнейших заказ",
            "крупных заказ",
        ])
        && (has(&[
            "сумм",
            "стоимост",
            "объем",
            "оборот",
            "по клиент",
            "по контрагент",
            "по покупател",
        ]) || q.limit.is_some())
    {
        ir.group = Group::Customer;
        ir.aggregate = if has(&["средн"]) {
            Aggregate::Average
        } else if has(&["минимальн"]) {
            Aggregate::Min
        } else if has(&["максимальн"]) && !has(&["с максимальн"]) {
            Aggregate::Max
        } else if q.op_counts.contains(&Orders) && !s.contains("сумм") {
            Aggregate::Count
        } else {
            Aggregate::Sum
        };
        q.ops.retain(|op| {
            !matches!(op, Contacts | Largest | Average | Orders)
                && (*op != Revenue || s.contains("выруч"))
        });
        q.ops.push(Orders);
        ir.sort.get_or_insert(Sort::Desc);
    } else if q.ops.contains(&Stock) {
        ir.group = Group::ItemWarehouse;
        ir.goals.count = has(&["количеств", "число", "сколько"]);
    } else if q.ops.contains(&Messages) {
        ir.delivery = has(&["достав", "курьер", "привоз"]);
        if ir.recommend
            || has(&[
                "причин",
                "категори",
                "группир",
                "разбивк",
                "разбей",
                "по тем",
            ])
        {
            ir.group = Group::Reason;
            ir.aggregate = Aggregate::Count;
        }
    } else if q.ops.contains(&Debt) {
        ir.group = Group::Customer;
        if q.op_counts.contains(&Contacts) && !has(&["справочник", "уникальн", "контактные данные"])
        {
            ir.goals.count = true;
            q.ops.retain(|op| *op != Contacts);
            q.op_counts.retain(|op| *op != Contacts);
            q.count = !q.op_counts.is_empty();
        }
        if q.periods.is_empty() && has(&["текущ", "на данный момент", "на сегодня"])
        {
            q.periods.push(("0001-01-01".into(), q.today.to_string()));
        }
    } else if q
        .ops
        .iter()
        .any(|op| matches!(op, Revenue | Profit | Margin | Average | Trend | Markup))
    {
        ir.group = Group::Period;
    }
    let (bound_source, parsed_post) = extract_post_filter(&s);
    if let Some(pred) = parsed_post {
        q.semantic.post_filter = Some(pred);
    }
    extract_scenarios_and_ratios(q);
    let ir = &mut q.semantic;
    let is_rate_scenario = matches!(
        ir.scenario.as_ref().map(|x| &x.kind),
        Some(ScenarioKind::RateScenario { .. })
    );
    ir.asks_divergence = !is_rate_scenario
        && (has(&[
            "при росте",
            "сопровожда",
            "несмотря на рост",
            "хотя выруч",
            "при падении",
            "при снижении",
            "взаимосвяз",
            "корреляц",
        ]) || ((ir.asks_efficiency || ir.asks_financial_result)
            && ir.compare
            && has(&["выруч", "оборот"])
            && has(&["ухудш", "сниж", "паден", "рост", "увелич"])));
    if ir.asks_divergence && q.ops.contains(&Profit) {
        ir.cost = true;
        ir.asks_cost = true;
    }

    static BOUND: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(не\s+(?:менее|более|меньше|больше|ниже|выше)|менее|более|меньше|больше|ниже|выше|свыше|превыша\w+|<=|>=|<|>|≤|≥)\s*(?:чем\s+)?(-?\d+(?:\s\d{3}\b)*(?:[.,]\d+)?)\s*(тыс\w*|млн|миллион\w*|руб\w*|₽|%|единиц\w*|шт)?").unwrap()
    });
    for cap in BOUND.captures_iter(&bound_source) {
        let suffix = cap.get(3).map_or("", |v| v.as_str());
        if matches!(
            ir.scenario.as_ref().map(|x| &x.kind),
            Some(ScenarioKind::RateScenario { .. })
        ) && suffix == "%"
        {
            continue;
        }
        let scale = if suffix.starts_with("тыс") {
            1000
        } else if suffix.starts_with('м') {
            1_000_000
        } else {
            1
        };
        let Some(value) = cap[2]
            .replace(' ', "")
            .replace(',', ".")
            .parse::<Decimal>()
            .ok()
            .and_then(|v| v.checked_mul(Decimal::from(scale)))
        else {
            q.clarify = Some("Уточните числовую границу.".into());
            return;
        };
        let op = cap[1].split_whitespace().last().unwrap();
        let neg = cap[1].starts_with("не ");
        let m0 = cap.get(0).unwrap();
        let win_start = bound_source[..m0.start()]
            .char_indices()
            .rev()
            .nth(48)
            .map_or(0, |(i, _)| i);
        let ctx_win = &bound_source[win_start..m0.start()];
        let last_pos = |needles: &[&str]| needles.iter().filter_map(|n| ctx_win.rfind(n)).max();
        let candidates = [
            (last_pos(&["долг", "задолж", "должн"]), MetricTarget::Debt),
            (
                last_pos(&["заказ"]),
                if (suffix == "шт"
                    || suffix.starts_with("единиц")
                    || (suffix.is_empty() && scale == 1))
                    && ctx_win.contains("числ")
                    || ctx_win.contains("количеств")
                    || ctx_win.contains("заказов") && suffix.is_empty() && scale == 1
                {
                    MetricTarget::OrdersCount
                } else {
                    MetricTarget::OrdersSum
                },
            ),
            (
                last_pos(&["остат", "склад", "товар"]),
                MetricTarget::StockQty,
            ),
            (last_pos(&["выруч"]), MetricTarget::Revenue),
            (last_pos(&["прибыл"]), MetricTarget::Profit),
            (last_pos(&["марж", "рентаб"]), MetricTarget::Margin),
        ];
        let target = candidates
            .into_iter()
            .filter_map(|(pos, t)| pos.map(|p| (p, t)))
            .max_by_key(|(p, _)| *p)
            .map(|(_, t)| t)
            .unwrap_or_else(|| {
                if suffix == "шт" || suffix.starts_with("единиц") {
                    MetricTarget::StockQty
                } else if suffix == "%" {
                    MetricTarget::Margin
                } else {
                    MetricTarget::Default
                }
            });
        let unit_bad = match target {
            MetricTarget::StockQty | MetricTarget::OrdersCount => {
                suffix.starts_with("руб") || suffix == "₽" || suffix == "%"
            }
            MetricTarget::Margin => {
                suffix.starts_with("руб")
                    || suffix == "₽"
                    || suffix.starts_with("единиц")
                    || suffix == "шт"
            }
            MetricTarget::Debt
            | MetricTarget::OrdersSum
            | MetricTarget::Revenue
            | MetricTarget::Profit => {
                suffix == "%" || suffix.starts_with("единиц") || suffix == "шт"
            }
            MetricTarget::Default => {
                (suffix == "%" && !q.ops.contains(&Margin))
                    || (suffix.starts_with("руб") || suffix == "₽")
                        && (q.ops.contains(&Stock)
                            || q.ops.contains(&Margin)
                            || ir.aggregate == Aggregate::Count)
                    || (suffix.starts_with("единиц") || suffix == "шт")
                        && !q.ops.contains(&Stock)
                        && ir.aggregate != Aggregate::Count
            }
        };
        if unit_bad {
            q.clarify = Some(
                "Уточните единицу порога: рубли, количество или проценты согласно показателю."
                    .into(),
            );
        }
        let lower = (matches!(op, "более" | "больше" | "выше" | "свыше" | ">" | ">=" | "≥")
            || op.starts_with("превыша"))
            ^ neg;
        let inclusive = neg || matches!(op, ">=" | "<=" | "≥" | "≤");
        let cmp = match (lower, inclusive) {
            (true, false) => CmpOp::Gt,
            (true, true) => CmpOp::Ge,
            (false, false) => CmpOp::Lt,
            (false, true) => CmpOp::Le,
        };
        ir.metric_filters.push(MetricFilter {
            target,
            pred: Predicate {
                target: ValueTarget::BaseMetric,
                op: cmp,
                value,
            },
        });
    }
    let distinct_targets: std::collections::BTreeSet<u8> = ir
        .metric_filters
        .iter()
        .map(|f| match f.target {
            MetricTarget::OrdersSum | MetricTarget::OrdersCount => 1,
            MetricTarget::Debt => 2,
            MetricTarget::StockQty => 3,
            MetricTarget::Revenue => 4,
            MetricTarget::Profit => 5,
            MetricTarget::Margin => 6,
            MetricTarget::Default => 0,
        })
        .filter(|&x| x != 0)
        .collect();
    if distinct_targets.len() <= 1 {
        for mf in &ir.metric_filters {
            let lower = matches!(mf.pred.op, CmpOp::Gt | CmpOp::Ge);
            let inclusive = matches!(mf.pred.op, CmpOp::Ge | CmpOp::Le);
            let value = mf.pred.value;
            let bound = if lower { &mut ir.lower } else { &mut ir.upper };
            if bound.is_none_or(|(old, _)| if lower { value > old } else { value < old }) {
                *bound = Some((value, inclusive));
            } else if let Some((old, eq)) = bound
                && *old == value
            {
                *eq &= inclusive;
            }
        }
    } else if distinct_targets.contains(&1) && distinct_targets.contains(&2) {
        ir.customer_orders_debt_join = true;
        ir.group = Group::Customer;
        q.ops = vec![Debt];
    }
    if let (Some((a, l)), Some((b, u))) = (ir.lower, ir.upper)
        && (a > b || a == b && !(l && u))
    {
        q.clarify = Some("Уточните пороги: условия противоречат друг другу.".into());
    }
    let cross_domain =
        q.ops.contains(&Stock) && q.ops.iter().any(|op| !matches!(op, Stock | Shortage));
    if ir.filtered() && s.contains(" или ") {
        q.clarify = Some(
            "Какой из альтернативных порогов применять? Объединение через «или» не поддерживается."
                .into(),
        );
    } else if ir.filtered()
        && !ir.customer_orders_debt_join
        && !cross_domain
        && (q.ops.len() != 1 || !matches!(ir.group, Group::ItemWarehouse | Group::Customer))
    {
        q.clarify = Some("К какому сгруппированному показателю относится порог?".into());
    } else if matches!(ir.group, Group::Customer | Group::Reason)
        && !ir.customer_orders_debt_join
        && q.periods.len() > 1
        && q.op_periods.is_empty()
    {
        q.clarify = Some("За какой один период построить рейтинг групп?".into());
    } else if q.ops.contains(&Stock)
        && !ir.filtered()
        && distinct_targets.is_empty()
        && has(&["критическ", "низк", "меньше", "менее", "больше", "более"])
    {
        q.clarify = Some("Какой числовой остаток считать критическим?".into());
    }
    if ir.compare && q.periods.len() > 1 && q.op_periods.is_empty() && ir.scenario.is_none() {
        q.periods.sort();
    }
    if has(&["сравни", "изменение", "изменения"])
        && !ir.compare_baseline
        && ir.group == Group::Period
        && q.periods.len() < 2
        && !has(&[
            "по месяц",
            "помесяч",
            "по дням",
            "по годам",
            "по квартал",
            "организац",
            "компани",
            "между",
        ])
    {
        q.clarify = Some("Уточните два периода сравнения или временную группировку.".into());
    }
    if has(&["по алфавит", "по названи", "по имени", "сортируй по дате"])
        && (ir.filtered() || ir.group == Group::Customer)
    {
        q.clarify =
            Some("Поддерживается сортировка по числовому показателю. Уточните порядок.".into());
    }
    for (kw, reason) in [
        (
            "медиан",
            "Расчёт медианы не поддерживается текущим движком.",
        ),
        (
            "дисперс",
            "Расчёт дисперсии не поддерживается текущим движком.",
        ),
        (
            "стандартн отклон",
            "Стандартное отклонение не поддерживается текущим движком.",
        ),
        (
            "корреляц",
            "Корреляционный анализ не поддерживается текущим движком.",
        ),
        (
            "регресси",
            "Регрессионный анализ не поддерживается текущим движком.",
        ),
        (
            "прогноз на ",
            "Прогнозное моделирование не поддерживается: приведите только подтверждённые факты.",
        ),
        (
            "вероятност",
            "Вероятностное оценивание не поддерживается имеющимися данными.",
        ),
        (
            "эластичн",
            "Оценка эластичности не поддерживается текущим движком.",
        ),
        (
            "курс доллар",
            "Внешние валютные курсы недоступны в локальной базе.",
        ),
        (
            "курс евро",
            "Внешние валютные курсы недоступны в локальной базе.",
        ),
    ] {
        if s.contains(kw) && !q.unsupported.iter().any(|u| u == reason) {
            q.semantic.uncaptured_formula = true;
            q.unsupported.push(reason.into());
        }
    }
}

pub(crate) fn parse_ru_number_phrase(raw: &str) -> Option<Decimal> {
    let cleaned = raw.trim().replace('ё', "е");
    if cleaned.is_empty() {
        return None;
    }
    static DIGIT_NUM: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(-?\d+(?:\s\d{3}\b)*(?:[.,]\d+)?)").unwrap());
    let has_tys = cleaned.contains("тыс");
    let has_mln = cleaned.contains("млн") || cleaned.contains("миллион");
    if cleaned.contains("полмиллион") {
        return Some(Decimal::from(500_000));
    }
    if let Some(cap) = DIGIT_NUM.captures(&cleaned)
        && let Ok(v) = cap[1].replace(' ', "").replace(',', ".").parse::<Decimal>()
    {
        let mult = if has_mln {
            Decimal::from(1_000_000)
        } else if has_tys {
            Decimal::from(1_000)
        } else {
            Decimal::ONE
        };
        return v.checked_mul(mult);
    }
    let mut total: i64 = 0;
    let mut matched = false;
    for w in cleaned.split(|c: char| !c.is_alphabetic()) {
        let val = match w {
            "ноль" => Some(0),
            "один" | "одна" | "одного" | "одной" => Some(1),
            "два" | "две" | "двух" => Some(2),
            "три" | "трех" => Some(3),
            "четыре" | "четырех" => Some(4),
            "пять" | "пяти" => Some(5),
            "шесть" | "шести" => Some(6),
            "семь" | "семи" => Some(7),
            "восемь" | "восьми" => Some(8),
            "девять" | "девяти" => Some(9),
            "десять" | "десяти" => Some(10),
            "одиннадцать" => Some(11),
            "двенадцать" => Some(12),
            "пятнадцать" => Some(15),
            "двадцать" | "двадцати" => Some(20),
            "тридцать" | "тридцати" => Some(30),
            "сорок" | "сорока" => Some(40),
            "пятьдесят" | "пятидесяти" => Some(50),
            "шестьдесят" => Some(60),
            "семьдесят" => Some(70),
            "восемьдесят" => Some(80),
            "девяносто" => Some(90),
            "сто" | "ста" => Some(100),
            "двести" | "двухсот" => Some(200),
            "триста" | "трехсот" => Some(300),
            "четыреста" => Some(400),
            "пятьсот" | "пятисот" => Some(500),
            "шестьсот" => Some(600),
            "семьсот" => Some(700),
            "восемьсот" => Some(800),
            "девятьсот" => Some(900),
            _ => None,
        };
        if let Some(n) = val {
            total += n;
            matched = true;
        }
    }
    if !matched {
        return None;
    }
    let scale = if has_mln {
        1_000_000
    } else if has_tys {
        1_000
    } else {
        1
    };
    Decimal::from(total).checked_mul(Decimal::from(scale))
}

pub(crate) fn parse_fraction_or_percent(s: &str) -> Option<(Decimal, String)> {
    static PCT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(\d+(?:[.,]\d+)?)\s*(?:%|процент\w*)").unwrap());
    static FRAC: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(\d{1,2})\s*/\s*(\d{1,2})\b").unwrap());
    if let Some(cap) = PCT.captures(s)
        && let Ok(pct) = cap[1].replace(',', ".").parse::<Decimal>()
    {
        return Some((pct / Decimal::from(100), format!("{}%", cap[1].trim())));
    }
    for (needle, rate, label) in [
        ("три четверт", Decimal::new(75, 2), "три четверти (75%)"),
        ("две трет", Decimal::from(2) / Decimal::from(3), "две трети"),
        ("четверт", Decimal::new(25, 2), "четверть (25%)"),
        ("половин", Decimal::new(50, 2), "половина (50%)"),
        ("треть", Decimal::ONE / Decimal::from(3), "треть"),
        ("пят", Decimal::new(20, 2), "пятая часть (20%)"),
        ("десят", Decimal::new(10, 2), "десятая часть (10%)"),
    ] {
        if needle.len() >= 5 && s.contains(needle) {
            if matches!(needle, "пят" | "десят") && !s.contains("част") {
                continue;
            }
            return Some((rate, label.into()));
        }
    }
    if s.contains("процент")
        && let Some(idx) = s.find("процент")
    {
        let prefix = &s[..idx];
        let tail: String = prefix
            .split_whitespace()
            .rev()
            .take(2)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(v) = parse_ru_number_phrase(&tail)
            && v > Decimal::ZERO
            && v <= Decimal::from(100)
        {
            return Some((v / Decimal::from(100), format!("{v}%")));
        }
    }
    if let Some(cap) = FRAC.captures(s)
        && let (Ok(a), Ok(b)) = (cap[1].parse::<u32>(), cap[2].parse::<u32>())
        && b > 1
        && a > 0
        && a <= b
    {
        return Some((Decimal::from(a) / Decimal::from(b), format!("{a}/{b}")));
    }
    None
}

pub(crate) fn extract_post_filter(s: &str) -> (String, Option<Predicate>) {
    static POST_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?P<verb>(?:(?:исключ\w*|убер\w*|убрать|кроме|остав\w*)[^.;!?]*?)?(?:перечисл\w*|верн\w*|заплат\w*|погас\w*|внес\w*|отдаст\w*|ожида\w*))\s+(?P<op>не\s+(?:менее|более|меньше|больше)|менее|более|меньше|больше|свыше|от|до|<=|>=|<|>|≤|≥)\s*(?:чем\s+)?(?P<val>[^,.;?]+)"
        )
        .unwrap()
    });
    let Some(m) = POST_RE.captures(s) else {
        return (s.to_owned(), None);
    };
    let val_raw = m.name("val").map_or("", |v| v.as_str());
    let Some(value) = parse_ru_number_phrase(val_raw) else {
        return (s.to_owned(), None);
    };
    let verb = m.name("verb").map_or("", |v| v.as_str());
    let negated = verb.contains("исключ")
        || verb.contains("убер")
        || verb.contains("убрать")
        || verb.contains("кроме");
    let raw_op = m.name("op").map_or("", |v| v.as_str());
    let op_neg = raw_op.starts_with("не ");
    let base_token = raw_op.split_whitespace().last().unwrap_or("");
    let mut cmp = match base_token {
        "более" | "больше" | "свыше" | ">" => CmpOp::Gt,
        "от" | ">=" | "≥" => CmpOp::Ge,
        "менее" | "меньше" | "<" => CmpOp::Lt,
        "до" | "<=" | "≤" => CmpOp::Le,
        _ => CmpOp::Ge,
    };
    if op_neg {
        cmp = cmp.invert();
    }
    if negated {
        cmp = cmp.invert();
    }
    let full = m.get(0).unwrap();
    let mut cleaned = String::with_capacity(s.len());
    cleaned.push_str(&s[..full.start()]);
    cleaned.push_str(&s[full.end()..]);
    (
        cleaned,
        Some(Predicate {
            target: ValueTarget::ProjectedValue,
            op: cmp,
            value,
        }),
    )
}

fn extract_scenarios_and_ratios(q: &mut Request) {
    let s = &q.text;
    let has = |words: &[&str]| words.iter().any(|w| s.contains(w));
    static UNIT_RATIO_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"на\s+(?:каждые\s+)?(\d+(?:[.,]\d+)?)?\s*(?:руб\w*|₽)?\s*выруч\w*").unwrap()
    });
    if has(&["себестоим", "расход на выпуск"])
        && let Some(cap) = UNIT_RATIO_RE.captures(s)
    {
        let per = cap
            .get(1)
            .and_then(|m| m.as_str().replace(',', ".").parse::<Decimal>().ok())
            .unwrap_or(Decimal::ONE);
        q.semantic.cost = true;
        q.semantic.unit_ratio = Some(UnitRatioSpec {
            per,
            base_label: "выручки".into(),
        });
        if !q.ops.contains(&Profit) {
            q.ops.push(Profit);
        }
    }

    let counterfactual_hit = has(&[
        "какой была бы прибыл",
        "какая была бы прибыл",
        "какой бы была прибыл",
        "гипотетическ",
        "при сохранени",
        "прежней структур",
        "структуре затрат",
        "структуры затрат",
        "при доле затрат",
        "при уровне затрат",
        "при марже",
        "при рентабельност",
        "если бы марж",
        "если бы рентабельн",
        "если бы себестоимост",
        "какая выручка понадоби",
    ]);
    if counterfactual_hit {
        static REF_PERIOD_RE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
                r"(?:при\s+(?:марж\w*|рентабельност\w*)|(?:марж\w*|рентабельност\w*)\s+(?:за\s+)?|уровн\w*\s+|структур\w*\s+(?:затрат|себестоим\w*)\s+(?:за\s+)?)([^,.;?]+)",
            )
            .unwrap()
        });
        let mut sorted_periods = q.periods.clone();
        sorted_periods.sort();
        let ref_today = q
            .periods
            .first()
            .and_then(|(a, _)| chrono::NaiveDate::parse_from_str(a, "%Y-%m-%d").ok())
            .unwrap_or(q.today);
        let ref_period = REF_PERIOD_RE
            .captures(s)
            .and_then(|c| crate::dates::periods(&c[1], ref_today))
            .and_then(|v| v.into_iter().next())
            .or_else(|| {
                if sorted_periods.len() >= 2 {
                    Some(sorted_periods[0].clone())
                } else {
                    None
                }
            });
        let target_period = q
            .periods
            .iter()
            .find(|p| ref_period.as_ref().is_none_or(|rp| *p != rp))
            .cloned()
            .or_else(|| sorted_periods.last().cloned());
        let metric = if has(&["какая выручка", "сколько выручки понадоб", "нужна выручка"])
        {
            CounterfactualTarget::RevenueForRefProfit
        } else {
            CounterfactualTarget::ProfitAtRefMargin
        };
        if has(&["структур", "затрат", "себестоим"]) {
            q.semantic.cost = true;
            q.semantic.counterfactual_cost_structure = true;
        }
        q.semantic.scenario = Some(ScenarioSpec {
            kind: ScenarioKind::MarginCounterfactual {
                metric,
                target_period,
                ref_period,
            },
        });
        if !q.ops.contains(&Profit) {
            q.ops.push(Profit);
        }
    }

    let is_debt_scenario = (q.ops.contains(&Debt)
        || has(&[
            "долг",
            "задолж",
            "должни",
            "дебитор",
            "перечисл",
            "погас",
            "верн",
            "возврат",
        ]))
        && has(&[
            "если",
            "погас",
            "погашен",
            "верн",
            "возврат",
            "перечисл",
            "четверт",
            "половин",
            "треть",
            "ожида",
            "поступ",
            "допустим",
            "предполож",
        ]);
    if !is_debt_scenario
        && q.semantic.scenario.is_none()
        && let Some((variants, compare_alternatives, warn)) = extract_rate_scenarios(s)
    {
        if let Some(msg) = warn {
            if !q.unsupported.contains(&msg) {
                q.unsupported.push(msg);
            }
        } else if !variants.is_empty() {
            q.semantic.cost = true;
            q.semantic.asks_cost = true;
            q.semantic.scenario = Some(ScenarioSpec {
                kind: ScenarioKind::RateScenario {
                    variants,
                    compare_alternatives,
                },
            });
            if !q.ops.contains(&Profit) {
                q.ops.push(Profit);
            }
        }
    }
    if is_debt_scenario
        && q.semantic.scenario.is_none()
        && let Some((rate, label)) = parse_fraction_or_percent(s)
    {
        q.semantic.scenario = Some(ScenarioSpec {
            kind: ScenarioKind::DebtRepayment {
                rate,
                rate_label: label,
            },
        });
        q.semantic.goals.selected_sum = true;
    }

    // Avoid duplicating redundant standalone Revenue/Margin blocks when they were only referenced as ratio/counterfactual bases.
    if (q.semantic.unit_ratio.is_some()
        || matches!(
            q.semantic.scenario.as_ref().map(|x| &x.kind),
            Some(ScenarioKind::MarginCounterfactual { .. } | ScenarioKind::RateScenario { .. })
        ))
        && q.ops.contains(&Profit)
    {
        q.op_periods
            .retain(|(op, _)| !matches!(op, Revenue | Profit | Margin));
        let explicit_rev = has(&[
            "выручка за",
            "общая выручка",
            "сравни выручку",
            "покажи выручку",
        ]);
        let explicit_margin = has(&[
            "покажи марж",
            "покажи рентабельн",
            "сравни рентабельн",
            "рентабельность продаж",
        ]);
        if !explicit_rev {
            q.ops.retain(|op| *op != Revenue);
        }
        if !explicit_margin {
            q.ops.retain(|op| *op != Margin);
        }
    }
}

fn extract_rate_scenarios(s: &str) -> Option<(Vec<RateVariant>, bool, Option<String>)> {
    static ALT_SPLIT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:\s+против\s+|\s+или\s+|\s+либо\s+|;\s*|\bвариант\s*[12абab]?\s*[:.-]?|\bальтернатив\w*\s*[12абab]?\s*[:.-]?|\bсценари\w*\s*[12абab]?\s*[:.-]?)").unwrap()
    });
    static PART_SPLIT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[?!]+|[,.]+\s+|\s+(?:а|и|при)\s+").unwrap());
    static PCT_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(-?\d+(?:[.,]\d+)?)\s*(?:%|процент\w*)").unwrap());
    static WORD_NUM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(один|два|три|четыре|пять|шесть|семь|восемь|девять|десять)\s+процент\w*")
            .unwrap()
    });

    let rev_words = ["выруч", "продаж", "оборот", "реализац"];
    let cost_words = ["себестоим", "затрат", "расход", "закуп"];
    let scenario_cues = [
        "если",
        "при неизмен",
        "без изменен",
        "не измен",
        "неизменн",
        "останутся прежн",
        "останется прежн",
        "что будет",
        "каким станет",
        "какой станет",
        "пересчитай",
        "прогноз",
        "сценари",
        "альтернатив",
        "какой вариант",
        "что выгоднее",
        "какой выгоднее",
        "вырастет",
        "увеличится",
        "поднимется",
        "снизится",
        "уменьшится",
        "сократится",
        "при росте",
        "при снижен",
        "при увеличен",
        "при уменьшен",
        "при сокращен",
        "затраты неизмен",
        "выручка неизмен",
    ];
    let has_rev = rev_words.iter().any(|w| s.contains(w));
    let has_cost = cost_words.iter().any(|w| s.contains(w));
    if (!has_rev && !has_cost) || !scenario_cues.iter().any(|c| s.contains(c)) {
        return None;
    }

    let parse_pct = |part: &str| -> Option<Decimal> {
        if let Some(cap) = PCT_RE.captures(part)
            && let Ok(n) = cap[1].replace(',', ".").parse::<Decimal>()
        {
            return Some(n / Decimal::ONE_HUNDRED);
        }
        if let Some(cap) = WORD_NUM.captures(part) {
            let n = match &cap[1] {
                "один" => 1,
                "два" => 2,
                "три" => 3,
                "четыре" => 4,
                "пять" => 5,
                "шесть" => 6,
                "семь" => 7,
                "восемь" => 8,
                "девять" => 9,
                "десять" => 10,
                _ => 0,
            };
            if n > 0 {
                return Some(Decimal::from(n) / Decimal::ONE_HUNDRED);
            }
        }
        None
    };

    let dir_sign = |part: &str| -> i8 {
        let down = [
            "сниз",
            "сниж",
            "уменьш",
            "сократ",
            "сокращ",
            "упад",
            "паден",
            "ниже",
            "минус",
            "дешев",
        ]
        .iter()
        .any(|w| part.contains(w));
        let up = [
            "выраст",
            "увелич",
            "рост",
            "подним",
            "повыс",
            "повыш",
            "прирост",
            "выше",
            "плюс",
            "дорож",
        ]
        .iter()
        .any(|w| part.contains(w));
        match (up, down) {
            (false, true) => -1,
            (true, false) => 1,
            _ => 0,
        }
    };

    let is_unchanged = |part: &str| -> bool {
        [
            "неизмен",
            "без изменен",
            "не измен",
            "прежн",
            "тем же",
            "том же уровн",
            "фиксир",
        ]
        .iter()
        .any(|w| part.contains(w))
    };

    let parse_variant = |chunk: &str| -> Option<RateVariant> {
        let mut sales_delta = Decimal::ZERO;
        let mut cost_delta = Decimal::ZERO;
        let mut sales_unchanged = false;
        let mut cost_unchanged = false;
        let mut any_change = false;
        let mut raw_pieces: Vec<String> = Vec::new();

        for seg in PART_SPLIT.split(chunk) {
            let seg = seg.trim();
            if seg.is_empty() {
                continue;
            }
            let r_pos = rev_words.iter().filter_map(|w| seg.find(w)).min();
            let c_pos = cost_words.iter().filter_map(|w| seg.find(w)).min();
            if let (Some(rp), Some(cp)) = (r_pos, c_pos) {
                // Split combined clauses like "при неизменных затратах выручка вырастет на 7%"
                let split_at = rp.max(cp);
                let mut left_end = split_at;
                if let Some(prev_ws) = seg[..split_at].rfind(char::is_whitespace) {
                    let prev_tok = seg[..prev_ws].trim();
                    if let Some(w_start) = prev_tok.rfind(char::is_whitespace) {
                        let last_w = prev_tok[w_start + 1..].trim();
                        if ["при", "рост", "снижен", "увеличен", "уменьшен", "неизмен"]
                            .iter()
                            .any(|k| last_w.starts_with(k))
                        {
                            left_end = w_start;
                        }
                    } else {
                        left_end = prev_ws;
                    }
                }
                raw_pieces.push(seg[..left_end].trim().to_owned());
                raw_pieces.push(seg[left_end..].trim().to_owned());
            } else {
                raw_pieces.push(seg.to_owned());
            }
        }

        for piece in raw_pieces {
            let is_rev = rev_words.iter().any(|w| piece.contains(w));
            let is_cost = cost_words.iter().any(|w| piece.contains(w));
            if is_rev == is_cost {
                if parse_pct(&piece).is_some() {
                    return None;
                }
                continue;
            }
            if (is_rev && (sales_unchanged || !sales_delta.is_zero()))
                || (is_cost && (cost_unchanged || !cost_delta.is_zero()))
                || PCT_RE.find_iter(&piece).count() + WORD_NUM.find_iter(&piece).count() > 1
            {
                return None;
            }
            if is_unchanged(&piece) && parse_pct(&piece).is_none() {
                if is_rev {
                    sales_unchanged = true;
                    sales_delta = Decimal::ZERO;
                } else {
                    cost_unchanged = true;
                    cost_delta = Decimal::ZERO;
                }
                continue;
            }
            if let Some(pct) = parse_pct(&piece) {
                let sign = if pct < Decimal::ZERO {
                    -1
                } else {
                    dir_sign(&piece)
                };
                if sign == 0
                    || is_unchanged(&piece)
                    || (pct.is_sign_negative() && dir_sign(&piece) > 0)
                {
                    return None;
                }
                let signed = if pct < Decimal::ZERO {
                    pct
                } else {
                    pct * Decimal::from(sign)
                };
                if signed <= Decimal::NEGATIVE_ONE || signed > Decimal::from(10) {
                    return None;
                }
                if is_rev {
                    sales_delta = signed;
                    sales_unchanged = false;
                } else {
                    cost_delta = signed;
                    cost_unchanged = false;
                }
                any_change = true;
            } else if dir_sign(&piece) != 0 {
                return None;
            }
        }
        if !any_change {
            return None;
        }
        if sales_delta == Decimal::ZERO {
            sales_unchanged = true;
        }
        if cost_delta == Decimal::ZERO {
            cost_unchanged = true;
        }
        Some(RateVariant {
            sales_delta,
            cost_delta,
            sales_unchanged,
            cost_unchanged,
        })
    };

    let raw_alts: Vec<&str> = ALT_SPLIT
        .split(s)
        .map(str::trim)
        .filter(|c| {
            rev_words.iter().chain(&cost_words).any(|w| c.contains(w)) || parse_pct(c).is_some()
        })
        .collect();
    let compare_alternatives = raw_alts.len() > 1;
    let variants = raw_alts
        .iter()
        .copied()
        .map(parse_variant)
        .collect::<Option<Vec<_>>>();
    let Some(variants) = variants.filter(|v| (1..=2).contains(&v.len())) else {
        if parse_pct(s).is_some()
            || [
                "если",
                "пересчитай",
                "прогноз",
                "сценари",
                "выгоднее",
                "что будет",
                "вырастет",
                "снизится",
            ]
            .iter()
            .any(|w| s.contains(w))
        {
            return Some((
                Vec::new(),
                false,
                Some(
                    "Укажите направление и процент каждого изменения выручки или себестоимости для одного или двух вариантов."
                        .into(),
                ),
            ));
        }
        return None;
    };

    Some((variants, compare_alternatives, None))
}
