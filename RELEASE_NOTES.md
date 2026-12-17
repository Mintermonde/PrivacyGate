# PrivacyGate Desktop v1.0.0-rc.8 — Release Notes

**Ветка:** `iteration-12`  
**Дата сборки RC.8:** 2026-12-17  
**Предшествующая версия:** `1.0.0-rc.7`

---

## Что нового в RC.8

1. **Cloud-first архитектура (`crates/gateway/src/cloud.rs`, `src/report.rs`):**
   - Два безопасных этапа участия LLM: планирование по `SafeSemanticRequest` (`interpret_semantic_plan`) и свободный аналитический синтез по одноразовым плейсхолдерам `SafeEvidenceBundle` (`synthesize_analytical_answer`).
   - Жёсткая проверка вывода модели (`validate_and_bind_synthesis`) с блокировкой выдуманных чисел, валют/`%`, чужих токенов, URL и SQL, а также локальной подстановкой точных значений `Decimal`.
   - Сохранение жёсткой локальной блокировки `Policy blocked` для запросов с ПДн и узких выборок (`DisclosureGuard`).
2. **Универсальный движок и устранение дефектов RC.7 (`crates/engine`, `src/report.rs`, `frontend/src/Workspace.tsx`):**
   - Композиционное объединение `Orders JOIN Debt` с независимыми порогами по заказам и задолженности.
   - Разделение закупочной стоимости и дефицита (`Shortage`), исправление коллизии `order_filter` с `"по заказу <номер>"`, явный аудит `NULL` vs `0` закупочных цен.
   - Сохранение контекста диалога на `PARTIAL`-ходах, поддержка контрфактической структуры затрат, дедупликация предупреждений.
   - Явные метаданные `Grid.column_units` (`rubles`, `percent`, `percent_points`, `count`, `quantity`, `date`, `text`), `detail_columns`, `no_table` и компактное транспонирование сравнений.
3. **Одностраничное описание приватности для заказчика:** [docs/PRIVACY_EXPLANATION.md](docs/PRIVACY_EXPLANATION.md).

---

## Сборка и контрольные суммы (SHA-256)

Локальные артефакты (в `dist/v1.0.0-rc.8/`, не включаются в Git):
- Desktop EXE: `dist/v1.0.0-rc.8/desktop/PrivacyGate.exe` (`24 845 824` байта)  
  `SHA-256`: `B77507CDAC8EB5E3099B24E3B6B05609D320A34C5D1D2E7DDF8AEF256EDD2240`
- Подписанный Microsoft `WebView2Loader.dll`: `dist/v1.0.0-rc.8/desktop/WebView2Loader.dll`  
  `SHA-256`: `86545B66CDB0603BC26B626FB9AD610CB6E71F28D468F5EA66DF23B03DDA96D5`
- Portable ZIP: `dist/v1.0.0-rc.8/PrivacyGate-1.0.0-rc.8-x64.zip`  
  `SHA-256`: `9AC635815416B14E4075B91110D162C5874B48A77FDB624B42A0BB28FDD2DB07`
- Файл сумм: `dist/v1.0.0-rc.8/SHA256SUMS.txt`

---

## Подтверждённые результаты тестирования RC.8

Подробный отчёт: [docs/RC8_ACCEPTANCE_REPORT.md](docs/RC8_ACCEPTANCE_REPORT.md).
- `scripts/test.ps1` (`cargo fmt`, `cargo clippy -- -D warnings`, Rust Workspace `86/86`, `vitest` `7/7`): **PASS**.
- `cargo test --locked --features native`: **PASS (17/17)**.
- `scripts/semantic.mjs`: **PASS (185/185)**; `scripts/composite.mjs mock`: **PASS (12/12)**.
- `Playwright E2E --workers=1`: **PASS (12/12)**.
- Portable `scripts/release-smoke.ps1` в WebView2 вне репозитория: **PASS (3/3)**.
- Независимый Node BigInt Oracle (`58/58`) + проверка 11 регрессий RC.7 / 5 holdout / loopback LLM без утечек (`16/16`): **PASS**.
- **Не выполнены в этом окружении:** `python scripts/rc8_acceptance.py --provider both` (нет Python и Ollama), `scripts/argus.mjs` (нет `.private/uchebnye-dannye/company.sqlite`), платные облачные вызовы (`0 ₽`).
