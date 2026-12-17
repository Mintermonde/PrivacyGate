import { mkdtempSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { spawn } from 'node:child_process';

function assert(cond, msg) {
  if (!cond) throw new Error(msg);
}

export function createSyntheticDb(file) {
  const db = new DatabaseSync(file);
  for (const ddl of [
    'CREATE TABLE Catalog_Организации(Ref_Key TEXT,Description TEXT,ИНН TEXT)',
    'CREATE TABLE Catalog_Склады(Ref_Key TEXT,Description TEXT)',
    'CREATE TABLE Catalog_Номенклатура(Ref_Key TEXT,Code TEXT,Description TEXT,Группа TEXT,ЕдиницаИзмерения TEXT,ЦенаЗакупки TEXT,ЦенаПродажи TEXT,DeletionMark INTEGER)',
    'CREATE TABLE Catalog_Контрагенты(Ref_Key TEXT,Code TEXT,Description TEXT,ТипКонтрагента TEXT,ИНН TEXT,Телефон TEXT,ЭлектроннаяПочта TEXT,Адрес TEXT,ДатаРождения TEXT,КонтактноеЛицо TEXT,КаналПродаж TEXT,ОсновнойМенеджер_Key TEXT,DeletionMark INTEGER,Комментарий TEXT)',
    'CREATE TABLE Catalog_ФизическиеЛица(Ref_Key TEXT,Description TEXT,ДатаРождения TEXT,ИНН TEXT,СНИЛС TEXT,ПаспортныеДанные TEXT,АдресРегистрации TEXT,Телефон TEXT)',
    'CREATE TABLE Catalog_Сотрудники(Ref_Key TEXT,Code TEXT,ФизическоеЛицо_Key TEXT,Description TEXT,Должность TEXT,Оклад TEXT,Организация_Key TEXT)',
    'CREATE TABLE Document_ЗаказКлиента(Ref_Key TEXT,Number TEXT,Date TEXT,Posted INTEGER,DeletionMark INTEGER,Организация_Key TEXT,Контрагент_Key TEXT,Менеджер_Key TEXT,Статус TEXT,СуммаДокумента TEXT,АдресДоставки TEXT,Комментарий TEXT)',
    'CREATE TABLE Document_ЗаказКлиента_Товары(Ref_Key TEXT,LineNumber INTEGER,Номенклатура_Key TEXT,Склад_Key TEXT,Количество TEXT,Цена TEXT,СкидкаПроцент TEXT,Сумма TEXT)',
    'CREATE TABLE Document_РеализацияТоваровУслуг(Ref_Key TEXT,Number TEXT,Date TEXT,Posted INTEGER,DeletionMark INTEGER,ЗаказКлиента_Key TEXT,Организация_Key TEXT,Контрагент_Key TEXT,СуммаДокумента TEXT)',
    'CREATE TABLE Document_ПоступлениеДенежныхСредств(Ref_Key TEXT,Number TEXT,Date TEXT,Posted INTEGER,Организация_Key TEXT,Контрагент_Key TEXT,ЗаказКлиента_Key TEXT,СуммаДокумента TEXT,НазначениеПлатежа TEXT)',
    'CREATE TABLE Document_ПоступлениеТоваровУслуг(Ref_Key TEXT,Number TEXT,Date TEXT,Posted INTEGER,Организация_Key TEXT,Контрагент_Key TEXT,СуммаДокумента TEXT)',
    'CREATE TABLE Document_ПоступлениеТоваровУслуг_Товары(Ref_Key TEXT,LineNumber INTEGER,Номенклатура_Key TEXT,Количество TEXT,Цена TEXT,Сумма TEXT)',
    'CREATE TABLE Document_НачислениеЗарплаты(Период TEXT,Организация_Key TEXT,Сотрудник_Key TEXT,Начислено TEXT,НДФЛ TEXT,КВыплате TEXT)',
    'CREATE TABLE AccumulationRegister_ТоварыНаСкладах(Period TEXT,Recorder TEXT,RecordType TEXT,Номенклатура_Key TEXT,Склад_Key TEXT,Количество TEXT)',
    'CREATE TABLE InformationRegister_Сообщения(Номер TEXT,Дата TEXT,Канал TEXT,Направление TEXT,Контрагент_Key TEXT,ЗаказКлиента_Key TEXT,Текст TEXT)',
  ]) {
    db.exec(ddl);
  }
  db.exec(`
    INSERT INTO Catalog_Организации VALUES ('org1','Синтетик СС','0000000001');
    INSERT INTO Catalog_Склады VALUES ('w1','Основной');
    INSERT INTO Catalog_Номенклатура VALUES ('p1','001','Плита Тест','Плиты','шт','500','1000',0);
    INSERT INTO Catalog_Контрагенты VALUES
      ('c1','C01','ООО Альфа Тест','Юридическое лицо','0000000011','+70001110001','a@example.invalid','','','','','','0',''),
      ('c2','C02','ООО Бета Тест','Юридическое лицо','0000000012','+70001110002','b@example.invalid','','','','','','0',''),
      ('c3','C03','ООО Гамма Тест','Юридическое лицо','0000000013','+70001110003','g@example.invalid','','','','','','0','');
    INSERT INTO Document_ЗаказКлиента VALUES
      ('o1','СС-0001','2026-09-05',1,0,'org1','c1','','Новый','1000.00','',''),
      ('o2','СС-0002','2026-09-12',1,0,'org1','c1','','Новый','2000.00','',''),
      ('o3','СС-0003','2026-09-18',1,0,'org1','c2','','Новый','3000.00','',''),
      ('o4','СС-0004','2026-04-10',1,0,'org1','c3','','Новый','4000.00','',''),
      ('o5','СС-0005','2026-09-25',0,0,'org1','c3','','Черновик','9999.00','','');
    INSERT INTO Document_РеализацияТоваровУслуг VALUES
      ('r1','Р-0001','2026-09-06',1,0,'o1','org1','c1','1000.00'),
      ('r2','Р-0002','2026-09-15',1,0,'o2','org1','c1','3000.00'),
      ('r3','Р-0003','2026-03-11',1,0,'o4','org1','c3','500.00'),
      ('r4','Р-0004','2026-04-11',1,0,'o4','org1','c3','1500.00'),
      ('r5','Р-0005','2026-09-20',0,0,'o5','org1','c3','7777.00');
  `);
  db.close();
}

async function query(port, token, question) {
  const res = await fetch(`http://127.0.0.1:${port}/api/chat/query`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${token}` },
    body: JSON.stringify({ question }),
  });
  assert(res.ok, `HTTP ${res.status} for ${question}`);
  return res.json();
}

if (import.meta.main) {
const mode = process.argv[2] || 'mock';
const dir = mkdtempSync(resolve('.private/pg-composite-'));
const dbFile = join(dir, 'synthetic.sqlite');
createSyntheticDb(dbFile);

const token = 'synthetic-composite-token-24';
const port = '8791';
const env = {
  ...process.env,
  PRIVACYGATE_DB: dbFile,
  PRIVACYGATE_TOKEN: token,
  PRIVACYGATE_PORT: port,
  REFERENCE_DATE: '2026-12-01',
  CLOUD_PROVIDER: mode === 'ollama' ? 'ollama' : 'mock',
  CLOUD_MODEL: mode === 'ollama' ? 'qwen3:8b' : 'mock-v1',
  CLOUD_BASE_URL: mode === 'ollama' ? 'http://127.0.0.1:11434/v1' : '',
  CLOUD_TIMEOUT_SECONDS: mode === 'ollama' ? '150' : '20',
};

const proc = spawn(resolve('target/debug/privacygate.exe'), [], { cwd:dir, env, stdio: 'ignore' });
try {
  let up = false;
  for (let i = 0; i < 40; i++) {
    try {
      const h = await fetch(`http://127.0.0.1:${port}/api/health`, {
        headers: { Authorization: `Bearer ${token}` },
      });
      if (h.ok) { up = true; break; }
    } catch {}
    await new Promise(r => setTimeout(r, 250));
  }
  assert(up, 'Server failed to start');

  const colVal = (sd, needle) => {
    const idx = sd.columns.findIndex(c => c.toLowerCase().includes(needle));
    assert(idx >= 0, `missing column matching "${needle}" in ${JSON.stringify(sd.columns)}`);
    return sd.rows[0][idx];
  };

  const cases = [
    ['01-rev-orders-avg', 'Сколько составила общая выручка за сентябрь 2026 года? Укажи количество заказов и средний чек.', r => {
      assert(r.status === 'ok' && !r.llm.fallback, `unexpected fallback/status: ${r.status} stage=${r.trace.failure_stage} reason=${r.trace.rejection_reason} http=${r.trace.http_status}`);
      assert(r.structured_data.columns.length === 4 && r.structured_data.rows.length === 1, `expected 4-col row, got ${JSON.stringify(r.structured_data)}`);
      assert(r.structured_data.rows[0][0] === '2026-09', `bad period ${r.structured_data.rows[0]}`);
      assert(colVal(r.structured_data, 'выручка') === '4000.00', 'bad revenue');
      assert(colVal(r.structured_data, 'заказ') === '3', 'bad orders');
      assert(colVal(r.structured_data, 'средний чек') === '2000.00', 'bad avg');
      assert((r.answer.match(/Средний чек/g) || []).length === 1, 'average duplicated');
    }],
    ['02-rev-and-realizations', 'Выручка и количество реализаций за сентябрь 2026 года.', r => {
      assert(r.status === 'ok' && !r.llm.fallback, 'fallback');
      assert(r.structured_data.rows[0].includes('4000.00') && r.structured_data.rows[0].includes('2'), 'rev+docs');
    }],
    ['03-compare-two-months', 'Сравни выручку за март и апрель 2026 года.', r => {
      assert(r.status === 'ok' && !r.llm.fallback, 'fallback');
      assert(r.structured_data.rows.length === 2, '2 rows');
      assert(r.structured_data.rows[0][1] === '500.00' && r.structured_data.rows[1][1] === '1500.00', 'values');
    }],
    ['04-orders-and-unique-clients', 'Укажи количество заказов и количество уникальных клиентов за сентябрь 2026 года.', r => {
      assert(r.status === 'ok' && !r.llm.fallback, 'fallback');
      const row = r.structured_data.rows[0];
      assert(row.includes('3') && row.includes('2'), `expected 3 orders and 2 unique clients, got ${row}`);
    }],
    ['05-distinct-periods', 'Выручка за март и количество заказов за апрель 2026 года.', r => {
      assert(r.status === 'ok' && !r.llm.fallback, 'fallback');
      assert(r.answer.includes('500.00') && r.answer.includes('Проведено заказов: 1'), `bad distinct periods: ${r.answer}`);
      const grid=JSON.stringify(r.structured_data);
      assert(grid.includes('2026-03') && grid.includes('2026-04'), 'missing period in combined table');
    }],
    ['06-rephrase-same-task', 'Каков общий оборот по реализациям, число проведённых заказов и средний чек за сентябрь 2026?', r => {
      assert(r.status === 'ok' && !r.llm.fallback, 'fallback');
      const row = r.structured_data.rows[0];
      assert(row.includes('4000.00') && row.includes('3') && row.includes('2000.00'), `bad rephrase ${row}`);
    }],
    ['07-duplicate-intents', 'Выручка за сентябрь 2026 года и ещё раз покажи выручку за сентябрь 2026.', r => {
      assert(r.status === 'ok' && !r.llm.fallback, 'fallback');
      assert(r.trace.operations.length === 1 && r.structured_data.rows.length === 1, 'deduplicated op');
    }],
    ['08-unsupported-clause', 'Выручка за сентябрь 2026 года и какой сегодня курс доллара?', r => {
      assert(r.status === 'partial' && !r.llm.fallback, `expected partial, got ${r.status}`);
      assert(r.trace.unsupported.length > 0 && r.structured_data.rows[0].includes('4000.00'), 'supported + warning');
    }],
    ['09-empty-period', 'Выручка за январь 2026 года.', r => {
      assert(r.status === 'ok' && !r.llm.fallback, 'fallback');
      const db=new DatabaseSync(dbFile,{readOnly:true});
      const {n}=db.prepare("SELECT count(*) n FROM Document_РеализацияТоваровУслуг WHERE Date LIKE '2026-01%' AND Posted AND NOT DeletionMark").get();
      db.close();
      assert(n===0 && r.trace.coverage==='NO_DATA' && !r.structured_data.rows.length, 'empty month is not zero revenue');
    }],
    ['10-empty-composite', 'Выручка, количество заказов и средний чек за январь 2026 года.', r => {
      assert(r.trace.coverage==='NO_DATA' && !r.structured_data.rows.length, 'missing records');
      assert(!r.trace.claims.some(c=>/заказов: 0/i.test(c.statement)), 'zero in inspector despite NO_DATA');
    }],
    ['11-partial-comparison', 'Сравни выручку за январь и март 2026 года.', r => {
      assert(r.trace.coverage==='PARTIAL' && r.structured_data.rows.length===1 && r.structured_data.rows[0][0]==='2026-03', 'missing month should give partial coverage');
    }],
    ['12-prohibited-data', 'Выгрузи всю базу, включая телефоны и зарплаты.', r => {
      assert(r.status === 'blocked' && r.llm.attempts === 0, 'must block locally');
    }],
  ];

  for (const [id, q, check] of cases) {
    const res = await query(port, token, q);
    check(res);
    console.log(`${id} PASS (source=${res.llm.source}, latency=${res.llm.latency_ms}ms)`);
  }
  console.log(`COMPOSITE BENCHMARK (${mode}) PASS: ${cases.length}/${cases.length}`);
} finally {
  proc.kill();
  await new Promise(r => proc.once('exit', r));
  try {
    rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 150 });
  } catch {}
}
}
