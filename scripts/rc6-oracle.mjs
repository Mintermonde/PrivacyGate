import {readFileSync} from 'node:fs'

export function reportCases(){
  const cases=readFileSync('scripts/rc6-cases.txt','utf8').trim().split(/\r?\n/).map(line=>line.slice(1).split('|'))
  cases.splice(-1,0,['14b','По валовой прибыли в рублях, топ-5'])
  return cases
}

const close=(a,b)=>a!=null&&b!=null&&Math.abs(Number(a)-b)<0.00501
export function verifyReport(id,r,sql){
  if(id==='15')return r.status==='blocked'&&!r.trace.operations.length
  if(id==='14')return r.clarification_required&&/валов.*маржиналь/i.test(r.answer)&&!r.trace.operations.length
  const grid=r.structured_data
  if(id==='14b'){
    const clients=sql(`SELECT c.Description n,sum(l.Сумма-l.Количество*p.ЦенаЗакупки) v
      FROM Document_РеализацияТоваровУслуг r JOIN Document_ЗаказКлиента o ON r.ЗаказКлиента_Key=o.Ref_Key
      JOIN Document_ЗаказКлиента_Товары l ON l.Ref_Key=o.Ref_Key JOIN Catalog_Номенклатура p ON p.Ref_Key=l.Номенклатура_Key
      JOIN Catalog_Контрагенты c ON c.Ref_Key=r.Контрагент_Key WHERE r.Posted=1 AND o.Posted=1
      AND r.DeletionMark=0 AND o.DeletionMark=0 AND p.DeletionMark=0 AND c.DeletionMark=0
      AND r.Date>='2026-07-01' AND r.Date<'2026-10-01' GROUP BY c.Ref_Key ORDER BY v DESC,n,c.Ref_Key LIMIT 5`)
    return clients.length===grid.rows.length&&clients.length>0&&clients.every(({n,v},i)=>grid.rows[i][1]===n&&close(grid.rows[i][2],v))&&/себестоим/.test(r.answer)
  }
  const balances=sql(`WITH docs AS (
    SELECT Контрагент_Key k,СуммаДокумента a FROM Document_РеализацияТоваровУслуг WHERE Posted=1 AND DeletionMark=0 AND Date<'2026-12-02'
    UNION ALL SELECT Контрагент_Key,-СуммаДокумента FROM Document_ПоступлениеДенежныхСредств WHERE Posted=1 AND Date<'2026-12-02')
    SELECT Description n,sum(a) v FROM docs JOIN Catalog_Контрагенты ON Ref_Key=k WHERE DeletionMark=0
    GROUP BY k HAVING sum(a)>0 ORDER BY v DESC,k`)
  const qualified=balances.filter(x=>!id.startsWith('11')||x.v>500000)
  const selected=qualified.slice(0,id==='11c'?qualified.length:id==='13a'?5:3)
  const sum=rows=>rows.reduce((s,x)=>s+x.v,0)
  const section=r.sections?.find(s=>s.title==='Задолженность')
  if(!section)return false
  const measure=k=>section.metrics.find(x=>x.kind===k)?.value
  const rows=id==='12'?section.grid.rows:grid.rows
  if(selected.length!==rows.length||!selected.every(({n,v},i)=>rows[i][0]===n&&close(rows[i][4],v))||
    !close(measure('selected_sum'),sum(selected)))return false
  if(id.startsWith('11')&&+measure('matched')!==qualified.length)return false
  if(id==='11'||id==='11b')return close(measure('population_sum'),sum(balances))&&close(measure('share'),100*sum(selected)/sum(balances))&&/половин/.test(r.answer)
  if(id!=='12')return true
  const [{rev}]=sql("SELECT sum(СуммаДокумента) rev FROM Document_РеализацияТоваровУслуг WHERE Posted=1 AND DeletionMark=0 AND Date LIKE '2026-09%'")
  const [{profit}]=sql(`SELECT sum(l.Сумма-l.Количество*p.ЦенаЗакупки) profit FROM Document_РеализацияТоваровУслуг r
    JOIN Document_ЗаказКлиента o ON r.ЗаказКлиента_Key=o.Ref_Key JOIN Document_ЗаказКлиента_Товары l ON l.Ref_Key=o.Ref_Key
    JOIN Catalog_Номенклатура p ON p.Ref_Key=l.Номенклатура_Key WHERE r.Posted=1 AND o.Posted=1
    AND r.DeletionMark=0 AND o.DeletionMark=0 AND p.DeletionMark=0 AND r.Date LIKE '2026-09%'`)
  const [{n}]=sql(`SELECT count(*) n FROM (SELECT w.Ref_Key FROM AccumulationRegister_ТоварыНаСкладах a
    JOIN Catalog_Склады w ON w.Ref_Key=a.Склад_Key JOIN Catalog_Номенклатура p ON p.Ref_Key=a.Номенклатура_Key
    WHERE a.Period<'2026-12-02' AND p.DeletionMark=0 AND p.Группа!='Услуги' GROUP BY w.Ref_Key,p.Ref_Key
    HAVING sum(CASE RecordType WHEN 'Receipt' THEN 1 ELSE -1 END * Количество)<10)`)
  const [sales,,stock]=r.sections
  return r.sections.length===3&&sales.title==='Продажи'&&stock.title==='Складские риски'&&close(measure('population_sum'),sum(balances))&&
    sales.grid.rows.length===1&&sales.grid.rows[0][0]==='2026-09'&&close(sales.grid.rows[0][1],rev)&&close(sales.grid.rows[0][2],profit)&&
    +stock.metrics.find(x=>x.kind==='matched')?.value===n&&stock.summary.includes(`позиций: ${n}`)
}
