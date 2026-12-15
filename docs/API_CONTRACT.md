# Контракт v1

Один оператор, http://127.0.0.1:8787, все /api/* требуют Authorization: Bearer <локальный токен>.
UI запрашивает токен при входе (или читает #token=… один раз и сразу очищает fragment), хранит только в памяти.
Все поля обязательны. JSON, ошибки — HTTP 4xx/5xx с безопасным сообщением.

- GET /api/health → `{provider:string, connected:boolean, reference_date:string}`.
- POST /api/chat/query `{question:string}` → Result:
  `{request_id:string,question:string,status:"ok"|"clarify"|"unsupported"|"blocked"|"partial",answer:string,structured_data:{columns:string[],rows:string[][]},local_sources:string[],warnings:string[],clarification_required:boolean,privacy_summary:string,trace_id:string,trace:{categories:string[],intent:string,plan:string[],operations:string[],decision:string,audit_ids:string[],binding:string}}`.
- GET /api/chat/history → Result[] (новые первыми); GET /api/queries/{id}/trace → Result.
- GET /api/audit → `{audit_id:string,request_id:string,timestamp:string,provider:string,destination:string,delivery_status:string,payload_sha256:string,request_body:object}[]`. Связь с инспектором через request_id. GET /api/audit/export → JSONL.
- GET /api/data/schema и /api/data/statistics → `{connected:boolean,source:string,reference_date:string,as_of:string,schema_valid:boolean,tables:{name:string,count:number}[]}`.
- GET /api/privacy/policy → `{version:string,description:string,min_group:number}`.
- POST /api/benchmark/run (без тела) → Report; GET /api/benchmark/results → Report или null.
  Report = `{total:number,passed:number,failed:number,partial:number,blocked:number,unsupported:number,leaks:number|null,attempts:number,audit_completeness:number|null,elapsed_ms:number,cases:{id:string,status:string}[]}`. Полнота — доля 0..1, null — нет измерения.
