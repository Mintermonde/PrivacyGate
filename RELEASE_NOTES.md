# PrivacyGate Desktop v1.0.0-rc.8 — Release Notes

**Ветка:** `iteration-12`  
**Дата сборки RC.8:** 2026-12-17  
**Предшествующая версия:** `1.0.0-rc.7`

---

## Что нового в RC.8

1. **Cloud-first архитектура (`crates/gateway/src/cloud.rs`, `src/report.rs`):**
   - Два безопасных этапа участия LLM: планирование по `SafeSemanticRequest` (`interpret_semantic_plan`) и свободный аналитический синтез по одноразовым плейсхолдерам `SafeEvidenceBundle` (`synthesize_analytical_answer`).
   - Жёсткая проверка вывода модели (`validate_and_bind_synthesis`) с блокировкой выдуманных чисел, валют/`%`, чужих токенов, URL и SQL, а также локальной подстановкой точных значений `Decimal`.
    - Для распознанных прямых запросов ПДн оба этапа блокируются локально. Для узких выборок `DisclosureGuard` может запретить синтез уже после обезличенного запроса плана.
2. **Универсальный движок и устранение дефектов RC.7 (`crates/engine`, `src/report.rs`, `frontend/src/Workspace.tsx`):**
   - Композиционное объединение `Orders JOIN Debt` с независимыми порогами по заказам и задолженности.
   - Разделение закупочной стоимости и дефицита (`Shortage`), исправление коллизии `order_filter` с `"по заказу <номер>"`, явный аудит `NULL` vs `0` закупочных цен.
   - Сохранение контекста диалога на `PARTIAL`-ходах, поддержка контрфактической структуры затрат, дедупликация предупреждений.
   - Явные метаданные `Grid.column_units` (`rubles`, `percent`, `percent_points`, `count`, `quantity`, `date`, `text`), `detail_columns`, `no_table` и компактное транспонирование сравнений.
3. **Одностраничное описание приватности для заказчика:** [docs/PRIVACY_EXPLANATION.md](docs/PRIVACY_EXPLANATION.md).

---

## Сборка и контрольные суммы (SHA-256)

Локальные артефакты (в `dist/v1.0.0-rc.8/`, не включаются в Git):
- Desktop EXE: `dist/v1.0.0-rc.8/desktop/PrivacyGate.exe` (`24 804 864` байта)
  `SHA-256`: `0D79C926C7E83AA2176AB01679802228320FD3321A13EDAF66FC0F4B258403F3`
- Подписанный Microsoft `WebView2Loader.dll`: `dist/v1.0.0-rc.8/desktop/WebView2Loader.dll`  
  `SHA-256`: `86545B66CDB0603BC26B626FB9AD610CB6E71F28D468F5EA66DF23B03DDA96D5`
- Portable ZIP: `dist/v1.0.0-rc.8/PrivacyGate-1.0.0-rc.8-x64.zip`  
  `SHA-256`: `9C0D32CC330C3AF635EAE73B6D14FB11D405B330B13CE5A3553AE2A2A8B4B934`
- Файл сумм: `dist/v1.0.0-rc.8/SHA256SUMS.txt`

---

## Подтверждённые результаты тестирования RC.8

Подробный отчёт: [docs/RC8_ACCEPTANCE_REPORT.md](docs/RC8_ACCEPTANCE_REPORT.md).
- `scripts/test.ps1` (`cargo fmt`, `cargo clippy -- -D warnings`, Rust Workspace `88/88`, `vitest` `7/7`): **PASS**.
- `cargo test --locked --features native`: **PASS (17/17)**.
- `scripts/semantic.mjs`: **PASS (185/185)**; `scripts/composite.mjs mock`: **PASS (12/12)**.
- `Playwright E2E --workers=1`: **PASS (12/12)**.
- Portable `scripts/release-smoke.ps1` в WebView2 вне репозитория: **PASS (3/3)**.
- Независимый Node BigInt Oracle (`58/58`) + проверка 11 регрессий RC.7 / 5 holdout / loopback LLM без утечек (`16/16`): **PASS**.
- Python Oracle и 22 мутации: **PASS**. API и учебная БД: 58/58 + 30/30. Argus Mock и Ollama Strict: 73/73 каждый.
- Привязанный чат: Mock 18/18, Ollama 26/26. **Статус RC.8 — PARTIAL**: Polza.AI 22/27, включая ошибки транспорта и отклонённый текст. См. протокол по стоимости и безопасности выше.
