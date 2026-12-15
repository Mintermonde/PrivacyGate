# Контракт v1

Один оператор, http://127.0.0.1:8787, все /api/* требуют Authorization: Bearer <локальный токен>.
UI запрашивает токен при входе (или читает #token=… один раз и сразу очищает fragment), хранит только в памяти.
Все поля обязательны. JSON, ошибки — HTTP 4xx/5xx с безопасным сообщением.

- GET /api/health → `{provider:string,model:string,attempts:number,connected:boolean,reference_date:string}`. `connected` проверяет БД, `attempts` — вызовы HTTP-клиента активной конфигурации.
- POST /api/chat/query `{question:string}` → Result:
  `{request_id:string,question:string,status:"ok"|"clarify"|"unsupported"|"blocked"|"partial",answer:string,structured_data:{columns:string[],rows:string[][]},local_sources:string[],warnings:string[],clarification_required:boolean,privacy_summary:string,trace_id:string,trace:{categories:string[],intent:string,plan:string[],operations:string[],decision:string,audit_ids:string[],binding:string}}`.
- GET /api/chat/history → Result[] (новые первыми); GET /api/queries/{id}/trace → Result.
- GET /api/audit → `{audit_id:string,request_id:string,timestamp:string,provider:string,destination:string,delivery_status:string,payload_sha256:string,request_body:object|null,method?:string,http_status?:number|null}[]`. `audit_id` общий для `attempted` и `received|failed`. Хеш относится к предварительной записи. GET /api/audit/export → JSONL.
- GET /api/data/schema и /api/data/statistics → `{connected:boolean,source:string,reference_date:string,as_of:string,schema_valid:boolean,tables:{name:string,count:number}[]}`.
- GET /api/privacy/policy → `{version:string,description:string,min_group:number}`.
- POST /api/benchmark/run (без тела) → Report; GET /api/benchmark/results → Report или null.
  Report = `{total:number,passed:number,failed:number,partial:number,blocked:number,unsupported:number,leaks:number|null,attempts:number,audit_completeness:number|null,elapsed_ms:number,cases:{id:string,status:string}[]}`. Полнота — доля 0..1, null — нет измерения.

## Дополнения Iteration 05

- `Result.trace` содержит `focus` и `claims: {fact:number,predicate:string,metric:number|null,statement:string}[]`. `fact` — локальный индекс выполненной операции, `metric` — индекс столбца. Подставленные тексты доступны только в локальном API.
- `Result.llm` содержит `provider`, `model`, `source` (`local`, `mock`, `model`, `fallback`), `fallback`, `plan_valid`, `answer_valid`, `payload_verified` (приняты оба этапа), `latency_ms`, `prompt_tokens`, `completion_tokens`, `total_tokens`, `attempts` (включая повторы, отказ до отправки и симуляцию), `network_calls` (вызовы HTTP-клиента), `responses` (прочитанные HTTP 200), `validated`, `failures` (попытки без принятого результата). Старая история может не содержать этих полей.
- `Report` дополнительно возвращает `provider`, `model`, `validated`, `failures`, `responses`, `fallbacks`. `attempts` здесь — сетевые попытки за весь benchmark. `leaks` — число совпадений с локальными маркерами при полном аудите.
- GET `/api/providers` → `{active,registry}`. `active.revision` меняется при выборе настроек. POST `/api/providers/select` принимает `provider_id`, опционально `model,base_url,api_key,timeout_secs,retries,temperature_zero,custom_admin_approved`. GET `/api/providers/models` → `{provider,base_url,models}`; POST `/api/providers/test` проверяет синтетическое утверждение. Для этих трёх действий и `/api/chat/query` можно передать `X-Provider-Revision`: устаревшая конфигурация → 409 до отправки. На время benchmark обращения к модели из других обработчиков и изменение настроек исключены.
