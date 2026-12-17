use crate::{Operation::*, Request};
use regex::Regex;
use sqlx::SqlitePool;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

macro_rules! re {
    ($pattern:literal) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).unwrap());
        &*RE
    }};
}

fn normalized(s: &str) -> String {
    s.nfkc()
        .collect::<String>()
        .to_lowercase()
        .replace('ё', "е")
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(|s| {
            if !s.chars().any(|c| ('а'..='я').contains(&c)) {
                return s.to_owned();
            }
            s.chars()
                .map(|c| match c {
                    'a' => 'а',
                    'c' => 'с',
                    'e' => 'е',
                    'k' => 'к',
                    'm' => 'м',
                    'o' => 'о',
                    'p' => 'р',
                    't' => 'т',
                    'x' => 'х',
                    'y' => 'у',
                    _ => c,
                })
                .collect()
        })
        .collect()
}

fn inflected(base: &str, word: &str) -> bool {
    if base == word {
        return true;
    }
    if base.chars().count() < 3 {
        return false;
    }
    if let Some(root) = base.strip_suffix('й')
        && word
            .strip_prefix(root)
            .is_some_and(|s| matches!(s, "я" | "ю" | "ем" | "е"))
    {
        return true;
    }
    let (root, endings): (_, &[_]) = match base.chars().last() {
        Some('а') if base.ends_with("ая") => {
            (&base[..base.len() - 4], &["ая", "ой", "ою", "ую"])
        }
        Some('а') => (
            base.trim_end_matches('а'),
            &["ы", "и", "е", "у", "ой", "ою"],
        ),
        Some('я') if base.ends_with("яя") => {
            (&base[..base.len() - 4], &["яя", "ей", "ею", "юю"])
        }
        Some('я') => (base.trim_end_matches('я'), &["и", "е", "ю", "ей"]),
        Some('й') if base.ends_with("ий") || base.ends_with("ый") || base.ends_with("ой") => {
            (
                &base[..base.len() - 4],
                &[
                    "ого", "его", "ому", "ему", "ом", "ем", "им", "ым", "я", "ю", "е", "и",
                ],
            )
        }
        Some('й' | 'ь') => (&base[..base.len() - 2], &["я", "ю", "е", "ем", "и"]),
        Some('ы' | 'и') => (
            &base[..base.len() - 2],
            &["", "ов", "ей", "ам", "ами", "ах", "а", "у"],
        ),
        Some('о') => (&base[..base.len() - 2], &["а", "у", "ом", "е", "ами", "ах"]),
        _ => (base, &["а", "у", "ом", "ым", "е", "ы", "и"]),
    };
    word.strip_prefix(root)
        .is_some_and(|s| endings.contains(&s))
}

fn phrase(query: &[String], name: &[String]) -> bool {
    !name.is_empty()
        && query
            .windows(name.len())
            .any(|w| name.iter().zip(w).all(|(a, b)| inflected(a, b)))
}

fn name_matches(query: &[String], desc: &str) -> bool {
    let name = words(&normalized(desc));
    if let Some((prefix, company)) = name.split_first()
        && matches!(prefix.as_str(), "ооо" | "ао" | "пао" | "зао")
    {
        return phrase(query, company);
    }
    let parts = if name.first().is_some_and(|s| s == "ип") {
        &name[1..]
    } else {
        &name
    };
    if parts.is_empty() || query.is_empty() || query.len() > parts.len() {
        return false;
    }
    if query.len() == 1 {
        return parts.iter().take(2).any(|p| inflected(p, &query[0]));
    }
    // Both surname-first and surname-last; a typo needs a second matching name.
    for pos in [0, query.len() - 1] {
        let surname = &query[pos];
        let others = if pos == 0 { &query[1..] } else { &query[..pos] };
        if others
            .iter()
            .zip(&parts[1..])
            .all(|(w, p)| inflected(p, w) || (w.chars().count() == 1 && p.starts_with(w)))
            && (inflected(&parts[0], surname)
                || (surname.chars().count() >= 6
                    && surname.len().abs_diff(parts[0].len()) <= 2
                    && strsim::osa_distance(&parts[0], surname) == 1))
        {
            return true;
        }
    }
    false
}

fn pick(
    mut matches: impl Iterator<Item = String>,
    required: bool,
    what: &str,
    q: &mut Request,
) -> Option<String> {
    let first = matches.next();
    if matches.next().is_some() || (required && first.is_none()) {
        q.clarify
            .get_or_insert_with(|| format!("Уточните {what}: нет однозначного совпадения."));
        None
    } else {
        first
    }
}

fn mark(q: &mut Request, category: &str) {
    if !q.categories.iter().any(|c| c == category) {
        q.categories.push(category.into());
    }
}

fn digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

fn phone(text: &str) -> String {
    let mut d = digits(text);
    if d.len() == 11 && d.starts_with(['7', '8']) {
        d.remove(0);
    }
    d
}

// Keep explicit name tokens (including initials), not words describing the report.
fn is_skip_word(w: &str) -> bool {
    let skip = re!(r"(?x)^(?:
        \d+|[iv]+|no|в|во|у|к|ко|о|об|обо|от|на|по|с|со|за|до|и|из|для|а|или|ли|не|ни|же|бы|без|при|про|над|под|между|через|около|после|перед|кроме|мне|нас|мы|нам|его|ее|их|он|она|ему|ей|г|
        кто|что|кем|чей|чье|чья|чьи|чьего|как|где|когда|сколько|кого|кому|чем|какой|какая|какое|какие|каких|какого|какому|каком|каким|какими|каков|какова|каково|каковы|такой|такая|такое|такие|
        дай|выведи|покажи|найди|укажи|перечисл\w*|назов\w*|подскаж\w*|сообщ\w*|уточн\w*|рассчита\w*|подсчита\w*|посчита\w*|определ\w*|сформир\w*|провер\w*|отправл\w*|зовут|называ\w*|
        нужен|нужна|нужно|нужны|есть|сделай|составь|подготовь|собери|акт|фот|фонд|ндфл|фио|инн|снилс|email|mail|тел|руб\w*|копе\w*|
        долг(?:а|у|ом|е|и|ам|ами|ах)?|должен|должна|должны|должно|
        один|одна|одно|одной|одним|два|две|три|четыре|пять|шесть|семь|восемь|девять|десять|
        весь|вся|все|всё|всю|всех|всем|всеми|этом|этой|этот|эта|эти|этих|этого|
        март(?:а|у|ом|е)?|ма[йяею]|год(?:а|у|ом|е|ы|ов|ам|ами|ах)?|рук(?:а|и|у|е|ой|ам|ами|ах)?|топ(?:а|у|ом|е|ы|ов)?|top|
        (?:январ|феврал|апрел|июн|июл|август|сентябр|октябр|ноябр|декабр|месяц|квартал|недел|дн|день|дат|рождени|сегодня|вчера|завтра|прошл|предыдущ|следующ|текущ|ближайш|последн|период|начал|конец|перв|втор|трет|четверт|
        как[аоиу]|кажд|наш|нужн|спис[ко]|сравн|сумм|общ|итог|информац|сведени|данн|сводк|расскаж|пожалуйста|найт|тако|документ|связа|привяз|принадлеж|номер|имен|фамил|карточ|поздрав|
        строк|убыван|возрастан|порядк|точн|размер|денег|деньг|средств|полн|входящ|исходящ|прям|доставк|позиц|цен|товар|услуг|наименован|назван|отчет|справк|
        остал(?:ось|ся|ась|ись)|остат(?:ок|ка|ки|ков|ку|ком|ках)|выда|погас|заплат|проси|поменя|измен|смен|
        заработ|зарплат|зп|оклад|труд|сотрудни|работ|менеджер|должност|получ|выплат|начисл|удерж|налог|
        покупа|клиент|контрагент|компани|организац|юрлиц|юридич|физлиц|физич|частн|адрес|почт|электрон|контакт|телефон|мобильн|
        заказ|истори|покупк|бы[лт]|сдела|оформ|количеств|число|крупн|максимал|наибольш|минимал|сам(?:ого|ому|ым|ых|ыми|ую|ой|ое|ая|ый|ые)?$|больш|дорог|чек|средн|реализац|выруч|оборот|прибыл|продаж|марж|нацен|валов|
        обращени|сообщени|жалоб|переписк|комментар|должн|задолж|дебитор|платеж|платил|оплат|переплат|аванс|неоплач|сверк|взаиморасчет|напомин|напомн|проект|текст|письм|проведен|статус)\w*|
        лиц[оауе]?|лицом
    )$");
    skip.is_match(w)
}

fn person_words(text: &str) -> Vec<String> {
    let text = re!(r"\b(20\d\d)\s+г\.").replace_all(text, "$1");
    let text = re!(r"\b([а-я])\.").replace_all(&text, "иниц$1 ");
    words(&text)
        .into_iter()
        .filter(|w| !is_skip_word(w))
        .map(|w| w.strip_prefix("иниц").unwrap_or(&w).to_owned())
        .collect()
}

fn mid_sentence_capitalized_spans(raw: &str) -> Vec<Vec<String>> {
    let raw_norm = raw
        .nfkc()
        .collect::<String>()
        .replace('Ё', "Е")
        .replace('ё', "е");
    let mut spans: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut sentence_start = true;
    for chunk in raw_norm.split_inclusive(|c: char| !c.is_alphanumeric()) {
        let word: String = chunk.chars().filter(|c| c.is_alphanumeric()).collect();
        let delim: String = chunk.chars().filter(|c| !c.is_alphanumeric()).collect();
        if !word.is_empty() {
            let first_upper = word.chars().next().is_some_and(char::is_uppercase);
            let all_upper = word.chars().count() > 1 && word.chars().all(char::is_uppercase);
            let is_initial = word.chars().count() == 1 && first_upper && delim.starts_with('.');
            let lower = normalized(&word);
            if !sentence_start
                && !all_upper
                && (first_upper || is_initial)
                && (is_initial || !is_skip_word(&lower))
            {
                current.push(words(&lower).into_iter().next().unwrap_or(lower));
            } else if !current.is_empty() {
                spans.push(std::mem::take(&mut current));
            }
            sentence_start = false;
        }
        let ends_sentence = delim
            .trim_matches('.')
            .chars()
            .any(|c| matches!(c, '!' | '?' | '\n'))
            || (delim.contains('.') && !(word.chars().count() == 1 && delim.starts_with('.')));
        if ends_sentence {
            if !current.is_empty() {
                spans.push(std::mem::take(&mut current));
            }
            sentence_start = true;
        }
    }
    if !current.is_empty() {
        spans.push(current);
    }
    spans
}

fn explicit_entity_cue(text: &str) -> bool {
    let toks: Vec<_> = words(text);
    toks.windows(2).any(|w| {
        (matches!(
            w[0].as_str(),
            "клиента"
                | "клиенту"
                | "контрагента"
                | "контрагенту"
                | "покупателя"
                | "сотрудника"
                | "сотруднику"
                | "работника"
                | "работнику"
                | "телефон"
                | "телефона"
                | "почта"
                | "почты"
                | "фамилии"
                | "зарплата"
                | "оклад"
        ) && !is_skip_word(&w[1]))
            || (!is_skip_word(&w[0])
                && matches!(w[1].as_str(), "сотрудника" | "клиента" | "контрагента"))
    })
}

async fn people(db: &SqlitePool, q: &mut Request, text: &str) -> anyhow::Result<()> {
    let employee = q.ops.contains(&Payroll)
        || (q.ops.iter().any(|op| matches!(op, Contacts | Birthdays))
            && re!(r"сотрудни|работни|должност|работает|оклад").is_match(text));
    let email_re = re!(r"[\w.+-]+@[\w.-]+\.[\pL]{2,}");
    let phone_re = re!(r"\b(?:[78][\s().-]*)?(?:[0-9][\s().-]*){9}[0-9]\b");
    let id_re = re!(r"\b(?:инн|снилс)\s*[:№]?\s*[\d -]+\b");
    let ids: Vec<_> = id_re.find_iter(text).map(|m| digits(m.as_str())).collect();
    let text = id_re.replace_all(text, " ");
    let emails: Vec<_> = email_re.find_iter(&text).map(|m| m.as_str()).collect();
    let rest = email_re.replace_all(&text, " ");
    let phones: Vec<_> = phone_re
        .find_iter(&rest)
        .map(|m| phone(m.as_str()))
        .collect();
    let rest = phone_re.replace_all(&rest, " ");
    let mut names = person_words(&rest);
    let legal = names
        .first()
        .is_some_and(|w| matches!(w.as_str(), "ооо" | "ип" | "ао" | "пао" | "зао"));
    if legal {
        names.remove(0);
    }
    if names.is_empty() && !legal && ids.is_empty() && phones.is_empty() && emails.is_empty() {
        if re!(r"(?:телефон\w*|инн|снилс)\s*[:+]?\s*\d").is_match(&rest) {
            q.clarify
                .get_or_insert_with(|| "Уточните контактные данные.".into());
        }
        return Ok(());
    }
    let sql = if employee {
        "SELECT s.Ref_Key,s.Description,'',p.Телефон,'',CAST(p.ИНН AS TEXT),p.СНИЛС
         FROM Catalog_Сотрудники s LEFT JOIN Catalog_ФизическиеЛица p ON p.Ref_Key=s.ФизическоеЛицо_Key"
    } else {
        "SELECT Ref_Key,Description,КонтактноеЛицо,Телефон,ЭлектроннаяПочта,CAST(ИНН AS TEXT),''
         FROM Catalog_Контрагенты WHERE lower(CAST(DeletionMark AS TEXT)) IN ('0','false')"
    };
    type Row = (
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let cap_spans = mid_sentence_capitalized_spans(q.raw.expose_local());
    let has_initial =
        re!(r"\b[а-я]\.").is_match(&re!(r"\b(20\d\d)\s+г\.").replace_all(&rest, "$1"));
    let entity_clue = !phones.is_empty()
        || !emails.is_empty()
        || !ids.is_empty()
        || legal
        || has_initial
        || !cap_spans.is_empty()
        || explicit_entity_cue(&rest);
    let rows = sqlx::query_as::<_, Row>(sql).fetch_all(db).await?;
    let mut matches: Vec<String> = rows
        .iter()
        .filter_map(|(key, desc, contact, tel, mail, tax, snils)| {
            let name_ok = (names.is_empty() && !legal)
                || name_matches(&names, desc)
                || contact
                    .as_deref()
                    .is_some_and(|name| name_matches(&names, name));
            (name_ok
                && phones
                    .iter()
                    .all(|p| tel.as_ref().is_some_and(|s| phone(s) == *p))
                && emails
                    .iter()
                    .all(|e| mail.as_ref().is_some_and(|s| normalized(s.trim()) == *e))
                && ids
                    .iter()
                    .all(|id| [tax, snils].into_iter().flatten().any(|s| digits(s) == *id)))
            .then(|| key.clone())
        })
        .collect();
    if matches.is_empty() && !names.is_empty() && !cap_spans.is_empty() {
        for span in &cap_spans {
            let span_matches: Vec<String> = rows
                .iter()
                .filter_map(|(key, desc, contact, tel, mail, tax, snils)| {
                    let name_ok = name_matches(span, desc)
                        || contact
                            .as_deref()
                            .is_some_and(|name| name_matches(span, name));
                    (name_ok
                        && phones
                            .iter()
                            .all(|p| tel.as_ref().is_some_and(|s| phone(s) == *p))
                        && emails
                            .iter()
                            .all(|e| mail.as_ref().is_some_and(|s| normalized(s.trim()) == *e))
                        && ids
                            .iter()
                            .all(|id| [tax, snils].into_iter().flatten().any(|s| digits(s) == *id)))
                    .then(|| key.clone())
                })
                .collect();
            if !span_matches.is_empty() {
                matches = span_matches;
                break;
            }
        }
    }
    if matches.is_empty() && !entity_clue {
        return Ok(());
    }
    if !names.is_empty() {
        mark(q, "ФИО / наименование");
    }
    let none_found = matches.is_empty();
    if employee {
        q.employee = pick(matches.into_iter(), true, "сотрудника", q);
    } else {
        q.customer = pick(matches.into_iter(), true, "контрагента", q);
        if none_found
            && phones.is_empty()
            && emails.is_empty()
            && ids.is_empty()
            && !names.is_empty()
        {
            q.missing_entity = true;
        }
    }
    Ok(())
}

async fn order(db: &SqlitePool, q: &mut Request, text: &str) -> anyhow::Result<String> {
    let number = re!(
        r"\b([cс]{2}|ип)(?:\s*[-‐‑–—]\s*|\s*)([0-9]{1,6})\b|(?:№|#|\bno\b|номер(?:ом|у|а)?)\s*([0-9]{1,6})\b"
    );
    let mut ids = number.captures_iter(text);
    if let Some(id) = ids.next() {
        mark(q, "Номер заказа");
        let prefix = match id.get(1).map(|p| p.as_str()) {
            Some("ип") => "ИП",
            Some(_) => "СС",
            None => "__",
        };
        let digits = id.get(2).or(id.get(3)).unwrap().as_str();
        let matches = sqlx::query_scalar::<_, String>(
            "SELECT Number FROM Document_ЗаказКлиента WHERE Number LIKE ?
             AND lower(CAST(Posted AS TEXT)) IN ('1','true')
             AND lower(CAST(DeletionMark AS TEXT)) IN ('0','false') LIMIT 2",
        )
        .bind(format!("{prefix}-{digits:0>6}"))
        .fetch_all(db)
        .await?;
        if ids.next().is_some() {
            q.clarify
                .get_or_insert_with(|| "Уточните один номер заказа.".into());
        } else {
            q.order = pick(matches.into_iter(), true, "номер заказа", q);
        }
        return Ok(number.replace_all(text, " ").into_owned());
    }
    if re!(r"(?:№|#|\bno\b|\b(?:[cс]{2}|ип)\s*[-‐‑–—])\s*\d").is_match(text) {
        q.clarify
            .get_or_insert_with(|| "Уточните номер заказа.".into());
    }
    Ok(text.to_owned())
}

async fn organization(
    db: &SqlitePool,
    q: &mut Request,
    tokens: &mut Vec<String>,
) -> anyhow::Result<()> {
    let alias = tokens
        .iter()
        .any(|w| matches!(w.as_str(), "ип" | "ооо" | "сс" | "cc"));
    let explicit = q.ops.iter().any(|op| {
        matches!(
            op,
            Revenue | Profit | Average | Margin | Markup | Trend | Payroll | Sales
        )
    }) && (alias
        || re!(r#"\bкомпани(?:я|и)\s+["«]"#).is_match(&q.text)
        || (re!(r"\b(?:организации|организацию|фирмы)\s+").is_match(&q.text)
            && !re!(r"\b(?:организации|организацию|фирмы)\s+(?:за|на|по|в|с|от|и|для)\b")
                .is_match(&q.text)));
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT Ref_Key,Description FROM Catalog_Организации",
    )
    .fetch_all(db)
    .await?;
    let mut hits = vec![];
    let mut remove = vec![];
    for (key, desc) in rows {
        let name = words(&normalized(&desc));
        let Some((kind, core)) = name.split_first() else {
            continue;
        };
        let abbreviation = match kind.as_str() {
            "ооо" => tokens.iter().any(|s| s == "сс" || s == "cc"),
            "ип" => {
                explicit && tokens.contains(kind) && person_words(&q.text).iter().all(|w| w == "ип")
            }
            _ => false,
        };
        if name.len() == 1 && matches!(kind.as_str(), "компания" | "компании") {
            continue;
        }
        if abbreviation
            || phrase(tokens, &name)
            || (matches!(kind.as_str(), "ип" | "ооо" | "ао" | "пао")
                && core.iter().any(|w| {
                    !matches!(w.as_str(), "компания" | "компании")
                        && w.chars().any(char::is_alphabetic)
                })
                && phrase(tokens, core))
            || (kind == "ип"
                && explicit
                && name_matches(&person_words(&q.text.replace("ип ", "")), &desc))
        {
            hits.push(key);
            remove.extend(name);
        }
    }
    q.org = pick(hits.into_iter(), explicit, "организацию", q);
    if q.org.is_some() {
        mark(q, "Организация");
        tokens.retain(|w| w != "сс" && w != "cc" && !remove.iter().any(|p| inflected(p, w)));
    }
    Ok(())
}

async fn inventory(db: &SqlitePool, q: &mut Request, tokens: &[String]) -> anyhow::Result<()> {
    if q.ops.iter().any(|op| matches!(op, Stock | Shortage)) {
        let stores =
            sqlx::query_as::<_, (String, String)>("SELECT Ref_Key,Description FROM Catalog_Склады")
                .fetch_all(db)
                .await?;
        if let Some(excluded) = q.semantic.exclude_warehouse.take() {
            let matches = stores
                .iter()
                .filter(|(_, name)| normalized(name).replace("склад", "").trim() == excluded);
            q.semantic.exclude_warehouse = pick(
                matches.map(|(key, _)| key.clone()),
                true,
                "исключаемый склад",
                q,
            );
        }
        let matches = stores.into_iter().filter_map(|(key, name)| {
            let mut store = words(&normalized(&name));
            store.retain(|s| s != "склад");
            phrase(tokens, &store).then_some(key)
        });
        let required = re!(r#"\bсклад(?:е|а|у)?\s+["«]?[а-яa-z]+"#).is_match(&q.text)
            && !re!(r"\bсклад(?:е|а|у)?\s+(?:на|по|за|в|для|и|сегодня|вчера|остал\w*|товар\w*)\b")
                .is_match(&q.text);
        q.warehouse = pick(matches, required, "склад", q);
    }
    let products = sqlx::query_as::<_,(String,String,String)>(
        "SELECT Ref_Key,Description,Группа FROM Catalog_Номенклатура WHERE lower(CAST(DeletionMark AS TEXT)) IN ('0','false')")
        .fetch_all(db).await?;
    let matches = products
        .iter()
        .filter(|(_, name, _)| phrase(tokens, &words(&normalized(name))))
        .map(|(key, _, _)| key.clone());
    q.product = pick(matches, false, "товар", q);
    if q.product.is_none() {
        let groups: std::collections::BTreeSet<_> =
            products.into_iter().map(|(_, _, g)| g).collect();
        let matches = groups
            .into_iter()
            .filter(|g| phrase(tokens, &words(&normalized(g))));
        let required = re!(r#"\b(?:групп[ыаеу]|категори[ияю]|товар[ау]?)\s+["«]?[а-яa-z]+"#).is_match(&q.text)
            && !re!(r"\b(?:групп[ыаеу]|категори[ияю]|товар[ау]?)\s+(?:на|по|за|в|для|не|и|с|из|остал\w*|прода\w*)\b").is_match(&q.text);
        q.group = pick(matches, required, "товар или группу", q);
    }
    Ok(())
}

pub async fn resolve(db: &SqlitePool, q: &mut Request) -> anyhow::Result<()> {
    let text = q.text.clone();
    for (pattern, category) in [
        (
            re!(r"телефон|\b(?:[78][\s().-]*)?(?:[0-9][\s().-]*){9}[0-9]\b"),
            "Телефон",
        ),
        (re!(r"@|почт|e-?mail"), "Электронная почта"),
        (re!(r"инн\b|\b(?:\d{10}|\d{12})\b"), "ИНН"),
        (re!(r"снилс|\b\d{3}-\d{3}-\d{3} \d{2}\b"), "СНИЛС"),
        (re!(r"паспорт|\b\d{2} ?\d{2} \d{6}\b"), "Паспорт"),
        (re!(r"адрес|улиц|\bул\.|проспект"), "Адрес"),
        (re!(r"здоров|болезн|больнич|диагноз"), "Здоровье"),
        (
            re!(r"\b[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}\b"),
            "Идентификатор",
        ),
        (re!(r"рожден"), "Дата рождения"),
        (re!(r"переписк|письм|сообщен|звонк|комментар"), "Переписка"),
        (re!(r"назначени\w* платеж"), "Назначение платежа"),
        (re!(r"зарплат|оклад|начисл|ндфл"), "Зарплата"),
        (re!(r"задолж|должни|долг"), "Финансовые данные"),
        (re!(r"контакт"), "Контактные данные"),
    ] {
        if pattern.is_match(&text) {
            mark(q, category);
        }
    }
    if q.ops.is_empty() || q.ops.contains(&Invoice) {
        return Ok(());
    }
    let text = if q.ops.iter().any(|op| {
        matches!(
            op,
            Orders | Debt | Reconciliation | Reminder | Messages | Largest
        )
    }) {
        order(db, q, &text).await?
    } else {
        text
    };
    let mut tokens = words(&text);
    if q.ops.iter().any(|op| {
        !matches!(
            op,
            Contacts | Birthdays | Duplicates | Messages | Stock | Shortage
        )
    }) {
        organization(db, q, &mut tokens).await?;
    }
    if q.ops
        .iter()
        .any(|op| matches!(op, Stock | Sales | Shortage))
    {
        inventory(db, q, &tokens).await?;
    }
    if q.ops.iter().any(|op| {
        matches!(
            op,
            Orders | Largest | Debt | Reconciliation | Reminder | Payroll | Contacts | Birthdays
        )
    }) || (q.ops.contains(&Messages)
        && (!mid_sentence_capitalized_spans(q.raw.expose_local()).is_empty()
            || explicit_entity_cue(&text)
            || re!(r"@|\b(?:[78][\s().-]*)?(?:[0-9][\s().-]*){9}[0-9]\b").is_match(&text)))
        || (!q.ops.contains(&Messages)
            && re!(r"\b(?:клиент[ау]?|контрагент[ау]?|покупател[ьяю])\b").is_match(&text))
    {
        let text = if q.org.is_some() {
            tokens.join(" ")
        } else {
            text
        };
        people(db, q, &text).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Operation, Sensitive};

    async fn database() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::raw_sql("
            CREATE TABLE Catalog_Контрагенты(Ref_Key,Description,КонтактноеЛицо,Телефон,ЭлектроннаяПочта,ИНН,DeletionMark);
            INSERT INTO Catalog_Контрагенты VALUES
                ('c1','Семёнов Кирилл Романович',NULL,'+7 000 111-22-33','test@example.invalid',NULL,0),
                ('c2','Семёнов Клим Антонович',NULL,NULL,NULL,NULL,0),
                ('c3','ИП Тестова Мария Игоревна',NULL,NULL,NULL,NULL,0),
                ('c4','ООО «Мир макетов»','Тестов Егор Борисович',NULL,NULL,NULL,0),
                ('c5','Семёнов Кирилл Романович',NULL,NULL,NULL,NULL,1);
            CREATE TABLE Catalog_Сотрудники(Ref_Key,Description,ФизическоеЛицо_Key);
            CREATE TABLE Catalog_ФизическиеЛица(Ref_Key,Description,Телефон,ИНН,СНИЛС);
            INSERT INTO Catalog_Сотрудники VALUES('s1','Семёнов Кирилл Романович','p1');
            INSERT INTO Catalog_ФизическиеЛица VALUES('p1','Семёнов Кирилл Романович',NULL,NULL,NULL);
            CREATE TABLE Catalog_Организации(Ref_Key,Description,ИНН);
            INSERT INTO Catalog_Организации VALUES ('o1','ООО «Синяя сфера»',NULL),('o2','ИП Пробин Матвей Ильич',NULL);
            CREATE TABLE Document_ЗаказКлиента(Number,Posted,DeletionMark,Организация_Key);
            INSERT INTO Document_ЗаказКлиента VALUES ('СС-000012',1,0,'o1'),('ИП-000013',0,0,'o2');
            CREATE TABLE Catalog_Склады(Ref_Key,Description);
            INSERT INTO Catalog_Склады VALUES ('w1','Главный склад'),('w2','Восток');
            CREATE TABLE Catalog_Номенклатура(Ref_Key,Description,Группа,DeletionMark);
            INSERT INTO Catalog_Номенклатура VALUES ('p1','Кресло Луна','Кресла',0),('p2','Кресло Звезда','Кресла',0);
        ").execute(&db).await.unwrap();
        db
    }

    async fn ask(db: &SqlitePool, op: Operation, text: &str) -> Request {
        let mut q = Request {
            semantic: Default::default(),
            text: text.to_lowercase().replace('ё', "е"),
            raw: Sensitive::new(text.to_string()),
            ops: vec![op],
            categories: vec![],
            today: Default::default(),
            periods: vec![],
            op_periods: vec![],
            op_counts: vec![],
            unsupported: vec![],
            org: None,
            customer: None,
            employee: None,
            warehouse: None,
            product: None,
            group: None,
            order: None,
            limit: None,
            count: false,
            clarify: None,
            missing_entity: false,
        };
        resolve(db, &mut q).await.unwrap();
        q
    }

    #[tokio::test]
    async fn names_need_consistent_local_evidence() {
        let db = database().await;
        for text in [
            "Заказы Семенова Кирилла",
            "Заказы К.Р. Семёнова",
            "Заказы Сeменво Кирилл",
        ] {
            let q = ask(&db, Orders, text).await;
            assert_eq!(q.customer.as_deref(), Some("c1"), "{text}");
            assert!(q.employee.is_none() && q.clarify.is_none());
        }
        for text in [
            "Заказы Семенова",
            "Заказы Семенова К.",
            "Заказы Семенова Д.Б.",
            "Заказы клиента Чужакова",
        ] {
            let q = ask(&db, Orders, text).await;
            assert!(q.clarify.is_some() && q.customer.is_none(), "{text}");
        }
    }

    #[tokio::test]
    async fn local_contacts_and_payroll_do_not_widen_scope() {
        let db = database().await;
        for text in [
            "Телефон 8 (000) 111-22-33",
            "Найди test@example.invalid",
            "Кто такой Семёнов Кирилл?",
        ] {
            let q = ask(&db, Contacts, text).await;
            assert_eq!(q.customer.as_deref(), Some("c1"), "{text}");
            assert!(q.clarify.is_none() && !q.categories.is_empty());
        }
        for text in [
            "Телефон 8 (000) 111-22-34",
            "Клиент Семёнов Кирилл test2@example.invalid",
            "телефон незнакомцева",
        ] {
            assert!(ask(&db, Contacts, text).await.clarify.is_some(), "{text}");
        }
        for text in [
            "Зарплата неизвестного сотрудника",
            "Сколько начислили Незнакомцеву в мае?",
            "Оклад Кирилла Чужого",
        ] {
            assert!(ask(&db, Payroll, text).await.clarify.is_some(), "{text}");
        }
        for text in [
            "Сколько начислили Кириллу за март 2026?",
            "Зарплата сотрудника Семенова К.Р.",
        ] {
            let q = ask(&db, Payroll, text).await;
            assert!(q.customer.is_none() && q.clarify.is_none(), "{text}");
            assert_eq!(q.employee.as_deref(), Some("s1"));
        }
        let q = ask(
            &db,
            Reconciliation,
            "Акт сверки с ИП Тестовой Марией за 2026 год",
        )
        .await;
        assert_eq!(q.customer.as_deref(), Some("c3"));
        assert!(q.org.is_none() && q.clarify.is_none());
        assert_eq!(
            ask(&db, Contacts, "Контакты ООО Мир макетов")
                .await
                .customer
                .as_deref(),
            Some("c4")
        );
        for (op, text) in [
            (
                Payroll,
                "Сколько всего начислили сотрудникам и сколько к выплате?",
            ),
            (Debt, "Список должников с телефонами"),
            (Birthdays, "У кого дни рождения в следующем месяце?"),
            (Orders, "Сколько заказов за январь?"),
            (
                Largest,
                "У какой компании крупнейший заказ и какой телефон?",
            ),
            (Contacts, "Контактные лица организаций"),
            (Messages, "Кто жаловался на задержку доставки?"),
        ] {
            let q = ask(&db, op, text).await;
            assert!(
                q.customer.is_none() && q.employee.is_none() && q.clarify.is_none(),
                "{text}"
            );
        }
    }

    #[tokio::test]
    async fn document_numbers_not_dates_or_legal_forms() {
        let db = database().await;
        for text in ["Долг по заказу CС–000012", "Заказ № 12"] {
            let q = ask(&db, Debt, text).await;
            assert_eq!(q.order.as_deref(), Some("СС-000012"));
            assert!(q.org.is_none() && q.clarify.is_none());
        }
        for text in [
            "Заказ ИП-000013",
            "Заказ №444",
            "Заказ СС-000012 и ИП-000013",
        ] {
            assert!(ask(&db, Orders, text).await.clarify.is_some(), "{text}");
        }
        for text in ["Выручка ООО «Синяя сфера»", "Выручка СС за декабрь"]
        {
            assert_eq!(ask(&db, Revenue, text).await.org.as_deref(), Some("o1"));
        }
        assert_eq!(
            ask(&db, Revenue, "Выручка ИП").await.org.as_deref(),
            Some("o2")
        );
        assert!(
            ask(&db, Revenue, "Выручка ООО Неизвестная")
                .await
                .clarify
                .is_some()
        );
        assert!(
            ask(&db, Revenue, "Выручка за 2026 по всем организациям")
                .await
                .org
                .is_none()
        );
    }

    #[tokio::test]
    async fn filters_survive_realistic_phrasing() {
        let db = database().await;
        for (op, text) in [
            (
                Debt,
                "Кто нам должен больше всего? Дай топ-5 с номерами телефонов",
            ),
            (
                Payroll,
                "Каков фонд оплаты труда за прошлый год по каждой организации?",
            ),
            (Orders, "Сколько всего было заказов клиентов в 2026 г.?"),
            (
                Birthdays,
                "У каких сотрудников день рождения в ближайшие 7 дней?",
            ),
            (Revenue, "Выручка по каждой организации за май"),
            (
                Sales,
                "Какие товары продали больше всего по количеству и сумме?",
            ),
        ] {
            assert!(ask(&db, op, text).await.clarify.is_none(), "{text}");
        }
        for (op, text) in [
            (Contacts, "Телефон сотрудника Мартынова"),
            (Payroll, "Зарплата Долговой"),
            (Orders, "Заказ № 12345678"),
            (Contacts, "Найди клиента по телефону 12345"),
            (Messages, "Обращения клиента Чужакова"),
        ] {
            assert!(ask(&db, op, text).await.clarify.is_some(), "{text}");
        }
        let q = ask(&db, Messages, "Обращения клиента Семенова Кирилла").await;
        assert_eq!(q.customer.as_deref(), Some("c1"));
        let q = ask(&db, Revenue, "Выручка по ИП Пробину за месяц").await;
        assert_eq!(q.org.as_deref(), Some("o2"));
    }

    #[tokio::test]
    async fn stock_and_groups_are_separate_from_invoice_positions() {
        let db = database().await;
        let q = ask(&db, Stock, "Остаток кресла Луна на главном складе").await;
        assert_eq!(q.warehouse.as_deref(), Some("w1"));
        assert_eq!(q.product.as_deref(), Some("p1"));
        assert!(q.group.is_none() && q.clarify.is_none());
        let q = ask(&db, Sales, "Продажи по группе «Кресла»").await;
        assert_eq!(q.group.as_deref(), Some("Кресла"));
        for text in [
            "Остатки на складе Запад",
            "Остаток товара «Ракета»",
            "Остатки на складах Главный и Восток",
        ] {
            assert!(ask(&db, Stock, text).await.clarify.is_some(), "{text}");
        }
        let q = ask(&db, Invoice, "Счет на кресло Луна и кресло Звезда").await;
        assert!(q.product.is_none() && q.clarify.is_none());
    }
}
