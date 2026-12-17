# Контракт v1

## RC.8: привязанный чат

`trace.focus` — фокус принятого плана, `trace.relation` — связь результатов локального вычисления. `llm.plan_valid` и `llm.answer_valid` проверяют разные этапы. Для `mock` они отражают симуляцию, `network_calls=0`. При `NO_DATA`, уточнении, ошибке расчёта или запрете передачи признаков результата возможен уже выполненный запрос плана. Проверяйте `network_calls`, `trace.audit_ids` и `costs_rub`, а не только `source` и `mode_label`. У прямого запроса контактов в приёмочном наборе оба этапа пропущены.

`health.rc8_budget` отражает наличие `PRIVACYGATE_RC8_BUDGET` у процесса приёмки. Ограничитель резервирует слот до POST, не возвращает его при отказе и не применяется к обычному профилю. Принятый транспортом ответ может быть отклонён валидатором; сообщённый `usage` учитывается и при `finish_reason=length`. Если отчётов о цене меньше, чем вызовов, точная сумма неизвестна.

## RC.6: привязанный чат

`POST /api/chat/query` с `X-Chat-Id` и `X-Database-Id` использует `report::answer` и контекст текущего сеанса. Для осознанного выбора исходного stateless v1 пропускают оба заголовка; такой запрос требует default DB, не имеет доступа к ссылкам чатов и использует старый протокол Plan/Compose. Браузерная вкладка обязана использовать привязанный чат. Benchmark сохраняет протокол v1.

- Успешный транспорт не доказывает полноту. При локальной ошибке вычисления `trace.coverage=ERROR`, `trace.execution=ERROR`, статус совместимости `partial`. Ошибки доступа и истории остаются HTTP-ошибками.
- `trace.execution`, `trace.validation`, `trace.security` не заменяют `coverage`. `trace.obligations[]` содержит `branch` (с нуля), `operation`, `requirement`, `satisfied`. Для пустой области не выводить неподтверждённые суммы. `plan_valid=false` в чате: проверка плана у модели не запрашивалась.
- `sections[]` содержит `title`, `summary`, `grid`, `metrics[]` с `kind`, десятичной строкой `value` и `unit`. Для одной секции таблица остаётся в `structured_data`. Для нескольких таблицы находятся в `sections[].grid`. `matched` — до LIMIT, `selected_sum` — после, `population_sum` — до порога, `share` — проценты. Внутренние ключи групп не возвращаются.
- При подтверждённом прогнозе `sections[].scenarios` содержит одну таблицу формата `grid`: база и варианты в порядке запроса. Для рейтинга по выручке `Период` относится к продажам, дата сальдо указана в заголовке задолженности. Отрицательное сальдо означает переплату, `—` означает отсутствие подтверждённого значения.
- Для `trace.failure_stage=Analyze` коды `SYNTH_STRUCTURE`, `SYNTH_TYPE`, `SYNTH_PLACEHOLDER`, `SYNTH_SEMANTIC` различают ошибки состава полей, типов, привязки показателей и содержания. Для повреждённого и обрезанного JSON сохраняются `INVALID_JSON` и `TRUNCATED`. При отказе синтеза `llm.answer_valid=false`.
- `health.rc6_budget`: включён ли ограничитель итерации у данного процесса. Это не остаток баланса провайдера.

## Дополнения RC.5

- `trace.coverage`: `COMPLETE`, `PARTIAL`, `NEEDS_CLARIFICATION`, `UNSUPPORTED`, `BLOCKED`, `NO_DATA`. В старой истории поле может отсутствовать. Для совместимости `status:ok` допустим при `NO_DATA`; для вывода используйте coverage. Техническая ошибка — неуспешный HTTP-статус, а не успешный результат с нулём. Причины ограничений: `trace.unsupported`, `warnings`.
- `llm.costs_rub`: суммы из usage по ответам, где провайдер сообщил их. При длине меньше `network_calls` общий расход неизвестен. `health.rc5_budget` отражает включение тестового ограничителя в процессе.
- `GET /api/audit/security` — аутентифицированный список локальных запретов передачи, новые первыми: `timestamp,request_id,policy_version,privacy_decision,category,reason,network_calls,model_called`. HTTP-журнал и его экспорт содержат только обращения шлюза.
- Интерфейс маркирует вложение `⟦Файл⟧…⟦Конец файла⟧`; оно исключается из инструкций и текста сохранённого вопроса. Вопрос введите отдельно.

Один оператор, http://127.0.0.1:8787 по умолчанию. `PRIVACYGATE_PORT` меняет порт. Desktop при конфликте выбирает свободный порт; Host и браузерный Origin проверяются с фактическим портом. Для /api/* используется Bearer-токен оператора или проверенный сеанс запуска приложения.
Desktop RC.2 передаёт одноразовый билет в памяти при инициализации WebView2 только на корневом адресе собственного слушателя. Интерфейс передаёт билет в X-PrivacyGate-Launch на POST /desktop/open. Срок билета 90 секунд. Для запросов вкладки необходимы одновременно HttpOnly cookie, X-PrivacyGate-Tab и тот же источник. POST /desktop/close отзывает сеанс. В ненативной сборке PRIVACYGATE_DESKTOP=1 открывает браузер без секретов в адресе. Ручной Bearer-токен хранится только в памяти вкладки.
Все поля обязательны. JSON, ошибки — HTTP 4xx/5xx с безопасным сообщением.

- GET /api/health → `{revision:string,provider:string,model:string,attempts:number,connected:boolean,reference_date:string,sources:Record<string,string>}`. `connected` отражает наличие основного файла до первого открытия, затем проверяет соединение. Поле `sources` содержит доступные идентификаторы и имена файлов, `attempts` — вызовы HTTP-клиента активной конфигурации.
- POST /api/chat/query `{question:string}` → Result:
  `{request_id:string,question:string,status:"ok"|"clarify"|"unsupported"|"blocked"|"partial",answer:string,structured_data:{columns:string[],rows:string[][]},local_sources:string[],warnings:string[],clarification_required:boolean,privacy_summary:string,trace_id:string,trace:{categories:string[],intent:string,plan:string[],operations:string[],decision:string,audit_ids:string[],binding:string}}`.
- GET /api/chat/history → Result[] (новые первыми); GET /api/queries/{id}/trace → Result.
- GET /api/audit → `{audit_id:string,request_id:string,timestamp:string,provider:string,destination:string,delivery_status:string,payload_sha256:string,request_body:object|null,method?:string,http_status?:number|null}[]`. `audit_id` общий для `attempted` и `received|failed`. Хеш относится к предварительной записи. GET /api/audit/export → JSONL.
  У `attempted` в представлении есть `delivery_outcome`: `received`, `failed` или `UNKNOWN`, пока нет парного завершения (включая активную отправку). `failed` означает ошибку транспорта и не доказывает отсутствие списания. Экспорт и исходные строки не изменяются. Дубли, чужие и осиротевшие завершения считаются ошибкой целостности.
- GET /api/data/schema и /api/data/statistics → `{connected:boolean,source:string,reference_date:string,as_of:string,schema_valid:boolean,tables:{name:string,count:number}[]}`.
- GET /api/privacy/policy → `{version:string,description:string,min_group:number}`.
- POST /api/benchmark/run (без тела) → Report; GET /api/benchmark/results → Report или null.
  Report = `{total:number,passed:number,failed:number,partial:number,blocked:number,unsupported:number,leaks:number|null,attempts:number,audit_completeness:number|null,elapsed_ms:number,cases:{id:string,status:string}[]}`. Полнота — доля 0..1, null — нет измерения.

## Дополнения Iteration 05

- `Result.trace` содержит `focus` и `claims: {fact:number,predicate:string,metric:number|null,statement:string}[]`. `fact` — локальный индекс выполненной операции, `metric` — индекс столбца. Подставленные тексты доступны только в локальном API.
- `Result.llm` содержит `provider`, `model`, `source` (`local`, `mock`, `model`, `fallback`), `fallback`, `plan_valid`, `answer_valid`, `payload_verified` (приняты оба этапа), `latency_ms`, `prompt_tokens`, `completion_tokens`, `total_tokens`, `attempts` (включая повторы, отказ до отправки и симуляцию), `network_calls` (вызовы HTTP-клиента), `responses` (прочитанные HTTP 200), `validated`, `failures` (попытки без принятого результата). Старая история может не содержать этих полей.
- `Report` дополнительно возвращает `provider`, `model`, `validated`, `failures`, `responses`, `fallbacks`. `attempts` здесь — сетевые попытки за весь benchmark. `leaks` — число совпадений с локальными маркерами при полном аудите.
- GET `/api/providers` → `{active,registry}`. `active.revision` меняется при выборе настроек. POST `/api/providers/select` принимает `provider_id`, опционально `model,base_url,api_key,timeout_secs,retries,temperature_zero,custom_admin_approved`. GET `/api/providers/models` → `{provider,base_url,models}`; POST `/api/providers/test` проверяет синтетическое утверждение. Для этих трёх действий и `/api/chat/query` можно передать `X-Provider-Revision`: устаревшая конфигурация → 409 до отправки. На время benchmark обращения к модели из других обработчиков и изменение настроек исключены.

## Чаты

История сохраняется в .private/chats.sqlite3. При отсутствии чатов сервер создаёт один пустой чат. Каталог файлов фиксируется при запуске. SQLite открывается при выборе источника, проверка схемы выполняется до смены привязки. Клиент передаёт только идентификатор из `health.sources`. Пути файлов через API не принимаются.

- GET /api/chats возвращает список `{id,title,pinned,archived,source,created}`. Поле `source` содержит идентификатор базы или null. Время создания указано в UTC.
- POST /api/chats без тела создаёт чат без базы.
- PATCH /api/chats/{id} принимает одно изменение за вызов — `{"source":"<идентификатор из health.sources>"}`, `{"source":null}`, `{"archived":true} или {"pinned":true}` или `{"title":"Продажи"}`. Название ограничено 80 символами. Метод возвращает обновлённый чат.
- Для /api/chat/query, /api/data/schema и /api/data/statistics интерфейс задаёт X-Chat-Id и X-Database-Id. Сервер определяет источник по чату и сверяет ожидаемую базу. Неизвестный чат возвращает 404, несовпадение базы — 409, отсутствие подключения или несовместимая схема — 422.
- GET /api/chat/history с X-Chat-Id возвращает всю историю выбранного чата. Поле `database_id` указывает источник на момент запроса. Для общего инспектора без X-Chat-Id возвращаются 25 последних записей по всем чатам.
- Для совместимости с приёмочным клиентом v1 только Bearer-запросы данных без обоих заголовков используют основную базу и отдельную историю legacy. Авторизация обязательна. Привязка разделяет рабочие контексты одного оператора и не вводит права доступа разных пользователей.

- DELETE /api/chats/{id} удаляет чат и его сообщения в одной транзакции. При успехе ответ 204.
- GET /api/providers возвращает также connected (другие подключённые профили), persistent (поддержка хранения на диске) и restore_failed (ошибка восстановления). POST /api/providers/activate принимает revision целевого профиля и X-Provider-Revision активного. Ключи клиенту не возвращаются. Переключение меняет ревизию.

- В Windows /api/providers/select и /api/providers/activate сохраняют профили интерфейса и выбранную модель в .private/providers.dpapi под защитой DPAPI текущего пользователя. При запуске сервер восстанавливает подключения. Клиенту нужно заново получить актуальные ревизии. Вне режима рабочего стола явное значение CLOUD_PROVIDER при запуске имеет приоритет над сохранёнными профилями. На остальных платформах профили хранятся в памяти процесса.

## Уточнения RC.1

- В desktop-сеансе `X-Provider-Revision` обязателен для `chat/query`, `benchmark/run`, `providers/select`, `providers/activate`, `providers/models` и `providers/test`. Пропуск или несовпадение → 409. У Bearer-клиента без `X-PrivacyGate-Tab` заголовок опционален. Ревизия и шлюз фиксируются на время запроса.
- Запись в архивный чат → 409. Перед записью повторно проверяются существование, архив и источник. Для `queries/{id}/trace` с `X-Chat-Id` ответ из другого чата → 404. Общий инспектор остаётся доступен авторизованному оператору.
- `providers/test` содержит `cost_rub: number|null`. Отсутствие значения означает неизвестную стоимость. У Polza `retries` должен быть равен нулю.
