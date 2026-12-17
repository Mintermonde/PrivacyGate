use chrono::{Datelike, Days, Months, NaiveDate};
use regex::Regex;
use std::sync::LazyLock;

const MONTHS: [&str; 12] = [
    "январ",
    "феврал",
    "март",
    "апрел",
    "ма",
    "июн",
    "июл",
    "август",
    "сентябр",
    "октябр",
    "ноябр",
    "декабр",
];

type Period = (String, String);
fn span(start: NaiveDate, end: NaiveDate) -> Period {
    (start.to_string(), end.to_string())
}

fn months(y: i32, m: u32, n: u32) -> Option<Period> {
    let a = NaiveDate::from_ymd_opt(y, m, 1)?;
    Some(span(a, a.checked_add_months(Months::new(n))?.pred_opt()?))
}

pub fn periods(s: &str, today: NaiveDate) -> Option<Vec<Period>> {
    static DATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"\b(?:(?P<date>20\d\d-\d\d?-\d\d?|\d\d?[./]\d\d?[./]20\d\d)",
        r"|(?:(?P<day>[0-9]{1,2})\s+)?(?P<month>январ(?:[ьяею]|ск\w*)|феврал(?:[ьяею]|ьск\w*)|март(?:[аеу]?|овск\w*)|апрел(?:[ьяею]|ьск\w*)|ма(?:[йяею]|йск\w*)|ию[нл](?:[ьяею]|ьск\w*)|август(?:[аеу]?|овск\w*)|(?:(?:сент|окт|но)я|дека)бр(?:[ьяею]|ьск\w*))",
        r"|(?P<num>[1-4]|iv|iii|ii|i|перв\w*|втор\w*|трет\w*|четверт\w*)(?:-?[йем])?\s+(?P<part>квартал\w*|полугоди\w*))\b(?:\s+(?P<year>20\d\d)\b)?"
    )).unwrap()
    });
    static YEAR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:^|\s)(20[0-9]{2})(?:\s*(?:г\.?|год\w*)\b|[?!.,]?$)").unwrap()
    });
    let year = YEAR.captures(s).and_then(|c| c[1].parse().ok());
    let y = year.unwrap_or(today.year());
    let mut list = Vec::new();
    for c in DATE.captures_iter(s) {
        let y = c
            .name("year")
            .and_then(|v| v.as_str().parse().ok())
            .unwrap_or(y);
        let bounds = if let Some(v) = c.name("date") {
            let t = v.as_str().replace('/', ".");
            let d = NaiveDate::parse_from_str(&t, "%Y-%m-%d")
                .or_else(|_| NaiveDate::parse_from_str(&t, "%d.%m.%Y"))
                .ok()?;
            span(d, d)
        } else if let Some(v) = c.name("month") {
            let m = MONTHS.iter().position(|p| v.as_str().starts_with(p))? as u32 + 1;
            if let Some(day) = c.name("day") {
                let d = NaiveDate::from_ymd_opt(y, m, day.as_str().parse().ok()?)?;
                span(d, d)
            } else {
                months(y, m, 1)?
            }
        } else {
            let n = match &c["num"] {
                "1" | "i" => 1,
                "2" | "ii" => 2,
                "3" | "iii" => 3,
                "4" | "iv" => 4,
                v if v.starts_with("перв") => 1,
                v if v.starts_with("втор") => 2,
                v if v.starts_with("трет") => 3,
                _ => 4,
            };
            let width = if c["part"].starts_with("кварт") {
                3
            } else {
                6
            };
            months(y, (n - 1) * width + 1, width)?
        };
        list.push(bounds);
    }
    if list.len() > 1
        && DATE
            .find_iter(s)
            .take(2)
            .collect::<Vec<_>>()
            .windows(2)
            .any(|p| {
                matches!(
                    s[p[0].end()..p[1].start()].trim(),
                    "-" | "—" | "–" | "по" | "до"
                )
            })
    {
        let end = list.pop()?.1;
        if end < list[0].0 {
            return None;
        }
        list.truncate(1);
        list[0].1 = end;
    }
    if list.is_empty() {
        if s.contains("квартал") && !s.contains("по квартал") && !s.contains("поквартал")
        {
            let first = NaiveDate::from_ymd_opt(today.year(), today.month0() / 3 * 3 + 1, 1)?;
            let d = if ["последн", "предыдущ", "прошл", "завершенн"]
                .iter()
                .any(|k| s.contains(k))
            {
                first.checked_sub_months(Months::new(3))?
            } else if s.contains("текущ") || s.contains("этот") {
                first
            } else {
                return None;
            };
            list.push(months(d.year(), d.month(), 3)?);
        } else if s.contains("сегодня") || s.contains("вчера") || s.contains("завтра")
        {
            let d = if s.contains("вчера") {
                today.pred_opt()?
            } else if s.contains("завтра") {
                today.succ_opt()?
            } else {
                today
            };
            list.push(span(d, d));
        } else if s.contains("месяц") && !s.contains("по месяц") && !s.contains("помесяч")
        {
            let d = if s.contains("прошл") || s.contains("предыдущ") {
                today.checked_sub_months(Months::new(1))?
            } else {
                today
            };
            list.push(months(d.year(), d.month(), 1)?);
        } else if s.contains("недел") {
            let a = today.checked_sub_days(Days::new(
                today.weekday().num_days_from_monday() as u64
                    + if s.contains("прошл") { 7 } else { 0 },
            ))?;
            list.push(span(a, a.checked_add_days(Days::new(6))?));
        } else if year.is_some() || s.contains("этом году") || s.contains("этот год")
        {
            list.push(months(y, 1, 12)?);
        }
    }
    let mut dedup = Vec::with_capacity(list.len());
    for period in list {
        if !dedup.contains(&period) {
            dedup.push(period);
        }
    }
    Some(dedup)
}
