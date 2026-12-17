# PrivacyGate Desktop v1.0.0-rc.7 — Release Notes

**Ветка:** `iteration-11`  
**Дата выпуска RC.7:** 2026-12-17  
**Предшествующая версия:** `1.0.0-rc.6` (`12ddf2f`)

---

## Что нового в RC.7

1. **Универсальный композиционный движок (`crates/engine/src/expr.rs`, `accounting.rs`, `customers.rs`):**
   - Введён типизированный AST выражений (`Add`, `Sub`, `Mul`, `Div`, `Sum`, `Average`, `Count`, `CountDistinct`, `Min`, `Max`, `Percentage`, `Ratio`, `AbsoluteChange`, `RelativeChange`, `Conditional`, `DerivedMetric`, `ScenarioProjection`) в точной десятичной арифметике `rust_decimal::Decimal` без динамического SQL и `eval`.
   - Разделены знаменатели (`Population`, `Matched`, `TopN`, `PriorSelection`, `CurrentPage`).
   - В сценариях погашения (`apply_scenario`) реализована копеечная выверка остатка `remaining = round2(base) - round2(projected)` при банковском округлении `ROUND_HALF_UP` / `MidpointAwayFromZero`.
2. **Семантическое понимание и структурный контекст диалога (`semantic.rs`, `intake.rs`, `dialogue.rs`):**
   - Универсальный разбор числительных словами и цифрами, дробей (`четверть`, `половина`, `треть`, `три четверти`, `a/b`), процентов и удельных отношений (`на каждые N ₽ выручки`).
   - Контрфактические расчёты маржи с раздельной привязкой целевого и базового периодов (`ProfitAtRefMargin`, `RevenueForRefProfit`).
   - Инверсия предикатов исключения (`«исключи тех, кто перечислит меньше N»` \(\Rightarrow \text{ProjectedValue} \ge N\)) и защита от коллизии с базовыми порогами.
   - Структурный контекст диалога (`BaselineSnapshot`): удержание выбранной группы, ставки сценария, пост-фильтра, сдвига периода (включая кварталы) и сравнения с первоначальной выборкой.
3. **Содержательная безопасная проекция и защита приватности (`gateway`, `report.rs`, `Security.tsx`):**
   - Закрытый ASCII-словарь структурных признаков `SafeSignals` и обобщённый режим `Goal::Analyze` с побайтовой проверкой `ValidatedPayload::check`.
   - Жёсткая блокировка `DisclosureGuard` до выхода в сеть для узких выборок с ПДн (`Policy blocked`).
   - Явные режимы в Инспекторе: `Local deterministic answer`, `Local LLM-assisted answer`, `Cloud LLM-assisted answer`, `Cloud verification suggestion`, `Model unavailable`, `Validation rejected`, `Policy blocked`, `Partial result`.
   - Исключены ложные статусы `COMPLETE` (новые `Obligation` + детектор неподдерживаемой статистики) и подавлены лишние детализированные таблицы при чистом подсчёте складских позиций.
4. **Независимая математическая верификация и аудит:**
   - [docs/RC7_ARCHITECTURE_AUDIT.md](docs/RC7_ARCHITECTURE_AUDIT.md)
   - [docs/DATA_INTEGRITY_AUDIT.md](docs/DATA_INTEGRITY_AUDIT.md)
   - [docs/METRIC_DEFINITIONS.md](docs/METRIC_DEFINITIONS.md)
   - [docs/INDEPENDENT_ORACLE_REPORT.md](docs/INDEPENDENT_ORACLE_REPORT.md)
   - [docs/LLM_INTELLIGENCE_REPORT.md](docs/LLM_INTELLIGENCE_REPORT.md)
   - [docs/MATH_CORRECTNESS_REPORT.md](docs/MATH_CORRECTNESS_REPORT.md)
   - [docs/RC7_ACCEPTANCE_REPORT.md](docs/RC7_ACCEPTANCE_REPORT.md)

---

## Сборка и контрольные суммы (SHA-256)

Локальные артефакты (не включаются в Git):
- Desktop EXE: `dist/v1.0.0-rc.7/desktop/PrivacyGate.exe` (`24 519 168` байт)  
  `SHA-256`: `4E30A00068326BAE9891A3BFC4738035D7FFD991921D5BC09676B71CCEAF703B`
- Подписанный Microsoft `WebView2Loader.dll`: `dist/v1.0.0-rc.7/desktop/WebView2Loader.dll`  
  `SHA-256`: `86545B66CDB0603BC26B626FB9AD610CB6E71F28D468F5EA66DF23B03DDA96D5`
- Portable ZIP: `dist/v1.0.0-rc.7/PrivacyGate-1.0.0-rc.7-x64.zip`  
  `SHA-256`: `BEAAEEE2E542274051F068AC246ED222F8E4FA73BBD9FA01CBFC0659184D5C8D`

---

## Подтверждённые результаты тестирования RC.7

- `cargo fmt`, `cargo clippy -- -D warnings`, Rust Workspace (`83/83`), Native Rust (`15/15`), Vitest (`5/5`), Frontend build (`tsc --noEmit` + Vite): **PASS**.
- `scripts/semantic.mjs`: **185/185 PASS**.
- `Argus Mock`: **73/73 PASS** (`benchmark/run`: 6/6); `Argus Ollama Strict qwen3:8b`: **73/73 PASS** (`142/142` парный аудит, `0` fallback, `benchmark/run`: 6/6, `leaks=0`).
- `scripts/rc7_acceptance.py` (HTTP API vs Python `Decimal` Oracle): **58/58** (синтетика) + **58/58** (локальная БД).
- `scripts/oracle.py`: **51/51** (синтетическая БД), **54/54** (реальная БД `?mode=ro`), **1000/1000** (генеративные `Decimal`).
- `scripts/mutation_test.py`: **22/22** мутаций пойманы (`survived: []`).
- `Playwright E2E --workers=1`: **12/12 PASS**.
- Portable `release-smoke.ps1`: **3/3 WebView2** (включая DPI 1.25x, занятый порт, изоляцию вне репозитория) + перенос профиля `RC.6 -> RC.7`: **PASS**.
- Платные облачные вызовы: **не запускались (0 ₽)**.

---

## Известные ограничения

- Внешние платные облачные провайдеры (Polza / OpenAI / др.) на этапе RC.7 не вызывались без отдельного подтверждения расхода баланса; для реального облачного подтверждения требуется явное одобрение пользователя и активный API-ключ.
- Нативные диалоги выбора файлов ОС (`pick_database` / `rfd`) проверены на уровне Tauri capability и Rust-интеграции; физический клик в системном окне проводника Windows в headless CI не эмулируется.
- В учебной схеме без партионного учёта себестоимость базируется на актуальной `Catalog_Номенклатура.ЦенаЗакупки` (6 позиций без закупочной цены учитываются с нулевой себестоимостью).
