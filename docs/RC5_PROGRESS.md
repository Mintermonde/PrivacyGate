# RC.5 · iteration-09

1. База: чистые `iteration-10` и origin на `19957df`, fast-forward `iteration-09` с RC.3. Проверены handoff, контракт, master prompt (разделы), матрица ТЗ, Argus и цепочка intake → resolve → execute → bind. RC.4: Rust 65 PASS, 1 opt-in ignored, Vitest 5 PASS (обёртка PowerShell вернула 1), SQL oracle 6+67 PASS.
2. `cargo build`, `node --no-warnings scripts/rc5.mjs`: до изменений T04/05/06/08/09/10 FAIL на локальном API, T01/02/03/07 проходят проверяемые условия, отдельного coverage нет. T01–03 реконструированы. Утеря ограничений в intake и исполнителях, подмена клиента заказом, ложные подстроки, пустой агрегат и аудит без причины. Критерии зафиксированы до исправлений.
3. Бесплатный `--catalog`: штатное восстановление DPAPI на изолированной зашифрованной копии PASS; доступны Qwen4 и DeepSeek V4.1 Flash 1214. Платных вызовов пока нет. Далее: IR, исполнение, coverage, политика, регрессии, облако, сборка.
4. Локальный IR расширен типами группировки, агрегации, сортировки и границ, запросами полей, причин и производных. `cargo test -p engine compositional_constraints` PASS. Исполнители и контроль покрытия — следующий шаг.
