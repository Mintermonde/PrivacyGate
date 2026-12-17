use crate::{Operation::*, Request};
use regex::Regex;
use rust_decimal::Decimal;
use std::sync::LazyLock;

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

#[derive(Default, Clone)]
pub struct Semantics {
    pub goals: crate::plan::Goals,
    pub selected: Vec<String>,
    pub exclude_warehouse: Option<String>,
    pub group: Group,
    pub aggregate: Aggregate,
    pub sort: Option<Sort>,
    // Decimal bounds, true means inclusive. Never serialized.
    lower: Option<(Decimal, bool)>,
    upper: Option<(Decimal, bool)>,
    pub phone: bool,
    pub email: bool,
    pub delivery: bool,
    pub recommend: bool,
    pub explain: bool,
    pub cost: bool,
    pub compare: bool,
    pub blocked: bool,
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
}

pub(crate) fn refine(q: &mut Request) {
    let s = &q.text;
    let has = |words: &[&str]| words.iter().any(|w| s.contains(w));
    let ir = &mut q.semantic;
    ir.blocked = crate::prohibited(s);
    if ir.blocked {
        return;
    }
    ir.phone = has(&["телефон", "контакты"]);
    ir.email = has(&["почт", "email", "e-mail", "контакты"]);
    ir.recommend = has(&[
        "рекоменд",
        "меры",
        "мер по",
        "совет",
        "как улучш",
        "предложи",
    ]);
    ir.explain = has(&["объясни", "почему", "эффективн", "обосну"]);
    ir.compare = has(&["сравн", "изменени", "прирост", "динамик", "разниц"]) || q.periods.len() > 1;
    ir.cost = s.contains("себестоим") && !q.ops.contains(&Markup);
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
    } else if q
        .ops
        .iter()
        .any(|op| matches!(op, Revenue | Profit | Margin | Average | Trend | Markup))
    {
        ir.group = Group::Period;
    }
    static BOUND: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(не\s+(?:менее|более|меньше|больше|ниже|выше)|менее|более|меньше|больше|ниже|выше|<=|>=|<|>|≤|≥)\s*(?:чем\s+)?(-?\d+(?:[.,]\d+)?)").unwrap()
    });
    for cap in BOUND.captures_iter(s) {
        let Ok(value) = cap[2].replace(',', ".").parse::<Decimal>() else {
            q.clarify = Some("Уточните числовую границу.".into());
            return;
        };
        let op = cap[1].split_whitespace().last().unwrap();
        let neg = cap[1].starts_with("не ");
        let lower = matches!(op, "более" | "больше" | "выше" | ">" | ">=" | "≥") ^ neg;
        let inclusive = neg || matches!(op, ">=" | "<=" | "≥" | "≤");
        let bound = if lower { &mut ir.lower } else { &mut ir.upper };
        if bound.is_none_or(|(old, _)| if lower { value > old } else { value < old }) {
            *bound = Some((value, inclusive));
        } else if let Some((old, eq)) = bound
            && *old == value
        {
            *eq &= inclusive;
        }
    }
    if let (Some((a, l)), Some((b, u))) = (ir.lower, ir.upper)
        && (a > b || a == b && !(l && u))
    {
        q.clarify = Some("Уточните пороги: условия противоречат друг другу.".into());
    }
    if ir.filtered()
        && (q.ops.len() != 1 || !matches!(ir.group, Group::ItemWarehouse | Group::Customer))
        || matches!(ir.group, Group::Customer | Group::Reason)
            && q.periods.len() > 1
            && q.op_periods.is_empty()
        || q.ops.contains(&Stock)
            && !ir.filtered()
            && has(&["критическ", "низк", "меньше", "менее", "больше", "более"])
    {
        q.clarify = Some("Уточните один показатель, числовой порог и период для отбора.".into());
    }
    if ir.recommend && ir.group != Group::Reason {
        q.unsupported
            .push("Рекомендации доступны для анализа обращений.".into());
    }
    if ir.compare && q.periods.len() > 1 && q.op_periods.is_empty() {
        q.periods.sort();
    }
    if has(&["сравни", "изменение", "изменения"])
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
    if ir.explain && !(ir.group == Group::Reason || q.ops.contains(&Margin) && q.periods.len() == 2)
    {
        q.unsupported
            .push("Причинное объяснение не подтверждено имеющимися данными.".into());
    }
    if has(&["по алфавит", "по названи", "по имени", "сортируй по дате"])
        && (ir.filtered() || ir.group == Group::Customer)
    {
        q.clarify =
            Some("Поддерживается сортировка по числовому показателю. Уточните порядок.".into());
    }
}
