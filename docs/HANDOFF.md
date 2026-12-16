# Передача работы (Handoff · RC.2 / iteration-08)

- **Репозиторий:** `https://github.com/Mintermonde/PrivacyGate`
- **Ветка:** `iteration-08`

## Что выполнено в RC.2 (iteration-08)

- Восстановлен и доведён динамический каталог БД (`Arc`/`RwLock<Catalog>`), Tauri-команда `pick_database` (`rfd::AsyncFileDialog`), разрешение `allow-pick-database` и сохранение путей/имён источников под Windows DPAPI (`selected_databases`, `source_names`).
- Реализован раздел настроек «Источники данных» ([frontend/src/DataSources.tsx](file:///d:/PrivacyGate/frontend/src/DataSources.tsx)) и подключение/выбор/создание источника прямо из модального окна «База данных» в чате ([frontend/src/Shell.tsx](file:///d:/PrivacyGate/frontend/src/Shell.tsx)) без перезапуска backend.
- Добавлены эндпоинты `/api/sources`, `/api/sources/{id}/check`, `/api/sources/{id}` (`PATCH`/`DELETE`), проверка read-only и совместимости схемы до регистрации, изоляция привязки по чатам и сохранение привязки при удалении/перемещении источника без автопереключения.
- Пересобраны `PrivacyGate.exe`, `PrivacyGate-1.0.0-rc.2-x64.zip` и `WebView2Loader.dll`; пройдены `release-smoke.ps1`, Rust `59/59`, Native `12/12`, Vitest `4/4`, Playwright `12/12`, Argus Mock `73/73`.

## Что проверить вручную перед финальным релизом

1. Интерактивно кликнуть «Добавить источник» в запущенном `PrivacyGate.exe` и выбрать реальную локальную SQLite через системный диалог Windows.
2. При необходимости прогнать `Argus` с локальной `Ollama (qwen3:8b)` после финального слияния в `main`.
3. Для будущей итерации: реализовать драйверы PostgreSQL, MS SQL Server и MySQL (сейчас в UI честно отмечены как «В разработке»).
