use crate::{Group, Operation::*, Request, Sort, parse};
use chrono::{Datelike, Days, Months, NaiveDate};
use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone)]
pub struct Context {
    pub requests: Vec<Request>,
    pub keys: Vec<String>,
}

fn domain(s: &str) -> Option<Group> {
    let has = |words: &[&str]| words.iter().any(|w| s.contains(w));
    if has(&["долг", "задолж", "должни", "дебитор"]) {
        Some(Group::Customer)
    } else if (s.split_whitespace().any(|w| w.starts_with("остат"))
        || has(&["складских позици", "запас"]))
        && !has(&["оплат", "платеж"])
    {
        Some(Group::ItemWarehouse)
    } else if has(&[
        "выруч",
        "прибыл",
        "себестоим",
        "маржинал",
        "оборот",
        "средний чек",
        "рентабельн",
    ]) {
        Some(Group::Period)
    } else if has(&["жалоб", "претенз"]) {
        Some(Group::Reason)
    } else {
        None
    }
}

// Keep coordinated measures together; never distribute a filter over unrelated sources.
pub fn branches(root: Request) -> Vec<Request> {
    static SEP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)(?:[.;,!?]\s+|\s+(?:и|а также|затем)\s+)").unwrap());
    if root.semantic.blocked
        || root
            .ops
            .iter()
            .any(|op| matches!(op, Invoice | Reminder | Reconciliation | Shortage))
    {
        return vec![root];
    }
    let raw = root.raw.expose_local();
    let mut groups = Vec::<(Group, usize)>::new();
    let mut end = raw.len();
    let mut start = 0;
    for (stop, next) in SEP
        .find_iter(raw)
        .map(|m| (m.start(), m.end()))
        .chain([(raw.len(), raw.len())])
    {
        let part = raw[start..stop].to_lowercase();
        if (part.starts_with("раздели ответ") || part.starts_with("разбей ответ"))
            && !groups.is_empty()
            && part.contains("блок")
            && !part.contains(['.', ';'])
        {
            if raw[stop..]
                .split(['.', ';', '!', '?'])
                .skip(1)
                .any(|s| !s.trim().is_empty())
            {
                let mut request = root;
                request.clarify =
                    Some("Укажите содержание разделов перед инструкцией об оформлении.".into());
                return vec![request];
            }
            end = start;
            break;
        }
        if let Some(g) = domain(&part)
            && groups.last().is_none_or(|(prev, _)| *prev != g)
        {
            groups.push((g, if groups.is_empty() { 0 } else { start }));
        }
        start = next;
    }
    if groups.len() < 2 {
        return vec![root];
    }
    let mut result = Vec::new();
    for (i, &(_, start)) in groups.iter().enumerate() {
        let stop = groups.get(i + 1).map_or(end, |v| v.1);
        let part = raw[start..stop]
            .trim_end_matches([' ', ',', '.', ';'])
            .trim_end_matches(" и");
        let mut q = parse(part.into(), root.today);
        if q.ops.is_empty() {
            q.unsupported
                .push("Не распознана отдельная часть отчёта.".into());
        }
        result.push(q);
    }
    result
}

fn previous(a: &str, b: &str) -> Option<(String, String)> {
    let from = a.parse::<NaiveDate>().ok()?;
    let through = b.parse::<NaiveDate>().ok()?;
    let last = from.pred_opt()?;
    let first = if from.day() == 1 && through.succ_opt()?.day() == 1 {
        let width =
            (through.year() - from.year()) * 12 + through.month() as i32 - from.month() as i32 + 1;
        from.checked_sub_months(Months::new(width.try_into().ok()?))?
    } else {
        last.checked_sub_days(Days::new((through - from).num_days().try_into().ok()?))?
    };
    Some((first.to_string(), last.to_string()))
}

pub fn resolve_turn(input: Request, context: Option<&Context>) -> Result<Vec<Request>, String> {
    let s = input.text.trim();
    let has = |words: &[&str]| words.iter().any(|w| s.contains(w));
    let pending = context
        .and_then(|c| c.requests.first())
        .is_some_and(|q| q.semantic.ambiguous_profit);
    let choose = pending
        && has(&["валов", "маржинал", "в рубл", "в процент"])
        && !has(&[
            "заказ",
            "долг",
            "выруч",
            "склад",
            "задолж",
            "телефон",
            "почт",
        ])
        && s.split_whitespace().count() <= 6;
    let follow = choose
        || [
            "а теперь",
            "оставь",
            "теперь только",
            "за предыдущ",
            "за прошл",
            "а если порог",
            "увеличь порог",
            "добавь",
            "убери",
            "исключи",
            "посчитай их",
            "рассчитай их",
            "сравни с прошл",
            "сравни с предыдущ",
            "покажи это",
            "только для выбран",
            "их общ",
            "только перв",
        ]
        .iter()
        .any(|v| s.starts_with(v));
    if !follow || input.semantic.blocked {
        return Ok(branches(input));
    }
    if let Some(message) = &input.clarify
        && (input.semantic.filtered()
            || message.contains("лимит")
            || message.contains("порядок сортировки"))
    {
        return Err(message.clone());
    }
    let ctx = context
        .ok_or("К какому результату относится уточнение? Сначала выполните запрос в этом чате.")?;
    if ctx.requests.len() != 1 {
        return Err("Уточните один раздел предыдущего отчёта и показатель.".into());
    }
    let mut q = ctx.requests[0].clone();
    if (s.starts_with("убери ") || s.starts_with("исключи "))
        && q.ops == [Orders]
        && q.semantic.group == Group::Customer
        && has(&["телефон", "почт", "контакт"])
    {
        if has(&["телефон", "контакт"]) {
            q.semantic.phone = false;
        }
        if has(&["почт", "контакт"]) {
            q.semantic.email = false;
        }
        return Ok(vec![q]);
    }
    if has(&[
        "телефон",
        "почт",
        "паспорт",
        "адрес",
        "фио",
        "контакт",
        "инн",
        "снилс",
        "⟦",
    ]) || !input.unsupported.is_empty()
    {
        return Err(
            "Для изменения списка полей сформулируйте новый самостоятельный запрос.".into(),
        );
    }
    if choose {
        let margin = has(&["маржинал", "процент"]);
        if margin && has(&["валов", "рубл"]) {
            return Err("Выберите один критерий: валовая прибыль или маржинальность.".into());
        }
        q.ops = vec![if margin { Margin } else { Profit }];
        q.semantic.ambiguous_profit = false;
        q.clarify = None;
        q.semantic.sort = Some(Sort::Desc);
        q.limit = input.limit.or(q.limit);
        return Ok(vec![q]);
    }
    if pending {
        return Err("Сначала выберите валовую прибыль или маржинальность.".into());
    }
    let mut changed = false;
    if has(&[
        "предыдущий месяц",
        "прошлый месяц",
        "прошлым период",
        "предыдущим период",
    ]) {
        if !q.op_periods.is_empty() || q.periods.len() > 1 {
            return Err("Укажите один базовый период сравнения.".into());
        }
        let compare = s.contains("сравни");
        if compare && q.semantic.group != Group::Period {
            return Err("Сравнение доступно для финансовых показателей по периодам.".into());
        }
        let span = if let Some((a, b)) = q.periods.first() {
            previous(a, b).ok_or("Уточните базовый период.")?
        } else if !compare {
            input.periods.first().cloned().ok_or("Уточните месяц.")?
        } else {
            return Err("Какой период использовать как базовый?".into());
        };
        if compare {
            q.periods.insert(0, span);
            q.semantic.compare = true;
        } else {
            q.periods = vec![span];
        }
        changed = true;
    }
    if has(&["вдвое", "в два раза"]) && s.contains("порог") {
        q.semantic
            .double_threshold()
            .ok_or("Укажите один исходный порог для удвоения.")?;
        changed = true;
    }
    if s.contains("себестоим") && s.contains("добав") {
        if q.semantic.group != Group::Period {
            return Err("К какому отчёту по продажам добавить себестоимость?".into());
        }
        q.semantic.cost = true;
        if !q.ops.contains(&Profit) {
            q.ops.push(Profit)
        }
        changed = true;
    }
    if s.starts_with("убери ") || s.starts_with("исключи ") {
        if !q.ops.contains(&Stock) || q.warehouse.is_some() {
            return Err("Укажите исходную выборку складов.".into());
        }
        q.semantic.exclude_warehouse = Some(
            s.split_once(' ')
                .unwrap()
                .1
                .trim_end_matches(['.', '?'])
                .to_owned(),
        );
        changed = true;
    }
    if let Some(sort) = input.semantic.sort
        && matches!(q.semantic.group, Group::Customer | Group::ItemWarehouse)
    {
        q.semantic.sort = Some(sort);
        changed = true;
    }
    if input.limit.is_some() || has(&[" их ", "их общ", "выбранн", "первых"]) {
        if ctx.keys.is_empty()
            || ctx.keys.len() > 1000
            || !matches!(q.semantic.group, Group::Customer | Group::ItemWarehouse)
        {
            return Err("Не найден однозначный предыдущий список для отбора.".into());
        }
        if has(&["клиент", "контрагент", "долг", "задолж"]) && q.semantic.group != Group::Customer
            || input.limit.is_some_and(|n| n > ctx.keys.len())
        {
            return Err(
                "Нужная выборка выходит за пределы предыдущего результата. Задайте новый запрос."
                    .into(),
            );
        }
        if has(&["долг", "задолж"]) && !q.ops.contains(&Debt) {
            if input.ops != [Debt] || input.semantic.filtered() || input.clarify.is_some() {
                return Err("Уточните один показатель для выбранных клиентов.".into());
            }
            q = input.clone();
            if q.periods.is_empty() {
                q.periods.push(("0001-01-01".into(), q.today.to_string()));
            }
        }
        q.semantic.selected = ctx.keys.clone();
        q.limit = input.limit.or(q.limit);
        q.semantic.goals.selected_sum |= has(&["сумм", "общий", "общую"]);
        q.semantic.goals.share |= input.semantic.goals.share;
        changed = true;
    }
    if !changed
        || input.semantic.filtered()
        || input
            .ops
            .iter()
            .any(|op| !q.ops.contains(op) && *op != Contacts)
    {
        return Err("Не удалось однозначно изменить предыдущий план. Укажите показатель и изменяемое условие.".into());
    }
    Ok(vec![q])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn query(text: &str) -> Request {
        parse(text.into(), "2026-01-03".parse().unwrap())
    }
    #[test]
    fn scoped_report() {
        let b = branches(query(
            "Выручка и прибыль за июнь 2025 года, текущая задолженность трех крупнейших должников и количество складских позиций с остатком менее 12 единиц",
        ));
        assert_eq!(b.len(), 3);
        assert_eq!(b[0].periods[0].0, "2025-06-01");
        assert_eq!(b[1].limit, Some(3));
        assert_eq!(b[1].periods[0].1, "2026-01-03");
        assert!(b[2].semantic.filtered());
        assert!(b[2].ops.contains(&Stock));
        assert!(b.iter().all(|q| q.clarify.is_none()));
    }
    #[test]
    fn context_is_bounded() {
        let follow = || query("А теперь только первых двух");
        assert!(resolve_turn(follow(), None).is_err());
        let ctx = Context {
            requests: vec![query("Топ-3 должников с долгом свыше 0,5 млн")],
            keys: vec!["a".into(), "b".into(), "c".into()],
        };
        let result = resolve_turn(follow(), Some(&ctx)).unwrap();
        assert_eq!(result[0].limit, Some(2));
        assert!(!result[0].semantic.accepts(500000.into()));
        assert_eq!(result[0].semantic.selected.len(), 3);
        assert!(resolve_turn(query("Добавь их телефоны"), Some(&ctx)).is_err());
        assert_eq!(
            query("Прибыль за последний квартал").periods[0].0,
            "2025-10-01"
        );
    }
}
