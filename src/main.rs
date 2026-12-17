#![forbid(unsafe_code)]
#![cfg_attr(feature = "native", windows_subsystem = "windows")]
mod benchmark;
mod chats;
mod data;
mod desktop;
#[cfg(any(feature = "lab", test))]
mod lab;
mod model;
#[cfg(feature = "native")]
mod native;
mod pipeline;
mod profiles;
mod report;
#[cfg(feature = "standalone")]
mod standalone;

use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::NaiveDate;
use gateway::{
    ConnectionTestResult, Gateway, GatewayConfig, GatewayStatus,
    registry::{CatalogEntry, ProviderProfile, REGISTRY, RoutingOptions, curated_catalog},
};
use model::*;
use secrecy::{ExposeSecret, SecretString};
use serde::Serialize;
use sqlx::SqlitePool;
use std::{env, path::PathBuf, sync::Arc};
use tokio::sync::RwLock;
use utoipa::{OpenApi, ToSchema};
use uuid::Uuid;

struct App {
    dialogues:
        tokio::sync::Mutex<std::collections::BTreeMap<String, (String, engine::dialogue::Context)>>,
    gateway: RwLock<Gateway>,
    saved: tokio::sync::Mutex<Vec<Gateway>>,
    store: profiles::Store,
    restore_failed: bool,
    databases: RwLock<chats::Catalog>,
    history: SqlitePool,
    today: NaiveDate,
    dataset: PathBuf,
    report: RwLock<Option<benchmark::Report>>,
    scopes: tokio::sync::Mutex<Vec<engine::ScopeFingerprint>>,
    polza_catalog: RwLock<Vec<CatalogEntry>>,
}
type Shared = Arc<App>;
type Api<T> = Result<Json<T>, StatusCode>;
const INTERNAL: StatusCode = StatusCode::INTERNAL_SERVER_ERROR;

#[derive(OpenApi)]
#[openapi(
    paths(
        health,
        schema,
        statistics,
        query,
        history,
        trace,
        audit,
        export,
        run,
        results,
        policy,
        chats::list,
        chats::create,
        chats::update,
        chats::remove
    ),
    components(schemas(
        chats::Chat,
        chats::Change,
        Question,
        LocalAnswer,
        Grid,
        Trace,
        Status,
        AuditEntry,
        Health,
        Policy,
        data::Schema,
        data::Table,
        benchmark::Report,
        benchmark::Case
    ))
)]
struct ApiDoc;

#[derive(Serialize, ToSchema)]
struct Health {
    lab: bool,
    rc5_budget: bool,
    rc6_budget: bool,
    rc8_budget: bool,
    revision: String,
    sources: std::collections::BTreeMap<String, String>,
    provider: String,
    model: String,
    attempts: u64,
    connected: bool,
    reference_date: String,
}

#[utoipa::path(get,path="/api/health",responses((status=200,body=Health)))]
async fn health(State(app): State<Shared>) -> Json<Health> {
    let gw = app.gateway.read().await;
    let databases = app.databases.read().await;
    Json(Health {
        lab: cfg!(all(feature = "lab", windows)),
        rc5_budget: env::var_os("PRIVACYGATE_RC5_BUDGET").is_some(),
        rc6_budget: env::var_os("PRIVACYGATE_RC6_BUDGET").is_some(),
        rc8_budget: env::var_os("PRIVACYGATE_RC8_BUDGET").is_some(),
        revision: gw.status().revision,
        provider: gw.provider().into(),
        model: gw.model().into(),
        attempts: gw.attempts(),
        sources: databases
            .values()
            .filter(|db| db.present())
            .map(|db| (db.id.clone(), db.display_name()))
            .collect(),
        connected: match databases.get("default") {
            Some(db) => db.available().await,
            None => false,
        },
        reference_date: app.today.to_string(),
    })
}

#[utoipa::path(get,path="/api/data/schema",responses((status=200,body=data::Schema)))]
async fn schema(State(app): State<Shared>, headers: HeaderMap) -> Result<Response, StatusCode> {
    let (_, source) = chats::binding(&app.history, &headers, false).await?;
    let db = chats::connection(&app, &source).await?;
    Ok(Json(&db.schema).into_response())
}

#[utoipa::path(get,path="/api/data/statistics",responses((status=200,body=data::Schema)))]
async fn statistics(app: State<Shared>, headers: HeaderMap) -> Result<Response, StatusCode> {
    schema(app, headers).await
}

#[derive(Serialize, ToSchema)]
struct Policy {
    version: &'static str,
    description: &'static str,
    min_group: usize,
}

#[utoipa::path(get,path="/api/privacy/policy",responses((status=200,body=Policy)))]
async fn policy(State(app): State<Shared>) -> Json<Policy> {
    let min_group = app.gateway.read().await.min_group();
    Json(Policy {
        version: "2",
        description: "Только разрешённая структура задач. Точные значения и фильтры остаются в локальном контуре.",
        min_group,
    })
}

#[derive(Serialize)]
struct ProvidersState {
    active: GatewayStatus,
    connected: Vec<GatewayStatus>,
    restore_failed: bool,
    persistent: bool,
    registry: &'static [ProviderProfile],
    catalog: Vec<CatalogEntry>,
    polza_catalog: Vec<CatalogEntry>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectProvider {
    provider_id: String,
    base_url: Option<String>,
    model: Option<String>,
    api_key: Option<String>,
    timeout_secs: Option<u64>,
    retries: Option<u8>,
    temperature_zero: Option<bool>,
    custom_admin_approved: Option<bool>,
    #[serde(default)]
    routing: Option<RoutingOptions>,
}

async fn providers_get(State(app): State<Shared>) -> Json<ProvidersState> {
    let gw = app.gateway.read().await;
    let cached_polza = app.polza_catalog.read().await;
    let polza_catalog = if cached_polza.is_empty() {
        curated_catalog("polza")
    } else {
        cached_polza.clone()
    };
    Json(ProvidersState {
        active: gw.status(),
        restore_failed: app.restore_failed,
        persistent: cfg!(windows),
        connected: app.saved.lock().await.iter().map(Gateway::status).collect(),
        registry: REGISTRY,
        catalog: gw.catalog_snapshot(),
        polza_catalog,
    })
}

async fn providers_select(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<SelectProvider>,
) -> Result<Json<GatewayStatus>, (StatusCode, Json<serde_json::Value>)> {
    let mut active = app.gateway.try_write().map_err(|_| {
        (
            StatusCode::CONFLICT,
            Json(serde_json::json!({"error":"Провайдер занят"})),
        )
    })?;
    check_revision(&active, &headers).map_err(provider_busy)?;
    let min_group = active.min_group();
    let default_timeout =
        gateway::registry::find_profile(&input.provider_id).map_or(20, |p| p.default_timeout_secs);
    let mut cfg = GatewayConfig {
        provider_id: input.provider_id,
        base_url: input.base_url,
        model: input.model,
        api_key: input
            .api_key
            .filter(|s| !s.trim().is_empty())
            .map(|s| SecretString::from(s.trim().to_owned())),
        timeout_secs: input.timeout_secs.unwrap_or(default_timeout),
        retries: input.retries.unwrap_or(0),
        min_group,
        temperature_zero: input.temperature_zero.unwrap_or(true),
        custom_admin_approved: input.custom_admin_approved == Some(true),
        routing: input.routing.unwrap_or_default(),
    };
    let storage_error = |_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(
                serde_json::json!({"error":"Не удалось сохранить профиль. Проверьте доступ к файлу .private/providers.dpapi и учётную запись Windows."}),
            ),
        )
    };
    app.store.reuse_key(&mut cfg).map_err(storage_error)?;
    let extra = if cfg.provider_id == "polza" {
        let mut cat = app.polza_catalog.read().await.clone();
        let target_model = cfg.model.as_deref().unwrap_or_default();
        let has_entry = !target_model.is_empty() && cat.iter().any(|e| e.id == target_model);
        if !has_entry
            && !target_model.is_empty()
            && let Ok(Ok(live)) = tokio::time::timeout(
                std::time::Duration::from_secs(4),
                Gateway::fetch_public_polza_catalog(),
            )
            .await
        {
            let _ = std::fs::write(
                ".private/polza_catalog.json",
                serde_json::to_vec(&live).unwrap_or_default(),
            );
            *app.polza_catalog.write().await = live.clone();
            cat = live;
        }
        cat
    } else {
        Vec::new()
    };
    let next = active
        .reconfigure_with_catalog(cfg.clone(), &extra)
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?;
    app.store.select(&next, Some(&cfg)).map_err(storage_error)?;
    let mut saved = app.saved.lock().await;
    saved.retain(|g| !same_model(g, &next));
    if same_model(&active, &next) {
        *active = next;
    } else {
        saved.push(std::mem::replace(&mut *active, next));
    }
    Ok(Json(active.status()))
}

fn same_model(a: &Gateway, b: &Gateway) -> bool {
    a.provider() == b.provider()
        && a.model() == b.model()
        && a.status().base_url == b.status().base_url
}

#[derive(serde::Deserialize)]
struct Activate {
    revision: String,
}

async fn activate(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<Activate>,
) -> Api<GatewayStatus> {
    let mut active = app.gateway.try_write().map_err(|_| StatusCode::CONFLICT)?;
    check_revision(&active, &headers)?;
    let mut saved = app.saved.lock().await;
    let other = saved
        .iter_mut()
        .find(|g| g.status().revision == input.revision)
        .ok_or(StatusCode::CONFLICT)?;
    app.store.select(other, None).map_err(|_| INTERNAL)?;
    std::mem::swap(&mut *active, other);
    active.renew_revision();
    Ok(Json(active.status()))
}

fn check_revision(gw: &Gateway, headers: &HeaderMap) -> Result<(), StatusCode> {
    match headers.get("x-provider-revision") {
        Some(expected) if expected.as_bytes() == gw.status().revision.as_bytes() => Ok(()),
        None if !headers.contains_key("x-privacygate-tab") => Ok(()),
        _ => Err(StatusCode::CONFLICT),
    }
}

fn provider_busy(status: StatusCode) -> (StatusCode, Json<serde_json::Value>) {
    (
        status,
        Json(
            serde_json::json!({"error":"Конфигурация изменилась или идёт тестирование. Обновите список провайдеров."}),
        ),
    )
}

async fn providers_test(
    State(app): State<Shared>,
    headers: HeaderMap,
) -> Result<Json<ConnectionTestResult>, (StatusCode, Json<serde_json::Value>)> {
    let _guard = app
        .report
        .try_read()
        .map_err(|_| provider_busy(StatusCode::CONFLICT))?;
    let gw = app.gateway.read().await;
    check_revision(&gw, &headers).map_err(provider_busy)?;
    gw.test_connection().await.map(Json).map_err(|e| {
        let code = gateway::classify_error(&e);
        let http_status = gateway::extract_http_status(&e);
        (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({
                "error": gateway::safe_error_message(code, http_status),
                "code": code,
                "http_status": http_status
            })),
        )
    })
}

#[derive(serde::Deserialize, Default)]
struct ModelsQuery {
    provider_id: Option<String>,
}

async fn providers_models(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<ModelsQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let _guard = app
        .report
        .try_read()
        .map_err(|_| provider_busy(StatusCode::CONFLICT))?;
    let gw = app.gateway.read().await;
    check_revision(&gw, &headers).map_err(provider_busy)?;
    if query.provider_id.as_deref() == Some("polza") && gw.provider() != "polza" {
        let catalog = Gateway::fetch_public_polza_catalog().await.map_err(|e| {
            let code = gateway::classify_error(&e);
            let http_status = gateway::extract_http_status(&e);
            (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({
                    "error": gateway::safe_error_message(code, http_status),
                    "code": code,
                    "http_status": http_status
                })),
            )
        })?;
        *app.polza_catalog.write().await = catalog.clone();
        let _ = std::fs::write(
            ".private/polza_catalog.json",
            serde_json::to_vec(&catalog).unwrap_or_default(),
        );
        let models: Vec<String> = catalog.iter().map(|c| c.id.clone()).collect();
        return Ok(Json(serde_json::json!({
            "models": models,
            "catalog": catalog,
            "provider": "polza",
            "base_url": "https://polza.ai/api/v1"
        })));
    }
    let catalog = gw.list_catalog().await.map_err(|e| {
        let code = gateway::classify_error(&e);
        let http_status = gateway::extract_http_status(&e);
        (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({
                "error": gateway::safe_error_message(code, http_status),
                "code": code,
                "http_status": http_status
            })),
        )
    })?;
    if gw.provider() == "polza" {
        gw.set_catalog(catalog.clone());
        *app.polza_catalog.write().await = catalog.clone();
        let _ = std::fs::write(
            ".private/polza_catalog.json",
            serde_json::to_vec(&catalog).unwrap_or_default(),
        );
    }
    let models: Vec<String> = catalog.iter().map(|c| c.id.clone()).collect();
    Ok(Json(serde_json::json!({
        "models": models,
        "catalog": catalog,
        "provider": gw.provider(),
        "base_url": gw.status().base_url
    })))
}

#[utoipa::path(post,path="/api/chat/query",request_body=Question,responses((status=200,body=LocalAnswer),(status=400,description="Некорректный запрос")))]
async fn query(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<Question>,
) -> Api<LocalAnswer> {
    let started = std::time::Instant::now();
    let question = input.question.trim();
    if question.is_empty() || question.chars().count() > 4096 || question.contains('\0') {
        return Err(StatusCode::BAD_REQUEST);
    }
    let _guard = app.report.try_read().map_err(|_| StatusCode::CONFLICT)?;
    let gw = app.gateway.read().await;
    check_revision(&gw, &headers)?;
    let mut contexts = app.dialogues.lock().await;
    let (chat, source) = chats::binding(&app.history, &headers, true).await?;
    let db = chats::connection(&app, &source).await?;
    let (mut out, next) = if chat == "legacy" {
        (
            pipeline::ask(&app, &db.pool, &gw, question.into())
                .await
                .map_err(|_| INTERNAL)?,
            None,
        )
    } else {
        let prior = contexts
            .get(&chat)
            .filter(|(id, _)| id == &source)
            .map(|(_, ctx)| ctx);
        report::answer(&app, &db.pool, &gw, question, prior).await
    };
    out.completed_at = Some(chrono::Utc::now().to_rfc3339());
    out.elapsed = Some(started.elapsed().as_secs_f64());
    let json =
        data::seal(&serde_json::to_string(&out).map_err(|_| INTERNAL)?).map_err(|_| INTERNAL)?;
    let mut tx = app.history.begin().await.map_err(|_| INTERNAL)?;
    // The operator may have deleted, archived or rebound the chat during generation.
    if chat != "legacy" {
        let (bound, archived): (Option<String>, bool) =
            sqlx::query_as("SELECT source,archived FROM chats WHERE id=?")
                .bind(&chat)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|_| INTERNAL)?
                .ok_or(StatusCode::NOT_FOUND)?;
        if archived || bound.as_ref() != Some(&source) {
            return Err(StatusCode::CONFLICT);
        }
    }
    sqlx::query("INSERT INTO history VALUES(?,?,?,?)")
        .bind(&out.request_id)
        .bind(json)
        .bind(&chat)
        .bind(&source)
        .execute(&mut *tx)
        .await
        .map_err(|_| INTERNAL)?;
    sqlx::query(
        "UPDATE chats SET updated=last_insert_rowid(),
                 title=CASE WHEN title='' THEN ? ELSE title END WHERE id=?",
    )
    .bind(data::seal(&question.chars().take(80).collect::<String>()).map_err(|_| INTERNAL)?)
    .bind(&chat)
    .execute(&mut *tx)
    .await
    .map_err(|_| INTERNAL)?;
    if chat == "legacy" {
        sqlx::query(
            "DELETE FROM history WHERE chat='legacy' AND rowid NOT IN
                     (SELECT rowid FROM history WHERE chat='legacy' ORDER BY rowid DESC LIMIT 25)",
        )
        .execute(&mut *tx)
        .await
        .map_err(|_| INTERNAL)?;
    }
    tx.commit().await.map_err(|_| INTERNAL)?;
    if let Some(ctx) = next {
        contexts.insert(chat, (source, ctx));
    } else if out.trace.coverage != "NEEDS_CLARIFICATION" {
        contexts.remove(&chat);
    }
    Ok(Json(out))
}

#[utoipa::path(get,path="/api/chat/history",responses((status=200,body=[LocalAnswer])))]
async fn history(State(app): State<Shared>, headers: HeaderMap) -> Api<Vec<serde_json::Value>> {
    let chat = chats::chat_id(&headers)?;
    let rows: Vec<(Vec<u8>,String)> = sqlx::query_as("SELECT result,source FROM history WHERE (? IS NULL OR chat=?) ORDER BY rowid DESC LIMIT CASE WHEN ? IS NULL THEN 25 ELSE -1 END")
        .bind(chat).bind(chat).bind(chat)
        .fetch_all(&app.history)
        .await
        .map_err(|_| INTERNAL)?;
    let mut messages = Vec::with_capacity(rows.len());
    for (bytes, source) in rows {
        let mut message: serde_json::Value =
            serde_json::from_str(&data::reveal(bytes).map_err(|_| INTERNAL)?)
                .map_err(|_| INTERNAL)?;
        message
            .as_object_mut()
            .ok_or(INTERNAL)?
            .insert("database_id".into(), source.into());
        messages.push(message);
    }
    Ok(Json(messages))
}

#[utoipa::path(get,path="/api/queries/{id}/trace",params(("id"=String,Path)),responses((status=200,body=LocalAnswer)))]
async fn trace(
    State(app): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Api<LocalAnswer> {
    let chat = chats::chat_id(&headers)?;
    let row: Vec<u8> =
        sqlx::query_scalar("SELECT result FROM history WHERE id=? AND (? IS NULL OR chat=?)")
            .bind(id)
            .bind(chat)
            .bind(chat)
            .fetch_optional(&app.history)
            .await
            .map_err(|_| INTERNAL)?
            .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Json(
        serde_json::from_str(&data::reveal(row).map_err(|_| INTERNAL)?).map_err(|_| INTERNAL)?,
    ))
}

async fn security_events(State(app): State<Shared>) -> Api<Vec<serde_json::Value>> {
    Ok(Json(
        app.gateway
            .read()
            .await
            .security_events()
            .await
            .map_err(|_| INTERNAL)?,
    ))
}

#[utoipa::path(get,path="/api/audit",responses((status=200,body=[AuditEntry])))]
async fn audit(State(app): State<Shared>) -> Api<Vec<AuditEntry>> {
    let raw = app
        .gateway
        .read()
        .await
        .audit()
        .await
        .map_err(|_| INTERNAL)?;
    Ok(Json(pipeline::audit_entries(&raw).map_err(|_| INTERNAL)?))
}

#[utoipa::path(get,path="/api/audit/export",responses((status=200,content_type="application/x-ndjson",body=String)))]
async fn export(State(app): State<Shared>) -> Result<Response, StatusCode> {
    let raw = app
        .gateway
        .read()
        .await
        .audit()
        .await
        .map_err(|_| INTERNAL)?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/x-ndjson"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=audit.jsonl",
            ),
        ],
        raw,
    )
        .into_response())
}

#[utoipa::path(post,path="/api/benchmark/run",responses((status=200,body=benchmark::Report)))]
async fn run(State(app): State<Shared>, headers: HeaderMap) -> Api<benchmark::Report> {
    let mut report = app.report.try_write().map_err(|_| StatusCode::CONFLICT)?;
    let gw = app.gateway.read().await;
    check_revision(&gw, &headers)?;
    let result = benchmark::run(&app, &gw)
        .await
        .map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
    *report = Some(result.clone());
    Ok(Json(result))
}

#[utoipa::path(get,path="/api/benchmark/results",responses((status=200,body=Option<benchmark::Report>)))]
async fn results(State(app): State<Shared>) -> Json<Option<benchmark::Report>> {
    Json(app.report.read().await.clone())
}

async fn authorize(State(token): State<Arc<SecretString>>, req: Request, next: Next) -> Response {
    let auth = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    if auth != Some(token.expose_secret()) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    next.run(req).await
}

async fn local_only(State(port): State<u16>, req: Request, next: Next) -> Response {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok());
    if !host.is_some_and(|h| h == format!("127.0.0.1:{port}") || h == format!("localhost:{port}")) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut response = next.run(req).await;
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(header::CONTENT_SECURITY_POLICY,HeaderValue::from_static("default-src 'self'; connect-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'; object-src 'none'"));
    response
}

fn routes(app: Shared, token: SecretString, desktop: Arc<desktop::Session>) -> Router {
    let port = desktop.port;
    let api = Router::new()
        .route("/health", get(health))
        .route("/sources", get(chats::list_sources))
        .route(
            "/sources/{id}",
            axum::routing::patch(chats::rename_source).delete(chats::remove_source),
        )
        .route("/sources/{id}/check", post(chats::check_source))
        .route("/data/schema", get(schema))
        .route("/data/statistics", get(statistics))
        .route("/chats", get(chats::list).post(chats::create))
        .route(
            "/chats/{id}",
            axum::routing::patch(chats::update).delete(chats::remove),
        )
        .route("/chat/query", post(query))
        .route("/chat/history", get(history))
        .route("/queries/{id}/trace", get(trace))
        .route("/privacy/policy", get(policy))
        .route("/providers", get(providers_get))
        .route("/providers/select", post(providers_select))
        .route("/providers/activate", post(activate))
        .route("/providers/test", post(providers_test))
        .route("/providers/models", get(providers_models))
        .route("/audit", get(audit))
        .route("/audit/export", get(export))
        .route("/audit/security", get(security_events))
        .route("/benchmark/run", post(run))
        .route("/benchmark/results", get(results))
        .route("/openapi.json", get(|| async { Json(ApiDoc::openapi()) }));
    #[cfg(any(feature = "lab", test))]
    let api = api.route("/lab/query", post(lab::query));
    let api = api
        .layer(DefaultBodyLimit::max(32 * 1024))
        .layer(middleware::from_fn_with_state(Arc::new(token), authorize))
        .with_state(app);
    let router = Router::new()
        .nest("/api", api)
        .route(
            "/desktop/open",
            post(desktop::open).with_state(desktop.clone()),
        )
        .route(
            "/desktop/close",
            post(desktop::close).with_state(desktop.clone()),
        )
        .layer(middleware::from_fn_with_state(
            desktop,
            desktop::authenticate,
        ));
    #[cfg(feature = "standalone")]
    let router = router.fallback(get(standalone::asset));
    #[cfg(not(feature = "standalone"))]
    let router = router.fallback_service(tower_http::services::ServeDir::new("frontend/dist"));
    router.layer(middleware::from_fn_with_state(port, local_only))
}

#[cfg(feature = "native")]
fn main() {
    if std::panic::catch_unwind(native::run).is_err() {
        native::error(
            "Ошибка запуска окна PrivacyGate. Проверьте Microsoft Edge WebView2 Runtime.",
        );
    }
}

#[cfg(not(feature = "native"))]
#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_target(false)
        .with_max_level(tracing::Level::INFO)
        .init();
    #[cfg(feature = "standalone")]
    let _lock = standalone::prepare()?;
    let launch =
        env::var("PRIVACYGATE_DESKTOP").map_or(cfg!(feature = "standalone"), |flag| flag == "1");
    let (listener, router, desktop, _) = backend(launch).await?;
    if launch {
        desktop.launch();
    }
    tracing::info!("Press Ctrl+C to stop PrivacyGate.");
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

async fn backend(
    launch: bool,
) -> Result<(
    tokio::net::TcpListener,
    Router,
    Arc<desktop::Session>,
    Shared,
)> {
    std::fs::create_dir_all(".private")?;
    let dataset = PathBuf::from(
        env::var_os("PRIVACYGATE_DB")
            .unwrap_or_else(|| ".private/uchebnye-dannye/company.sqlite".into()),
    );
    let today = env::var("REFERENCE_DATE")
        .unwrap_or_else(|_| "2026-12-01".into())
        .parse()
        .context("Invalid REFERENCE_DATE")?;
    let history = data::history_db().await?;
    let databases = chats::catalog(&dataset, &history).await?;
    let gateway = Gateway::from_env()
        .await
        .map_err(|_| anyhow::anyhow!("Check provider configuration"))?;
    let store = profiles::Store(".private/providers.dpapi".into());
    let (gateway, saved, restore_failed) = if env::var_os("CLOUD_PROVIDER").is_some() && !launch {
        // Explicit command-line and isolated acceptance profiles take precedence.
        (gateway, Vec::new(), false)
    } else {
        store.restore(gateway).await
    };
    let cached_polza_catalog: Vec<gateway::registry::CatalogEntry> =
        std::fs::read(".private/polza_catalog.json")
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
    if !cached_polza_catalog.is_empty() {
        if gateway.provider() == "polza" {
            gateway.set_catalog(cached_polza_catalog.clone());
        }
        for s in &saved {
            if s.provider() == "polza" {
                s.set_catalog(cached_polza_catalog.clone());
            }
        }
    }
    let provider_label = gateway.provider().to_owned();
    let app = Arc::new(App {
        dialogues: Default::default(),
        gateway: RwLock::new(gateway),
        saved: tokio::sync::Mutex::new(saved),
        store,
        restore_failed,
        databases: RwLock::new(databases),
        today,
        dataset,
        history,
        report: RwLock::new(None),
        scopes: tokio::sync::Mutex::new(Vec::new()),
        polza_catalog: RwLock::new(cached_polza_catalog),
    });
    let port = env::var("PRIVACYGATE_PORT")
        .unwrap_or_else(|_| "8787".into())
        .parse::<u16>()?;
    let listener = match tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).await
    {
        Err(e)
            if (launch || cfg!(feature = "standalone"))
                && e.kind() == std::io::ErrorKind::AddrInUse =>
        {
            tracing::info!("Port {port} busy, selecting a free loopback port");
            tokio::net::TcpListener::bind("127.0.0.1:0").await?
        }
        result => result?,
    };
    let port = listener.local_addr()?.port();
    let token = match env::var("PRIVACYGATE_TOKEN") {
        Ok(v) if !v.is_empty() => v,
        _ if cfg!(feature = "native") => Uuid::new_v4().simple().to_string(),
        _ if cfg!(feature = "standalone") && !launch => {
            anyhow::bail!("Set PRIVACYGATE_TOKEN for headless mode")
        }
        _ => {
            let random = Uuid::new_v4().simple().to_string();
            std::fs::write(".private/access-token", &random)?;
            tracing::info!(
                "Copy the local token: Get-Content .private/access-token | Set-Clipboard"
            );
            random
        }
    };
    ensure!(
        token.len() >= 24 && token.bytes().all(|b| b.is_ascii_graphic()),
        "Set a strong local token (24+ printable ASCII characters without spaces)"
    );
    tracing::info!("PrivacyGate http://127.0.0.1:{port} · {}", provider_label);
    let desktop = Arc::new(desktop::Session::new(&token, port));
    Ok((
        listener,
        routes(app.clone(), token.into(), desktop.clone()),
        desktop,
        app,
    ))
}

#[cfg(not(feature = "native"))]
async fn shutdown() {
    #[cfg(feature = "standalone")]
    {
        let (send, recv) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            for line in std::io::stdin().lines().map_while(Result::ok) {
                if line.trim() == "exit" {
                    let _ = send.send(());
                    break;
                }
            }
        });
        tokio::select! {
            Ok(())=recv=>{},
            _=tokio::signal::ctrl_c()=>{},
        }
    }
    #[cfg(not(feature = "standalone"))]
    let _ = tokio::signal::ctrl_c().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use tower::ServiceExt;
    #[tokio::test]
    async fn private_routes_require_auth_and_loopback_host() {
        let token = Uuid::new_v4().to_string();
        let router = Router::new()
            .route("/", get(|| async { "local" }))
            .layer(middleware::from_fn_with_state(
                Arc::new(SecretString::from(token.clone())),
                authorize,
            ))
            .layer(middleware::from_fn_with_state(8787u16, local_only));
        for (host, credential, status) in [
            ("localhost:8787", "bad", 401),
            ("example.invalid", &token, 403),
            ("127.0.0.1:8787", &token, 200),
        ] {
            let r = axum::http::Request::builder()
                .header("host", host)
                .header("authorization", format!("Bearer {credential}"))
                .body(axum::body::Body::empty())
                .unwrap();
            assert_eq!(router.clone().oneshot(r).await.unwrap().status(), status);
        }
    }
}
