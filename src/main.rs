#![forbid(unsafe_code)]
mod benchmark;
mod data;
mod model;
mod pipeline;

use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::NaiveDate;
use gateway::{
    ConnectionTestResult, Gateway, GatewayConfig, GatewayStatus,
    registry::{ProviderProfile, REGISTRY},
};
use model::*;
use secrecy::{ExposeSecret, SecretString};
use serde::Serialize;
use sqlx::SqlitePool;
use std::{env, path::PathBuf, sync::Arc};
use tokio::sync::RwLock;
use tower_http::services::ServeDir;
use utoipa::{OpenApi, ToSchema};
use uuid::Uuid;

struct App {
    gateway: RwLock<Gateway>,
    db: SqlitePool,
    history: SqlitePool,
    today: NaiveDate,
    dataset: PathBuf,
    schema: data::Schema,
    report: RwLock<Option<benchmark::Report>>,
    scopes: tokio::sync::Mutex<Vec<engine::ScopeFingerprint>>,
}
type Shared = Arc<App>;
type Api<T> = Result<Json<T>, StatusCode>;
const INTERNAL: StatusCode = StatusCode::INTERNAL_SERVER_ERROR;

#[derive(OpenApi)]
#[openapi(
    paths(
        health, schema, statistics, query, history, trace, audit, export, run, results, policy
    ),
    components(schemas(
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
    provider: String,
    model: String,
    attempts: u64,
    connected: bool,
    reference_date: String,
}

#[utoipa::path(get,path="/api/health",responses((status=200,body=Health)))]
async fn health(State(app): State<Shared>) -> Json<Health> {
    let gw = app.gateway.read().await;
    Json(Health {
        provider: gw.provider().into(),
        model: gw.model().into(),
        attempts: gw.attempts(),
        connected: sqlx::query("SELECT 1").execute(&app.db).await.is_ok(),
        reference_date: app.today.to_string(),
    })
}

#[utoipa::path(get,path="/api/data/schema",responses((status=200,body=data::Schema)))]
async fn schema(State(app): State<Shared>) -> Response {
    Json(&app.schema).into_response()
}

#[utoipa::path(get,path="/api/data/statistics",responses((status=200,body=data::Schema)))]
async fn statistics(app: State<Shared>) -> Response {
    schema(app).await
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
    registry: &'static [ProviderProfile],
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
}

async fn providers_get(State(app): State<Shared>) -> Json<ProvidersState> {
    let gw = app.gateway.read().await;
    Json(ProvidersState {
        active: gw.status(),
        registry: REGISTRY,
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
    let cfg = GatewayConfig {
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
    };
    let next = active.reconfigure(cfg).await.map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
    })?;
    let status = next.status();
    *active = next;
    Ok(Json(status))
}

fn check_revision(gw: &Gateway, headers: &HeaderMap) -> Result<(), StatusCode> {
    if let Some(expected) = headers.get("x-provider-revision")
        && expected.as_bytes() != gw.status().revision.as_bytes()
    {
        return Err(StatusCode::CONFLICT);
    }
    Ok(())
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
        (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
    })
}

async fn providers_models(
    State(app): State<Shared>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let _guard = app
        .report
        .try_read()
        .map_err(|_| provider_busy(StatusCode::CONFLICT))?;
    let gw = app.gateway.read().await;
    check_revision(&gw, &headers).map_err(provider_busy)?;
    let models = gw.list_models().await.map_err(|e| {
        (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
    })?;
    Ok(Json(
        serde_json::json!({ "models": models,"provider":gw.provider(),"base_url":gw.status().base_url }),
    ))
}

#[utoipa::path(post,path="/api/chat/query",request_body=Question,responses((status=200,body=LocalAnswer),(status=400,description="Некорректный запрос")))]
async fn query(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<Question>,
) -> Api<LocalAnswer> {
    let question = input.question.trim();
    if question.is_empty() || question.chars().count() > 4096 || question.contains('\0') {
        return Err(StatusCode::BAD_REQUEST);
    }
    let _guard = app.report.try_read().map_err(|_| StatusCode::CONFLICT)?;
    let gw = app.gateway.read().await;
    check_revision(&gw, &headers)?;
    let out = pipeline::ask(&app, &gw, question.into())
        .await
        .map_err(|_| INTERNAL)?;
    let json = serde_json::to_string(&out).map_err(|_| INTERNAL)?;
    let mut tx = app.history.begin().await.map_err(|_| INTERNAL)?;
    sqlx::query("INSERT INTO history VALUES(?,?)")
        .bind(&out.request_id)
        .bind(json)
        .execute(&mut *tx)
        .await
        .map_err(|_| INTERNAL)?;
    sqlx::query("DELETE FROM history WHERE rowid NOT IN (SELECT rowid FROM history ORDER BY rowid DESC LIMIT 25)").execute(&mut *tx).await.map_err(|_|INTERNAL)?;
    tx.commit().await.map_err(|_| INTERNAL)?;
    Ok(Json(out))
}

#[utoipa::path(get,path="/api/chat/history",responses((status=200,body=[LocalAnswer])))]
async fn history(State(app): State<Shared>) -> Api<Vec<LocalAnswer>> {
    let rows: Vec<String> = sqlx::query_scalar("SELECT result FROM history ORDER BY rowid DESC")
        .fetch_all(&app.history)
        .await
        .map_err(|_| INTERNAL)?;
    Ok(Json(
        rows.iter()
            .map(|s| serde_json::from_str(s))
            .collect::<serde_json::Result<_>>()
            .map_err(|_| INTERNAL)?,
    ))
}

#[utoipa::path(get,path="/api/queries/{id}/trace",params(("id"=String,Path)),responses((status=200,body=LocalAnswer)))]
async fn trace(State(app): State<Shared>, Path(id): Path<String>) -> Api<LocalAnswer> {
    let row: String = sqlx::query_scalar("SELECT result FROM history WHERE id=?")
        .bind(id)
        .fetch_optional(&app.history)
        .await
        .map_err(|_| INTERNAL)?
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Json(serde_json::from_str(&row).map_err(|_| INTERNAL)?))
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
async fn run(State(app): State<Shared>) -> Api<benchmark::Report> {
    let mut report = app.report.try_write().map_err(|_| StatusCode::CONFLICT)?;
    let result = benchmark::run(&app)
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

async fn local_only(req: Request, next: Next) -> Response {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok());
    if !matches!(host, Some("127.0.0.1:8787" | "localhost:8787")) {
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

fn routes(app: Shared, token: SecretString) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route("/data/schema", get(schema))
        .route("/data/statistics", get(statistics))
        .route("/chat/query", post(query))
        .route("/chat/history", get(history))
        .route("/queries/{id}/trace", get(trace))
        .route("/privacy/policy", get(policy))
        .route("/providers", get(providers_get))
        .route("/providers/select", post(providers_select))
        .route("/providers/test", post(providers_test))
        .route("/providers/models", get(providers_models))
        .route("/audit", get(audit))
        .route("/audit/export", get(export))
        .route("/benchmark/run", post(run))
        .route("/benchmark/results", get(results))
        .route("/openapi.json", get(|| async { Json(ApiDoc::openapi()) }))
        .layer(DefaultBodyLimit::max(32 * 1024))
        .layer(middleware::from_fn_with_state(Arc::new(token), authorize))
        .with_state(app);
    Router::new()
        .nest("/api", api)
        .fallback_service(ServeDir::new("frontend/dist"))
        .layer(middleware::from_fn(local_only))
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_target(false)
        .with_max_level(tracing::Level::INFO)
        .init();
    std::fs::create_dir_all(".private")?;
    let dataset = PathBuf::from(
        env::var_os("PRIVACYGATE_DB")
            .unwrap_or_else(|| ".private/uchebnye-dannye/company.sqlite".into()),
    );
    let today = env::var("REFERENCE_DATE")
        .unwrap_or_else(|_| "2026-12-01".into())
        .parse()
        .context("Invalid REFERENCE_DATE")?;
    let (db, schema) = data::open(&dataset, today).await?;
    let gateway = Gateway::from_env()
        .await
        .map_err(|_| anyhow::anyhow!("Check provider configuration"))?;
    let provider_label = gateway.provider().to_owned();
    let app = Arc::new(App {
        gateway: RwLock::new(gateway),
        db,
        schema,
        today,
        dataset,
        history: data::history_db().await?,
        report: RwLock::new(None),
        scopes: tokio::sync::Mutex::new(Vec::new()),
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:8787").await?;
    let token = match env::var("PRIVACYGATE_TOKEN") {
        Ok(v) if !v.is_empty() => v,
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
    tracing::info!("PrivacyGate http://127.0.0.1:8787 · {}", provider_label);
    axum::serve(listener, routes(app, token.into())).await?;
    Ok(())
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
            .layer(middleware::from_fn(local_only));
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
