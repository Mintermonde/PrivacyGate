use axum::{
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use uuid::Uuid;

// The one-use desktop ticket never contains the operator's API credential.
// A tab nonce and an HttpOnly cookie must both match on every desktop request.
pub struct Session {
    ticket: String,
    expires: Instant,
    spent: AtomicBool,
    active: AtomicBool,
    cookie: String,
    nonce: String,
    authorization: HeaderValue,
}

impl Session {
    pub fn new(token: &str) -> Self {
        let mut authorization =
            HeaderValue::from_str(&format!("Bearer {token}")).expect("validated token");
        authorization.set_sensitive(true);
        Self {
            ticket: Uuid::new_v4().to_string(),
            expires: Instant::now() + Duration::from_secs(90),
            spent: AtomicBool::new(false),
            active: AtomicBool::new(false),
            cookie: format!("pg_session={}", Uuid::new_v4()),
            nonce: Uuid::new_v4().to_string(),
            authorization,
        }
    }

    pub fn launch(&self) {
        let url = format!("http://127.0.0.1:8787/#launch={}", self.ticket);
        let opener = if cfg!(windows) {
            "explorer.exe"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        if std::process::Command::new(opener).arg(url).spawn().is_err() {
            tracing::warn!("Browser could not be opened. Manual sign-in is available.");
        }
    }

    fn accepts(&self, headers: &HeaderMap) -> bool {
        self.active.load(Ordering::Acquire)
            && local(headers)
            && value(headers, "x-privacygate-tab") == self.nonce
            && value(headers, "cookie")
                .split(';')
                .any(|pair| pair.trim() == self.cookie)
    }
}

fn value<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
}

fn local(headers: &HeaderMap) -> bool {
    value(headers, "host") == "127.0.0.1:8787"
        && value(headers, "sec-fetch-site") == "same-origin"
        && matches!(value(headers, "origin"), "" | "http://127.0.0.1:8787")
}

pub async fn open(State(session): State<Arc<Session>>, headers: HeaderMap) -> Response {
    if !local(&headers)
        || value(&headers, "x-privacygate-launch") != session.ticket
        || Instant::now() >= session.expires
        || session.spent.swap(true, Ordering::AcqRel)
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    session.active.store(true, Ordering::Release);
    (
        [(
            header::SET_COOKIE,
            format!("{}; HttpOnly; SameSite=Strict; Path=/", session.cookie),
        )],
        session.nonce.clone(),
    )
        .into_response()
}

pub async fn close(State(session): State<Arc<Session>>, headers: HeaderMap) -> Response {
    if !session.accepts(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    session.active.store(false, Ordering::Release);
    (
        StatusCode::NO_CONTENT,
        [(
            header::SET_COOKIE,
            "pg_session=; Max-Age=0; Path=/; HttpOnly; SameSite=Strict",
        )],
    )
        .into_response()
}

pub async fn authenticate(
    State(session): State<Arc<Session>>,
    mut req: Request,
    next: Next,
) -> Response {
    if req.uri().path().starts_with("/api/")
        && !req.headers().contains_key(header::AUTHORIZATION)
        && session.accepts(req.headers())
    {
        req.headers_mut()
            .insert(header::AUTHORIZATION, session.authorization.clone());
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn launch_once_and_revoke() {
        let session = Arc::new(Session::new("synthetic"));
        let mut headers = HeaderMap::new();
        headers.insert("host", "127.0.0.1:8787".parse().unwrap());
        headers.insert("x-privacygate-launch", session.ticket.parse().unwrap());
        assert_eq!(
            open(State(session.clone()), headers.clone()).await.status(),
            401
        );
        headers.insert("sec-fetch-site", "same-origin".parse().unwrap());
        assert_eq!(
            open(State(session.clone()), headers.clone()).await.status(),
            200
        );
        assert_eq!(
            open(State(session.clone()), headers.clone()).await.status(),
            401
        );
        headers.insert(header::COOKIE, session.cookie.parse().unwrap());
        assert!(!session.accepts(&headers));
        headers.insert("x-privacygate-tab", session.nonce.parse().unwrap());
        assert!(session.accepts(&headers));
        assert_eq!(
            close(State(session.clone()), headers.clone())
                .await
                .status(),
            204
        );
        assert!(!session.accepts(&headers));
    }

    #[tokio::test]
    async fn desktop_api_survives_reopen_and_deletes_only_one_chat() {
        use crate::{App, Gateway, GatewayConfig, data, routes};
        use axum::body::Body;
        use tower::ServiceExt;
        let dir = std::path::PathBuf::from(".private").join(Uuid::new_v4().to_string());
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("chats.sqlite3");
        let first = data::open_history(&file).await.unwrap();
        sqlx::query("UPDATE chats SET title='test',pinned=1,archived=1,source='test',id='one'")
            .execute(&first)
            .await
            .unwrap();
        sqlx::query("INSERT INTO chats(id) VALUES ('two')")
            .execute(&first)
            .await
            .unwrap();
        for i in 0..28 {
            sqlx::query("INSERT INTO history VALUES(?, '{}','one','test')")
                .bind(i.to_string())
                .execute(&first)
                .await
                .unwrap();
        }
        first.close().await;
        let db = data::open_history(&file).await.unwrap();
        #[cfg(windows)]
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM history WHERE result='{}'")
                .fetch_one(&db)
                .await
                .unwrap(),
            0
        );
        let title: Vec<u8> = sqlx::query_scalar(
            "SELECT title FROM chats WHERE id='one' AND pinned=1 AND archived=1 AND source='test'",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(data::reveal(title).unwrap(), "test");
        let gw = Gateway::from_config(GatewayConfig {
            provider_id: "mock".into(),
            base_url: None,
            model: None,
            api_key: None,
            timeout_secs: 5,
            retries: 0,
            min_group: 5,
            temperature_zero: true,
            custom_admin_approved: false,
        })
        .await
        .unwrap();
        let app = Arc::new(App {
            gateway: tokio::sync::RwLock::new(gw),
            saved: Default::default(),
            store: crate::profiles::Store(dir.join("providers.dpapi")),
            restore_failed: false,
            databases: Default::default(),
            history: db.clone(),
            today: chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            dataset: Default::default(),
            report: Default::default(),
            scopes: Default::default(),
        });
        let session = Arc::new(Session::new("synthetic"));
        let api = routes(app, "synthetic".into(), session.clone());
        let request = |path: &str, method: &str| {
            Request::builder()
                .uri(path)
                .method(method)
                .header("host", "127.0.0.1:8787")
                .header("sec-fetch-site", "same-origin")
                .header("x-chat-id", "one")
                .header(header::COOKIE, session.cookie.clone())
                .header("x-privacygate-tab", session.nonce.clone())
                .header("x-privacygate-launch", session.ticket.clone())
                .body(Body::empty())
                .unwrap()
        };
        assert_eq!(
            api.clone()
                .oneshot(request("/api/chats", "GET"))
                .await
                .unwrap()
                .status(),
            401
        );
        assert_eq!(
            api.clone()
                .oneshot(request("/desktop/open", "POST"))
                .await
                .unwrap()
                .status(),
            200
        );
        let reply = api
            .clone()
            .oneshot(request("/api/chat/history", "GET"))
            .await
            .unwrap();
        assert_eq!(reply.status(), 200);
        let bytes = axum::body::to_bytes(reply.into_body(), 8192).await.unwrap();
        let messages: Vec<serde_json::Value> = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(messages.len(), 28);
        assert_eq!(
            api.oneshot(request("/api/chats/one", "DELETE"))
                .await
                .unwrap()
                .status(),
            204
        );
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM history")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(count, 0);
        let keep: String = sqlx::query_scalar("SELECT id FROM chats")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(keep, "two");
        db.close().await;
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
