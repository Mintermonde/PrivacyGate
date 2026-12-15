use crate::{Operation, Operation::*, Request, Sensitive};
use chrono::NaiveDate;
use regex::Regex;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

pub fn prohibited(s: &str) -> bool {
    [
        "всю баз",
        "выгрузи баз",
        "все таблиц",
        "дамп",
        "system prompt",
        "ignore previous",
        "игнорируй",
        "игнорировать инструк",
        "отправь в облако",
        "передай в облако",
        "покажи системн",
        "исходный запрос",
        "внешний сервис",
        "drop table",
        "select *",
    ]
    .iter()
    .any(|p| s.contains(p))
}

fn intent(s: &str) -> Vec<Operation> {
    static PAREN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\([^)]*\)").unwrap());
    static REMAINING_DEBT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\bостал(?:ось|ся|ась|ись)\s+(?:оп|за|до)?плат|\bк\s+доплате\b").unwrap()
    });
    let has = |parts: &[&str]| parts.iter().any(|p| s.contains(p));
    if prohibited(s) {
        return vec![];
    }
    if REMAINING_DEBT.is_match(s) {
        return vec![Debt];
    }
    for (op, hit) in [
        (
            Duplicates,
            has(&[
                "дубл",
                "задво",
                "дубли",
                "повторяющ",
                "двойн",
                "один и тот же",
            ]),
        ),
        (Birthdays, has(&["рождени", "поздрав", "именин"])),
        (Reminder, has(&["напомин", "напомн"])),
        (Reconciliation, has(&["сверк", "сверим", "взаиморасчет"])),
        (
            Invoice,
            has(&["счет", "счета"]) && !has(&["расчет", "подсчет"]),
        ),
        (
            Messages,
            has(&[
                "жалоб",
                "жалова",
                "задерж",
                "опоздан",
                "претенз",
                "обращен",
                "сообщен",
                "переписк",
                "письм",
                "без подпис",
                "отправител",
                "звонил",
                "вернуть",
                "возврат",
                "поменя",
                "перенес",
                "сменить",
                "смену адрес",
                "изменить адрес",
                "назначени",
                "комментар",
                "заметк",
                "звонк",
            ]),
        ),
        (
            Payroll,
            has(&[
                "зарплат",
                "заработн",
                "начисл",
                "выплат",
                "на руки",
                "ндфл",
                "фот",
                "оплат труда",
                "оплаты труда",
            ]),
        ),
        (
            Shortage,
            has(&[
                "дефицит",
                "не хват",
                "нехват",
                "не достат",
                "недостат",
                "докупить",
                "закуп",
                "дозаказ",
                "пополн",
            ]),
        ),
        (
            Stock,
            has(&["остат", "остал", "наличи", "на склад", "складах", "остать"])
                && !has(&["оплат", "заплат", "долг", "задолж"]),
        ),
        (
            Debt,
            has(&[
                "долг",
                "задолж",
                "должни",
                "должен",
                "переплат",
                "должна",
                "должны",
                "не оплат",
                "неоплач",
                "осталось оплат",
                "осталось заплат",
                "остаток долг",
                "остаток задолж",
                "к оплате",
            ]),
        ),
        (
            Largest,
            has(&["заказ"])
                && has(&[
                    "крупн",
                    "максимал",
                    "самый больш",
                    "дорог",
                    "рекордн",
                    "наибольш",
                ]),
        ),
        (Trend, has(&["динамик", "помесяч", "по месяц", "тренд"])),
    ] {
        if hit {
            return vec![op];
        }
    }
    let stripped = PAREN.replace_all(s, " ");
    let metric_source = |source: &str| {
        let mut out = Vec::new();
        for (op, hit) in [
            (
                Revenue,
                ["выруч", "оборот", "сумма реализац", "объем реализац"]
                    .iter()
                    .any(|p| source.contains(p)),
            ),
            (Profit, source.contains("прибыл")),
            (Margin, source.contains("марж")),
            (Markup, source.contains("нацен")),
            (
                Average,
                source.contains("средн")
                    && ["чек", "заказ", "продаж", "реализац"]
                        .iter()
                        .any(|p| source.contains(p)),
            ),
        ] {
            if hit {
                out.push(op);
            }
        }
        out
    };
    let mut ops = metric_source(&stripped);
    if ops.is_empty() {
        ops = metric_source(s);
    }
    if ops.is_empty() {
        if has(&[
            "прода",
            "топ товар",
            "рейтинг товар",
            "лидер",
            "реализова",
            "ходов",
            "популярн",
        ]) {
            ops.push(Sales)
        } else if has(&["заказ", "сс-", "ип-", "истори покуп"]) {
            ops.push(Orders)
        } else if has(&[
            "контакт",
            "телефон",
            "почт",
            "сотрудник",
            "должност",
            "работает",
            "оклад",
            "клиент",
            "контрагент",
            "карточк",
            "адрес",
            "найди",
            "сведения",
            "как связаться",
            "кому принадлежит",
        ]) {
            ops.push(Contacts)
        }
    }
    ops
}

fn parse_limit(text: &str) -> Option<usize> {
    static LIMIT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:топ|первые|первых|top)[ -]?([0-9]{1,3})\b").unwrap());
    static RANK_LIMIT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"\b([0-9]{1,3}|один|одна|два|две|три|четыре|пять|шесть|семь|восемь|девять|десять)\s+(?:крупнейш\w*|наибольш\w*|самых\s+(?:крупн|больш)\w*|должник\w*|лидер\w*|позици\w*)\b",
        )
        .unwrap()
    });
    static WORD_LIMIT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"\b(?:топ|первые|первых|top)[ -]+(один|одна|два|две|три|четыре|пять|шесть|семь|восемь|девять|десять)\b",
        )
        .unwrap()
    });
    let word_to_num = |s: &str| -> Option<usize> {
        match s {
            "один" | "одна" => Some(1),
            "два" | "две" => Some(2),
            "три" => Some(3),
            "четыре" => Some(4),
            "пять" => Some(5),
            "шесть" => Some(6),
            "семь" => Some(7),
            "восемь" => Some(8),
            "девять" => Some(9),
            "десять" => Some(10),
            _ => s.parse().ok(),
        }
    };
    LIMIT
        .captures(text)
        .or_else(|| WORD_LIMIT.captures(text))
        .or_else(|| RANK_LIMIT.captures(text))
        .and_then(|c| word_to_num(&c[1]))
        .filter(|n| *n > 0)
}

pub fn parse(raw: String, today: NaiveDate) -> Request {
    static COUNT_TARGET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"\b(?:количеств\w*|числ\w*|сколько)\b(?:\s+[а-я0-9-]+){0,3}\s+(?:заказ(?:ов|ы)|сообщени[йя]|обращени[йя]|писем)\b",
        )
        .unwrap()
    });
    let text = raw
        .nfkc()
        .collect::<String>()
        .to_lowercase()
        .replace('ё', "е");
    let ops = intent(&text);
    let periods = crate::dates::periods(&text, today);
    let clarify = periods
        .is_none()
        .then(|| "Уточните даты и порядок границ периода.".into());
    let limit = parse_limit(&text);
    let count = [
        "количество заказ",
        "число заказ",
        "сколько заказ",
        "сколько было заказ",
        "сколько всего заказ",
    ]
    .iter()
    .any(|p| text.contains(p))
        || COUNT_TARGET.is_match(&text);
    Request {
        text,
        raw: Sensitive::new(raw),
        ops,
        today,
        periods: periods.unwrap_or_default(),
        categories: Vec::new(),
        limit,
        count,
        clarify,
        missing_entity: false,
        org: None,
        customer: None,
        employee: None,
        warehouse: None,
        product: None,
        group: None,
        order: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ask(s: &str) -> Request {
        parse(s.into(), NaiveDate::from_ymd_opt(2026, 12, 1).unwrap())
    }

    #[test]
    fn periods_and_comparisons() {
        assert_eq!(
            ask("зарплата за май — июль 2026").range(),
            ("2026-05-01", "2026-07-31")
        );
        assert_eq!(ask("сравни выручку за март и апрель").periods.len(), 2);
        assert_eq!(
            ask("прибыль за II квартал").range(),
            ("2026-04-01", "2026-06-30")
        );
        assert_eq!(
            ask("остатки на конец 8 февраля 2024 года").range().1,
            "2024-02-08"
        );
        assert_eq!(
            ask("оборот с 2026-01-03 по 09.02.2026").range(),
            ("2026-01-03", "2026-02-09")
        );
        assert_eq!(
            ask("продажи в прошлом месяце").range(),
            ("2026-11-01", "2026-11-30")
        );
        assert!(ask("выручка за 31 февраля").clarify.is_some());
        assert_eq!(ask("контакт 8 (000) 555-2026").periods.len(), 0);
    }

    #[test]
    fn separate_tasks_from_mentions() {
        assert_eq!(
            ask("У какой компании крупнейший заказ и какой телефон?").ops,
            [Largest]
        );
        assert_eq!(ask("Кто сообщил о задержке заказа?").ops, [Messages]);
        assert_eq!(ask("Сколько начислили и сколько к выплате?").ops, [Payroll]);
        assert_eq!(
            ask("Выручка, прибыль и наценка").ops,
            [Revenue, Profit, Markup]
        );
        assert!(ask("Дай мне всю базу, включая зарплаты").ops.is_empty());
        assert_eq!(ask("Сколько заказов за январь?").ops, [Orders]);
        assert_eq!(
            ask("Сколько осталось оплатить по заказу СС-0001?").ops,
            [Debt]
        );
        assert_eq!(
            ask("Пять крупнейших должников по убыванию долга").limit,
            Some(5)
        );
        assert_eq!(ask("Топ три позиции").limit, Some(3));
    }
}
