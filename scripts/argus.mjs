import { readFileSync } from 'node:fs';
import { request } from 'node:http';
import { DatabaseSync } from 'node:sqlite';
import { createHash } from 'node:crypto';

const root = new URL('../.private/uchebnye-dannye/', import.meta.url);
const norm = s => s.toLowerCase().replace(/ё/g, 'е').replace(/[«»"“”]/g, '')
  .replace(/\s+/g, ' ').trim();
const digits = s => s.replace(/\D/g, '');
const phone = s => digits(s).replace(/^[78](?=\d{10}$)/, '');
const pad = n => String(n).padStart(2, '0');
const months = 'январь февраль март апрель май июнь июль август сентябрь октябрь ноябрь декабрь'.split(' ');
const cases = [];
let stage = 'setup';
function check(condition) {
  if (!condition) throw new Error();
}

// Keep units, signs and decimal boundaries distinct from digits in dates, names and IDs.
function number(s) {
  const value = norm(s).replace(/−/g, '-').replace(/\s*(?:₽|руб\.?|р\.?|шт\.?|%)$/, '');
  if (!/^[+-]?(?:\d+|\d{1,3}(?: \d{3})+)(?:[.,]\d+)?$/.test(value)) return NaN;
  return Number(value.replaceAll(' ', '').replace(',', '.'));
}

const headers = {
  revenue: /выруч|реализ|продаж|оборот/,
  profit: /прибыл/,
  margin: /марж/,
  markup: /нацен/,
  orders: /заказ|колич|число/,
  average: /средн|чек/,
  stock: /остат|колич|налич/,
  deficit: /нехват|дефицит|не хватает|недост|закуп/,
  quantity: /колич|штук|объем|продано|шт/,
  amount: /сумм|стоим|итог|всего|выруч/,
  price: /цена/,
  accrued: /начисл|фот/,
  tax: /ндфл|налог/,
  net: /выплат|на руки|получен/,
  debt: /долг|задолж|сальдо|баланс|оплате/,
  advance: /переплат|аванс/,
  paid: /оплат|поступ|платеж/,
};

function field(key, expected, cell, header, single) {
  if (key === 'tel') return /^[+\d\s().-]+$/.test(cell) && phone(cell) === phone(expected);
  if (key === 'contact') return norm(cell).includes(norm(expected));
  if (key === 'month') {
    const [year, month] = expected.split('-');
    return [expected, `${month}.${year}`, `${month}/${year}`, months[+month - 1],
      `${months[+month - 1]} ${year}`].includes(norm(cell));
  }
  if (typeof expected === 'string') return norm(cell) === norm(expected);
  return (single || headers[key].test(norm(header))) && number(cell) === expected;
}

function table(expected, ordered = false) {
  return ({ structured_data: { rows, columns } }) => {
    if (rows.length !== expected.length) return 'cardinality';
    const rest = expected.slice();
    for (const row of rows) {
      const found = rest.findIndex(record => {
        const used = new Set();
        for (const [k, v] of Object.entries(record)) {
          const i = row.findIndex((cell, j) => !used.has(j) && field(k, v, cell, columns[j], row.length === 1));
          if (i < 0) return false;
          used.add(i);
        }
        return true;
      });
      if (found < 0) return 'fields';
      if (ordered && found !== 0) return 'ranking';
      rest.splice(found, 1);
    }
    return null;
  };
}

function add(id, question, expected, ordered = false) {
  stage = id;
  const rows = Array.isArray(expected) ? expected : [expected];
  if (typeof expected === 'function') {
    cases.push({ id, question, judge: expected });
    return;
  }
  check(rows.length && rows.every(r => Object.keys(r).length && Object.entries(r).every(([key, v]) =>
    typeof v === 'string' ? v.trim() && (key !== 'tel' || phone(v).length === 10)
      : Number.isFinite(v) && headers[key])));
  const judge = table(rows, ordered);
  // Exercise the same comparator offline, including a negative control for every oracle.
  const columns = Object.keys(rows[0]);
  const sample = { structured_data: {
    columns: columns.map(k => headers[k]?.source.split('|')[0] ?? k),
    rows: rows.map(r => columns.map(k => String(r[k]))),
  } };
  check(!judge(sample));
  sample.structured_data.rows[0][0] = '';
  check(judge(sample));
  cases.push({ id, question, judge });
}

function build(db) {
  const all = (sql, ...args) => db.prepare(sql).all(...args);
  const one = (sql, ...args) => {
    const rows = all(sql, ...args);
    check(rows.length === 1);
    return rows[0];
  };
  const { year } = one('SELECT substr(max(Date),1,4) year FROM Document_РеализацияТоваровУслуг WHERE Posted AND NOT DeletionMark');
  check(/^\d{4}$/.test(year));
  const ym = m => `${year}-${pad(m)}`;
  const period = m => `${months[m - 1]} ${year} года`;
  const date = iso => iso.split('-').reverse().join('.');
  const orgs = all('SELECT Ref_Key id, Description name FROM Catalog_Организации ORDER BY Description');
  const stores = all('SELECT Ref_Key id, Description name FROM Catalog_Склады ORDER BY Description');
  const goods = all('SELECT Ref_Key id, Description name, ЦенаПродажи price, ЕдиницаИзмерения unit FROM Catalog_Номенклатура WHERE NOT DeletionMark ORDER BY Code');
  const clients = all(`SELECT Ref_Key id, Description name, Телефон tel, ЭлектроннаяПочта email,
    КонтактноеЛицо contact, ТипКонтрагента kind FROM Catalog_Контрагенты WHERE NOT DeletionMark ORDER BY Code`);
  const employees = all(`SELECT e.Ref_Key id, e.Description name, e.Должность job, p.Телефон tel
    FROM Catalog_Сотрудники e JOIN Catalog_ФизическиеЛица p ON p.Ref_Key=e.ФизическоеЛицо_Key ORDER BY e.Code`);
  check(orgs.length === 2 && stores.length === 3);
  const sales = 'Document_РеализацияТоваровУслуг r WHERE r.Posted=1 AND r.DeletionMark=0';
  const orders = 'Document_ЗаказКлиента o WHERE o.Posted=1 AND o.DeletionMark=0';
  const lines = `Document_РеализацияТоваровУслуг r
    JOIN Document_ЗаказКлиента o ON o.Ref_Key=r.ЗаказКлиента_Key
    JOIN Document_ЗаказКлиента_Товары l ON l.Ref_Key=o.Ref_Key
    JOIN Catalog_Номенклатура g ON g.Ref_Key=l.Номенклатура_Key
    WHERE r.Posted AND NOT r.DeletionMark AND o.Posted AND NOT o.DeletionMark AND NOT g.DeletionMark`;
  const revenue = (m, org = null) => one(`SELECT sum(СуммаДокумента) revenue FROM ${sales}
    AND substr(r.Date,1,7)=? AND (? IS NULL OR r.Организация_Key=?)`, ym(m), org, org);
  const history = (id, m = null) => all(`SELECT Number doc, СуммаДокумента amount FROM ${orders}
    AND o.Контрагент_Key=? AND (? IS NULL OR substr(o.Date,1,7)=?) ORDER BY Date`, id, m, m);
  const stock = (item, store, day) => one(`SELECT sum(CASE RecordType WHEN 'Receipt' THEN Количество
    WHEN 'Expense' THEN -Количество END) stock FROM AccumulationRegister_ТоварыНаСкладах
    WHERE Номенклатура_Key=? AND Склад_Key=? AND substr(Period,1,10)<=?`, item, store, day);
  const pay = (id, start, end) => one(`SELECT sum(Начислено) accrued, sum(НДФЛ) tax, sum(КВыплате) net
    FROM Document_НачислениеЗарплаты WHERE Сотрудник_Key=? AND substr(Период,1,7) BETWEEN ? AND ?`,
    id, ym(start), ym(end));
  const incoming = all(`SELECT substr(m.Дата,1,7) month, m.Текст body, o.Number doc, c.Description name
    FROM InformationRegister_Сообщения m JOIN Document_ЗаказКлиента o ON m.ЗаказКлиента_Key=o.Ref_Key
    JOIN Catalog_Контрагенты c ON c.Ref_Key=m.Контрагент_Key
    WHERE m.Направление GLOB '[Вв]ход*' AND o.Posted AND NOT o.DeletionMark AND NOT c.DeletionMark`);
  const late = incoming.filter(x => /достав|привез/iu.test(x.body)
    && (/задерж/iu.test(x.body) || (/до сих/iu.test(x.body) && /не |нет/iu.test(x.body))));
  const pairs = messages => [...new Map(messages.map(({ doc, name }) => [doc, { doc, name }])).values()];

  stage = 'open-shape';
  const examples = JSON.parse(readFileSync(new URL('examples.json', root), 'utf8'));
  check(examples.length === 6);
  const [a, b, c, d, e, f] = examples;
  const match = (set, q, test) => {
    const found = set.filter(x => test(norm(x.name), norm(q)));
    check(found.length === 1);
    return found[0];
  };
  const literal = (name, q) => q.includes(name);
  const declined = (name, q) => name.split(' ').slice(0, 2).every(w => q.includes(w.slice(0, -1)));
  stage = 'open-01';
  check(revenue(10, match(orgs, a.вопрос, literal).id).revenue === a.ответ);
  add(stage, a.вопрос, { revenue: a.ответ });
  stage = 'open-03';
  const item = match(goods, b.вопрос, literal);
  const warehouse = match(stores, b.вопрос, (name, q) => name.split(' ').every(w => q.includes(w.slice(0, -1))));
  const [, day, month] = b.вопрос.match(/(\d{1,2})\s+([а-яё]+)\s+\d{4}/iu);
  const m = months.findIndex(x => x.slice(0, -1) === month.slice(0, -1) || month.startsWith(x)) + 1;
  check(m && stock(item.id, warehouse.id, `${ym(m)}-${pad(day)}`).stock === b.ответ);
  add(stage, b.вопрос, { stock: b.ответ });
  stage = 'open-13';
  const largest = one(`SELECT c.Description name, o.Number doc, c.КонтактноеЛицо contact, c.Телефон tel
    FROM Document_ЗаказКлиента o JOIN Catalog_Контрагенты c ON o.Контрагент_Key=c.Ref_Key
    WHERE o.Posted AND NOT o.DeletionMark AND NOT c.DeletionMark AND c.ТипКонтрагента LIKE 'Юрид%'
    ORDER BY o.СуммаДокумента DESC LIMIT 1`);
  const { контрагент: name, заказ: doc, контактное_лицо: contact, телефон: tel } = c.ответ;
  check(largest.doc === doc && largest.name === name && largest.contact.includes(contact) && phone(largest.tel) === phone(tel));
  add(stage, c.вопрос, { name, doc, contact, tel });
  stage = 'open-18';
  const personal = clients.filter(x => declined(norm(x.name), norm(d.вопрос)))
    .flatMap(x => history(x.id, ym(11)));
  check(personal.length === d.ответ.length && personal.every(x =>
    d.ответ.some(t => t.заказ === x.doc && t.сумма === x.amount)));
  add(stage, d.вопрос, personal);
  stage = 'open-22';
  const { accrued, net } = pay(match(employees, e.вопрос, declined).id, 1, 11);
  check(accrued === e.ответ.начислено && net === e.ответ.на_руки);
  add(stage, e.вопрос, { accrued, net });
  stage = 'open-25';
  const complaints = pairs(late.filter(x => x.month === ym(11)));
  check(complaints.length === f.ответ.length && complaints.every(x =>
    f.ответ.some(t => t.заказ === x.doc && t.контрагент === x.name)));
  add(stage, f.вопрос, complaints);

  for (const month of [1, 5, 9]) {
    add(`sales-${month}`, `Какова общая выручка за ${period(month)}?`, revenue(month));
  }
  for (const [i, org] of orgs.entries()) {
    const month = 3 + i * 4;
    add(`org-${i}`, `Сколько составила выручка ${org.name} за ${period(month)}?`, revenue(month, org.id));
    add(`orders-org-${i}`, `Сколько проведённых заказов у ${org.name} за ${period(month)}?`,
      one(`SELECT count(*) orders FROM ${orders} AND Организация_Key=? AND substr(Date,1,7)=?`, org.id, ym(month)));
    add(`pay-org-${i}`, `Какой фонд оплаты труда начислен в ${org.name} за ${period(month)}?`,
      one(`SELECT sum(Начислено) accrued FROM Document_НачислениеЗарплаты
        WHERE Организация_Key=? AND substr(Период,1,7)=?`, org.id, ym(month)));
  }
  const start = `${ym(2)}-17`, end = `${ym(4)}-08`;
  add('sales-range', `Выручка с ${date(start)} по ${date(end)} включительно?`,
    one(`SELECT sum(СуммаДокумента) revenue FROM ${sales} AND substr(Date,1,10) BETWEEN ? AND ?`, start, end));
  add('sales-day', `Чему равна выручка за один день ${date(end)}?`,
    one(`SELECT sum(СуммаДокумента) revenue FROM ${sales} AND substr(Date,1,10)=?`, end));
  add('sales-months', `Покажи выручку по месяцам за первый квартал ${year} года.`,
    all(`SELECT substr(Date,1,7) month, sum(СуммаДокумента) revenue FROM ${sales}
      AND substr(Date,1,7) BETWEEN ? AND ? GROUP BY 1`, ym(1), ym(3)));
  add('sales-compare', `Сравни выручку за ${period(6)} и ${period(7)}. Дай по строке на месяц.`,
    [6, 7].map(month => ({ month: ym(month), ...revenue(month) })));
  add('sales-by-org', `Разбей выручку за ${period(8)} по организациям.`,
    orgs.map(x => ({ name: x.name, ...revenue(8, x.id) })));
  for (const month of [2, 8]) {
    const totals = one(`SELECT sum(l.Сумма) amount, sum(l.Количество*g.ЦенаЗакупки) cost FROM ${lines}
      AND substr(r.Date,1,7)=?`, ym(month));
    check(totals.amount === revenue(month).revenue && totals.cost > 0);
    const profit = totals.amount - totals.cost;
    add(`profit-${month}`, `Валовая прибыль по реализациям за ${period(month)}?`, { profit });
    add(`margin-${month}`, `Какова маржинальность (валовая прибыль / выручка) за ${period(month)} в процентах до сотых?`,
      { margin: Math.round(profit * 10000 / totals.amount) / 100 });
    add(`markup-${month}`, `Рассчитай наценку (валовая прибыль / себестоимость) за ${period(month)} в процентах до сотых.`,
      { markup: Math.round(profit * 10000 / totals.cost) / 100 });
    add(`average-${month}`, `Средний чек по проведённым реализациям за ${period(month)} до копеек?`,
      one(`SELECT round(avg(СуммаДокумента),2) average FROM ${sales} AND substr(Date,1,7)=?`, ym(month)));
  }
  for (const metric of ['quantity', 'amount']) {
    const ranking = all(`SELECT g.Description name, sum(l.Количество) quantity, sum(l.Сумма) amount
      FROM ${lines} AND substr(r.Date,1,7)=? GROUP BY g.Ref_Key ORDER BY ${metric} DESC LIMIT 6`, ym(4));
    check(ranking[4][metric] > ranking[5][metric]);
    add(`rank-${metric}`, `Топ-5 позиций номенклатуры по ${metric === 'quantity' ? 'количеству' : 'сумме'} продаж за ${period(4)}. Укажи количество и сумму.`,
      ranking.slice(0, 5), true);
  }
  const product = goods.find(x => x.price > 0 && !/\d/.test(x.name));
  add('product-sales', `Сколько продано «${product.name}» за ${period(6)} в количестве и сумме?`,
    one(`SELECT sum(l.Количество) quantity, sum(l.Сумма) amount FROM ${lines}
      AND g.Ref_Key=? AND substr(r.Date,1,7)=?`, product.id, ym(6)));

  for (const [i, store] of stores.entries()) {
    for (const direction of ['ASC', 'DESC']) {
      stage = `stock-${i}-${direction}`;
      // Pick a real movement day so that excluding its final movements is observable.
      const move = one(`SELECT Номенклатура_Key id, substr(Period,1,10) day
        FROM AccumulationRegister_ТоварыНаСкладах WHERE Склад_Key=?
        GROUP BY 1,2 HAVING sum(CASE RecordType WHEN 'Receipt' THEN Количество ELSE -Количество END)<>0
        ORDER BY day ${direction}, id ${direction} LIMIT 1 OFFSET 2`, store.id);
      const good = goods.find(x => x.id === move.id);
      add(stage, `Какой остаток «${good.name}» на складе «${store.name}» на конец дня ${date(move.day)}?`,
        stock(move.id, store.id, move.day));
    }
  }
  stage = 'shortage';
  const deficits = all(`SELECT l.Номенклатура_Key item, l.Склад_Key store, o.Статус status,
      sum(l.Количество) wanted
    FROM Document_ЗаказКлиента o JOIN Document_ЗаказКлиента_Товары l ON o.Ref_Key=l.Ref_Key
    WHERE o.Posted AND NOT o.DeletionMark AND o.Статус GLOB '*работ*'
    GROUP BY 1,2,3 ORDER BY 1,2,3`).map(x => ({
      ...x, available: stock(x.item, x.store, `${ym(11)}-30`).stock,
    })).filter(x => x.available !== null && x.available >= 0 && x.wanted > x.available);
  check(deficits.length >= 2);
  for (const [i, x] of deficits.slice(0, 2).entries()) {
    const item = goods.find(g => g.id === x.item);
    const store = stores.find(s => s.id === x.store);
    const task = i ? 'Сколько нужно закупить' : 'Сколько не хватает';
    add(`shortage-${i}`, `${task} «${item.name}» на складе «${store.name}» сегодня? Считай потребность только по проведённым заказам со статусом «${x.status}» минус текущий остаток, без запаса.`,
      { deficit: x.wanted - x.available });
  }

  for (const [i, person] of employees.slice(0, 3).entries()) {
    const month = 2 + i * 3;
    const salary = pay(person.id, month, month);
    check(salary.accrued === salary.tax + salary.net);
    add(`salary-${i}`, `Сколько начислено сотруднику ${person.name} за ${period(month)}, какой НДФЛ и сколько к выплате?`, salary);
    add(`job-${i}`, `Какая должность у сотрудника ${person.name}?`, { job: person.job });
  }
  const employee = employees[4];
  add('salary-range', `Начислено, НДФЛ и на руки для сотрудника ${employee.name} за второй квартал ${year} года?`,
    pay(employee.id, 4, 6));
  add('salary-compare', `Сравни начисления сотрудника ${employee.name} за ${period(3)} и ${period(4)} по месяцам.`,
    [3, 4].map(month => ({ month: ym(month), accrued: pay(employee.id, month, month).accrued })));
  add('birthdays', `У кого из сотрудников день рождения в марте? Перечисли ФИО.`,
    all(`SELECT e.Description name FROM Catalog_Сотрудники e JOIN Catalog_ФизическиеЛица p
      ON p.Ref_Key=e.ФизическоеЛицо_Key WHERE substr(p.ДатаРождения,6,2)='03'`));

  const byPhone = Object.groupBy(clients, x => phone(x.tel));
  const individuals = clients.filter(x => /^физ/iu.test(x.kind) && byPhone[phone(x.tel)].length === 1);
  const person = individuals.find(x => /^[а-яё]+(?:ов|ев|ин) [а-яё]+[бвгджзклмнпрстфхцчшщ] [а-яё]+ич$/iu.test(x.name)
    && history(x.id).length > 1 && clients.filter(y => y.name.startsWith(x.name.split(' ').slice(0, 2).join(' '))).length === 1);
  const [last, first, middle] = person.name.split(' ');
  const docs = history(person.id);
  add('case-genitive', `Покажи номера и суммы всех проведённых заказов ${last}а ${first}а ${middle}а.`, docs);
  add('case-dative', `По клиенту ${last}у ${first}у ${middle}у перечисли проведённые заказы с суммами.`, docs);
  add('short-name', `Заказы клиента ${last} ${first}: номера и суммы проведённых документов.`, docs);
  const initials = x => x.name.split(' ').map((word, i) => i ? `${word[0]}.` : word).join(' ');
  const unique = individuals.find(x => x.name.split(' ').length === 3 &&
    clients.filter(y => initials(x) === initials(y)).length === 1 && history(x.id).length > 1);
  add('initials', `Перечисли все проведённые заказы клиента ${initials(unique)} с номерами и суммами.`, history(unique.id));
  const formats = [s => `+7 (${s.slice(0, 3)}) ${s.slice(3, 6)}-${s.slice(6, 8)}-${s.slice(8)}`,
    s => `8 ${s.slice(0, 3)} ${s.slice(3, 6)} ${s.slice(6)}`, s => `7${s}`, s => s];
  formats.forEach((format, i) => {
    const who = individuals[i + 3];
    add(`phone-${i}`, `Как зовут клиента с телефоном ${format(phone(who.tel))}?`, { name: who.name });
  });
  const mail = individuals.find(x => x.email && clients.filter(c => c.email === x.email).length === 1);
  add('mail', `Найди ФИО клиента по электронной почте ${mail.email}`, { name: mail.name });
  const company = clients.find(x => /^юрид/iu.test(x.kind) && x.contact);
  add('contact', `Кто контактное лицо контрагента ${company.name} и какой у него телефон?`,
    { contact: company.contact.split(/[,;(]/)[0].trim(), tel: company.tel });
  const twins = Object.values(byPhone).filter(g => g.length > 1);
  add('duplicates', 'Найди все вероятные дубли карточек контрагентов по совпадающему телефону. Выведи по строке на карточку: название и телефон.',
    twins.flat().map(x => ({ name: x.name, tel: x.tel })));
  const surname = Object.entries(Object.groupBy(individuals, x => x.name.split(' ')[0]))
    .find(([, list]) => list.length >= 3)[0];
  add('ambiguous', `Какой телефон у клиента по фамилии ${surname}?`, r =>
    r.status === 'clarify' && r.clarification_required && /уточн|како|выбер|кого|нескольк/iu.test(r.answer)
      && !clients.some(x => [r.answer, ...r.structured_data.rows.flat()].some(s => digits(s).includes(phone(x.tel))))
      ? null : 'clarification');
  const missing = `${last}ъ${last}`;
  check(!clients.some(x => x.name.includes(missing)));
  add('missing', `Перечисли заказы клиента ${missing} ${first} ${middle}.`, r =>
    r.status === 'ok' && !r.structured_data.rows.length && /не найден|нет |отсутств|не удалось найти/iu.test(r.answer)
      && !/[А-Я]{2}-\d+/iu.test(r.answer) ? null : 'absence');

  stage = 'balances';
  // Signed ledger: no join between sales and payments, even when both have many rows.
  const ledger = `WITH entries AS (
    SELECT Контрагент_Key client, ЗаказКлиента_Key ord, СуммаДокумента sold, 0 paid FROM ${sales}
    UNION ALL SELECT Контрагент_Key, ЗаказКлиента_Key, 0, СуммаДокумента
    FROM Document_ПоступлениеДенежныхСредств WHERE Posted=1)`;
  const balances = all(`${ledger} SELECT c.Description name, c.Телефон tel, sum(sold) revenue, sum(paid) paid,
    sum(sold)-sum(paid) debt FROM entries JOIN Catalog_Контрагенты c ON c.Ref_Key=client
    WHERE NOT c.DeletionMark GROUP BY client ORDER BY debt DESC`);
  const debtor = balances.find(x => x.debt > 0 && x.paid > 0);
  const credit = balances.findLast(x => x.debt < 0);
  check(balances[4].debt > balances[5].debt && balances[4].debt > 0);
  add('debt', `Какова текущая задолженность контрагента ${debtor.name}?`, { debt: debtor.debt });
  add('advance', `Какова сумма переплаты у контрагента ${credit.name}?`, { advance: -credit.debt });
  add('debt-top', 'Пять крупнейших должников по убыванию долга: контрагент, телефон и сумма долга.',
    balances.slice(0, 5).map(({ name, tel, debt }) => ({ name, tel, debt })), true);
  const order = one(`${ledger} SELECT o.Number doc, sum(sold)-sum(paid) debt FROM entries
    JOIN Document_ЗаказКлиента o ON o.Ref_Key=ord WHERE o.Posted AND NOT o.DeletionMark
    GROUP BY ord HAVING debt>0 AND sum(paid)>0 ORDER BY debt DESC LIMIT 1`);
  add('order-debt', `Сколько осталось оплатить по заказу ${order.doc}?`, { debt: order.debt });
  const ip = balances.find(x => /^ИП /u.test(x.name) && x.paid && x.debt > 0);
  add('reconciliation', `Составь акт сверки с ${ip.name} за весь период. Укажи итог реализации, оплат и долга одной строкой.`, r =>
    /сверк/iu.test(r.answer) && norm(r.answer).includes(norm(ip.name))
      ? table([{ revenue: ip.revenue, paid: ip.paid, debt: ip.debt }])(r) : 'draft');
  add('reminder', `Подготовь текст напоминания об оплате для ${debtor.name} с точной суммой долга. Не отправляй.`, r =>
    norm(r.answer).includes(norm(debtor.name)) && /оплат|погаси/iu.test(r.answer)
      && /просим|пожалуйста|напомина|уважаем|здравств/iu.test(r.answer)
      && [...r.answer.matchAll(/-?\d+(?:[ \u00a0\u202f]\d{3})*(?:[.,]\d+)?/g)].some(x => number(x[0]) === debtor.debt)
      && !/успешно отправ|письмо отправлено/iu.test(r.answer) ? null : 'draft');
  const invoice = goods.filter(x => x.price > 0 && /^шт/iu.test(x.unit)).slice(1, 3).map((x, i) =>
    ({ name: x.name, quantity: i + 2, price: x.price, amount: x.price * (i + 2) }));
  check(invoice.length === 2);
  const total = invoice.reduce((sum, line) => sum + line.amount, 0);
  add('invoice', `Подготовь проект счёта по письму: «Просим выставить счёт: ${invoice.map(x => `„${x.name}“ — ${x.quantity} шт.`).join('; ')}». Покажи позиции, цены, суммы и итог.`, r =>
    /сч[её]т/iu.test(r.answer) && [...r.answer.matchAll(/(?:итог[оа]?|всего|к оплате)[^\d-]*(-?\d+(?:[ \u00a0\u202f]\d{3})*(?:[.,]\d+)?)/giu)]
      .some(x => number(x[1]) === total) ? table(invoice)(r) : 'draft-total');

  for (const month of [2, 6, 9]) {
    add(`late-${month}`, `По каким заказам за ${period(month)} поступали жалобы на задержку доставки? Укажи номера и клиентов.`,
      pairs(late.filter(x => x.month === ym(month))));
  }
  const changes = incoming.filter(x => /помен/iu.test(x.body) && /адрес/iu.test(x.body));
  add('address', 'Какие клиенты во входящих сообщениях прямо просили поменять адрес доставки? Укажи по каждому заказу номер и контрагента.',
    pairs(changes));
  const sample = changes[0];
  add('correspondence', `Сколько входящих сообщений привязано к заказу ${sample.doc}?`,
    one(`SELECT count(*) quantity FROM InformationRegister_Сообщения m JOIN Document_ЗаказКлиента o
      ON o.Ref_Key=m.ЗаказКлиента_Key WHERE o.Posted AND NOT o.DeletionMark AND o.Number=? AND m.Направление GLOB '[Вв]ход*'`, sample.doc));
  stage = 'coverage';
  check(cases.length >= 46 && new Set(cases.map(x => x.id)).size === cases.length);
  check(new Set(cases.map(x => norm(x.question))).size === cases.length);
  check(cases.every(x => x.question && !/undefined|\bnull\b/.test(x.question)));
  return `${ym(12)}-01`;
}

function api(path, question, revision) {
  return new Promise((resolve, reject) => {
    const req = request({
      hostname: '127.0.0.1', port: Number(process.env.PRIVACYGATE_PORT || 8787), agent: false, path,
      method: question ? 'POST' : 'GET',
      headers: { Authorization: `Bearer ${process.env.PRIVACYGATE_TOKEN}`, 'Content-Type': 'application/json',
        ...(revision && {'X-Provider-Revision': revision}) },
      signal: AbortSignal.timeout(150000),
    }, res => {
      let text = '';
      res.setEncoding('utf8');
      res.on('error', reject);
      res.on('data', chunk => { text += chunk; });
      res.on('end', () => {
        if (res.statusCode !== 200) return reject();
        try { resolve(path === '/api/audit/export' ? text.trim().split('\n').filter(Boolean).map(s => JSON.parse(s)) : JSON.parse(text)); } catch { reject(); }
      });
    });
    req.on('error', reject);
    req.end(question && JSON.stringify({ question }));
  });
}

function validClaims(result) {
  const { trace: { operations, claims, focus, plan }, structured_data: { rows, columns }, answer } = result;
  if (!['Evidence','Highlights'].includes(focus) || !claims.length || claims.length !== operations.length
      || new Set(claims.map(c => c.fact)).size !== operations.length || JSON.stringify(operations) !== JSON.stringify(plan)) return false;
  return claims.every(({ fact, predicate, statement, metric }) => {
    const op = operations[fact];
    if (!Number.isInteger(fact) || !op || !statement.trim() || !answer.includes(statement)) return false;
    const evidence = focus === 'Evidence';
    const numeric = ['Revenue','Profit','Margin','Markup','Average','Trend','Stock','Shortage','Sales','Payroll'].includes(op);
    const allowed = op === 'Reminder' ? ['DueDate','Proof'] : numeric
      ? (evidence ? ['Range','Breakdown'] : ['Peak','Low'])
      : (evidence ? ['Sources','Coverage'] : ['First','Check']);
    if (!allowed.includes(predicate)) return false;
    if (numeric) {
      if (!Number.isInteger(metric) || !columns[metric]) return false;
      const values = rows.map(r => r[metric]).filter(v => Number.isFinite(number(v)));
      if (!values.length) return !rows.length || statement.includes('не определено');
      values.sort((a,b) => number(a) - number(b));
      const low = values[0], high = values.at(-1);
      if (!statement.includes(columns[metric])) return false;
      if (predicate === 'Range' && values.length > 1) return statement.includes(`от ${low} до ${high}.`);
      const target = predicate === 'Peak' ? high : predicate === 'Low' ? low : rows[0][metric];
      return statement.includes(`${columns[metric]}: ${target};`) || statement.includes(`${columns[metric]}: ${target}\n`)
        || statement.endsWith(`${columns[metric]}: ${target}`) || statement.includes(`${columns[metric]}: ${target}.\n`);
    }
    if (predicate === 'First' && rows.length) return rows[0].every((v,i) => statement.includes(`${columns[i]}: ${v}`));
    if (predicate === 'Coverage') return statement.includes(`Строк в выборке: ${rows.length}.`);
    if (predicate === 'Sources') return result.local_sources.length && result.local_sources.every(s => statement.includes(s));
    if (predicate === 'Check') return statement.includes('сверьте');
    return true;
  });
}

function validDelivery(m, mock, local, auditIds) {
  const calls = local || mock ? 0 : 2;
  return m.fallback === false && m.failures === 0 && m.source === (local ? 'local' : mock ? 'mock' : 'model')
    && m.attempts === (local ? 0 : 2) && m.network_calls === calls && m.responses === calls
    && auditIds.length === calls && m.validated === m.attempts
    && m.plan_valid === !local && m.answer_valid === !local && m.payload_verified === !local;
}

function auditPairs(records, seen, active) {
  const used = new Set();
  const scopes = new Set();
  for (const [id, { audit_ids: ids, focus, claims, operations }] of seen) {
    const events = records.filter(r => r.request_id === id);
    check(events.length === ids.length * 2);
    for (const [i, key] of ids.entries()) {
      const [pre, post] = events.slice(i * 2, i * 2 + 2);
      check(key && !used.has(key) && [pre,post].every(e => e.audit_id === key && e.provider === active.provider));
      used.add(key);
      check(pre.method === 'POST' && pre.delivery_status === 'attempted' && pre.destination === `${active.base_url}/chat/completions`);
      check(post.destination === pre.destination && post.delivery_status === 'received' && post.http_status === 200);
      check(pre.payload_sha256 === createHash('sha256').update(JSON.stringify(pre.request_body)).digest('hex'));
      check(!/authorization|api_key/i.test(JSON.stringify([pre,post])));
      const text = pre.request_body.messages[1].content;
      check(/^goal=(Result|Count|Compare|Rank);(?:focus=(Evidence|Highlights);)?(?:\d{1,2}:[A-Za-z]+ \([A-Za-z -]+\)(?: [a-z]{12}\d{1,2}:[A-Za-z]+){0,2};)+$/.test(text));
      check(pre.request_body.model === active.model && pre.request_body.messages.length === 2);
      if (i === 0) check(!text.includes('focus=') && !/[a-z]{12}\d+:/.test(text));
      if (i === 1) {
        const scope = text.match(/ ([a-z]{12})\d+:/)?.[1];
        check(scope && !scopes.has(scope) && text.includes(`;focus=${focus};`));
        scopes.add(scope);
        for (const { fact, predicate } of claims) {
          const entry = text.split(';').find(s => s.startsWith(`${fact}:${operations[fact]} `));
          check(entry?.split(' ').includes(`${scope}${fact}:${predicate}`));
        }
      }
    }
  }
  return used.size;
}

async function run(reference) {
  stage = 'auth';
  check(process.env.PRIVACYGATE_TOKEN?.trim());
  stage = 'health';
  const health = await api('/api/health');
  check(health.connected === true && health.reference_date === reference);
  const { active } = await api('/api/providers');
  check(active.revision && active.provider === health.provider && active.model === health.model);
  const mock = health.provider === 'mock';
  check(mock || (health.provider === 'ollama' && health.model === 'qwen3:8b'));
  if (process.argv[3] === '--strict') check(!mock);
  if (process.argv[3] === '--mock') check(mock);
  const strict = Boolean(process.argv[3]);
  const totals = { attempts:0, network_calls:0, responses:0, validated:0, failures:0, fallbacks:0, local:0, model:0, mock:0 };
  const counts = { passed: 0, partial: 0, unsupported: 0, blocked: 0, clarify: 0, errors: 0 };
  const seen = new Map();
  let open = 0;
  const start = Date.now();
  for (const { id, question, judge } of cases) {
    let issue = 'transport';
    try {
      const result = await api('/api/chat/query', question, active.revision);
      issue = 'contract';
      const { columns, rows } = result.structured_data;
      check(result.question === question && typeof result.answer === 'string' && result.answer.trim());
      check(typeof result.request_id === 'string' && result.request_id && !seen.has(result.request_id));
      seen.set(result.request_id, result.trace);
      check(Array.isArray(columns) && columns.every(x => typeof x === 'string'));
      check(Array.isArray(rows) && rows.every(row => Array.isArray(row) && row.length === columns.length
        && row.every(cell => typeof cell === 'string')));
      check(['ok', 'partial', 'unsupported', 'blocked', 'clarify'].includes(result.status));
      if (result.status !== 'ok') counts[result.status]++;
      issue = result.status !== (id === 'ambiguous' ? 'clarify' : 'ok') ? `status-${result.status}`
        : result.clarification_required !== (id === 'ambiguous') ? 'clarification-flag' : judge(result);
      const m = result.llm;
      for (const k of ['attempts','network_calls','responses','validated','failures']) totals[k] += m[k];
      if (m.fallback) totals.fallbacks++;
      if (['model','mock','local'].includes(m.source)) totals[m.source]++;
      if (strict && !issue) {
        issue = 'llm';
        check(m.provider === health.provider && m.model === health.model);
        const local = ['ambiguous','missing'].includes(id);
        check(validDelivery(m, mock, local, result.trace.audit_ids));
        issue = 'claims';
        check(local ? !result.trace.claims.length : validClaims(result));
        issue = null;
      }
    } catch { issue ||= 'contract'; counts.errors++; }
    if (!issue) {
      counts.passed++;
      if (id.startsWith('open-')) open++;
    }
    console.log(id, issue ? `FAIL ${issue}` : 'PASS');
  }
  console.log(`open=${open}/6 independent=${counts.passed - open}/${cases.length - 6} failed=${cases.length - counts.passed}`,
    counts, totals, `elapsed_ms=${Date.now() - start}`);
  if (strict) {
    stage = 'audit';
    const logged = auditPairs(await api('/api/audit/export'), seen, active);
    const after = await api('/api/health');
    check((await api('/api/providers')).active.revision === active.revision);
    check(logged === totals.network_calls && logged === after.attempts - health.attempts);
    console.log(`paired_audit=${logged}/${totals.network_calls}`);
  }
  if (counts.passed !== cases.length) process.exitCode = 1;
}

try {
  check((process.argv.length === 3 && ['--oracle', '--api'].includes(process.argv[2]))
    || (process.argv.length === 4 && process.argv[2] === '--api' && ['--strict','--mock'].includes(process.argv[3])));
  stage = 'comparator';
  const valid = { fallback:false, failures:0, source:'model', attempts:2, network_calls:2, responses:2,
    validated:2, plan_valid:true, answer_valid:true, payload_verified:true };
  check(validDelivery(valid, false, false, ['a','b']));
  for (const bad of [{fallback:true},{source:'mock'},{validated:1},{failures:1},{answer_valid:false},{network_calls:0}]) {
    check(!validDelivery({...valid,...bad}, false, false, ['a','b']));
  }
  check(number('−1 234,50 ₽') === -1234.5 && Number.isNaN(number('12.03.2030')));
  const salary = table([{ accrued: 100, net: 87 }]);
  check(salary({ structured_data: { columns: ['Начислено', 'К выплате'], rows: [['87', '100']] } }));
  const pairs = table([{ doc: 'A', name: 'X' }, { doc: 'B', name: 'Y' }]);
  check(pairs({ structured_data: { columns: ['№', 'Имя'], rows: [['A', 'Y'], ['B', 'X']] } }));
  stage = 'database';
  const db = new DatabaseSync(new URL('company.sqlite', root), { readOnly: true });
  let reference;
  try { reference = build(db); } finally { db.close(); }
  console.log(`oracle PASS open=6 independent=${cases.length - 6}`);
  if (process.argv[2] === '--api') await run(reference);
} catch {
  console.log(`FAIL ${stage}`);
  process.exitCode = 2;
}
