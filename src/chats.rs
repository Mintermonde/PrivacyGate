use crate::{Api, INTERNAL, Shared, data};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use std::{collections::BTreeMap, path::Path as FilePath};
use tokio::sync::OnceCell;
use utoipa::ToSchema;
use uuid::Uuid;

pub struct Database {
    pub name: String,
    pub id: String,
    path: std::path::PathBuf,
    loaded: OnceCell<Connection>,
}
pub struct Connection {
    pub pool: SqlitePool,
    pub schema: data::Schema,
}
pub type Catalog = BTreeMap<String, Database>;

impl Database {
    pub async fn connect(&self, today: chrono::NaiveDate) -> anyhow::Result<&Connection> {
        self.loaded
            .get_or_try_init(|| async {
                let (pool, schema) = data::open(&self.path, today).await?;
                Ok(Connection { pool, schema })
            })
            .await
    }

    pub async fn available(&self) -> bool {
        match self.loaded.get() {
            Some(db) => sqlx::query("SELECT 1").execute(&db.pool).await.is_ok(),
            None => self.path.is_file(),
        }
    }
}

pub async fn connection<'a>(app: &'a crate::App, key: &str) -> Result<&'a Connection, StatusCode> {
    app.databases
        .values()
        .find(|db| db.id == key)
        .or_else(|| {
            if key == "default" {
                app.databases.get("default")
            } else {
                None
            }
        })
        .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?
        .connect(app.today)
        .await
        .map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)
}

// Only the operator's configured file and regular files in this directory
// are eligible. The browser never supplies a filesystem path.
pub fn catalog(default: &FilePath) -> anyhow::Result<Catalog> {
    let dir = FilePath::new(".private/databases");
    std::fs::create_dir_all(dir)?;
    let mut files = vec![("default".to_owned(), default.to_owned())];
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_file()
            && matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("sqlite" | "db" | "sqlite3")
            )
            && path.canonicalize().ok() != default.canonicalize().ok()
        {
            files.push((Uuid::new_v4().to_string(), path));
        }
    }
    let mut catalog = Catalog::new();
    for (id, path) in files {
        if !path.is_file() {
            continue;
        }
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        // A path fingerprint keeps a binding stable, including when the configured
        // default changes. Never send absolute paths to the browser.
        let fingerprint = format!(
            "{:x}",
            Sha256::digest(path.canonicalize()?.as_os_str().as_encoded_bytes())
        );
        catalog.insert(
            id,
            Database {
                name,
                id: fingerprint,
                path,
                loaded: OnceCell::new(),
            },
        );
    }
    Ok(catalog)
}

#[derive(Serialize, ToSchema)]
pub struct Chat {
    id: String,
    title: String,
    pinned: bool,
    archived: bool,
    source: Option<String>,
    created: String,
}

impl sqlx::FromRow<'_, sqlx::sqlite::SqliteRow> for Chat {
    fn from_row(row: &sqlx::sqlite::SqliteRow) -> Result<Self, sqlx::Error> {
        use sqlx::Row;
        Ok(Self {
            id: row.try_get("id")?,
            title: data::reveal(row.try_get("title")?)
                .map_err(|e| sqlx::Error::Decode(e.into()))?,
            pinned: row.try_get("pinned")?,
            archived: row.try_get("archived")?,
            source: row.try_get("source")?,
            created: row.try_get("created")?,
        })
    }
}

#[utoipa::path(get,path="/api/chats",responses((status=200,body=[Chat])))]
pub async fn list(State(app): State<Shared>) -> Api<Vec<Chat>> {
    sqlx::query_as("SELECT id,title,pinned,archived,source,created FROM chats ORDER BY pinned DESC, updated DESC, rowid DESC")
        .fetch_all(&app.history).await.map(Json).map_err(|_| INTERNAL)
}

#[utoipa::path(post,path="/api/chats",responses((status=200,body=Chat)))]
pub async fn create(State(app): State<Shared>) -> Api<Chat> {
    sqlx::query_as(
        "INSERT INTO chats(id) VALUES (?) RETURNING id,title,pinned,archived,source,created",
    )
    .bind(Uuid::new_v4().to_string())
    .fetch_one(&app.history)
    .await
    .map(Json)
    .map_err(|_| INTERNAL)
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Source(Option<String>),
    Pinned(bool),
    Archived(bool),
    Title(String),
}

#[utoipa::path(patch,path="/api/chats/{id}",params(("id"=String,Path)),request_body=Change,responses((status=200,body=Chat)))]
pub async fn update(
    State(app): State<Shared>,
    Path(id): Path<String>,
    Json(change): Json<Change>,
) -> Api<Chat> {
    let query = match change {
        Change::Source(source) => {
            if let Some(key) = &source {
                if key == "default" { return Err(StatusCode::UNPROCESSABLE_ENTITY); }
                connection(&app, key).await?;
            }
            sqlx::query_as(
                "UPDATE chats SET source=? WHERE id=? RETURNING id,title,pinned,archived,source,created",
            )
            .bind(source)
        }
        Change::Archived(value) => sqlx::query_as(
            "UPDATE chats SET archived=? WHERE id=? RETURNING id,title,pinned,archived,source,created",
        ).bind(value),
        Change::Pinned(pin) => sqlx::query_as(
            "UPDATE chats SET pinned=? WHERE id=? RETURNING id,title,pinned,archived,source,created",
        )
        .bind(pin),
        Change::Title(title) => {
            if title.trim().is_empty() || title.chars().count() > 80 {
                return Err(StatusCode::BAD_REQUEST);
            }
            sqlx::query_as(
                "UPDATE chats SET title=? WHERE id=? RETURNING id,title,pinned,archived,source,created",
            )
            .bind(data::seal(title.trim()).map_err(|_|INTERNAL)?)
        }
    };
    query
        .bind(id)
        .fetch_optional(&app.history)
        .await
        .map_err(|_| INTERNAL)?
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
}

#[utoipa::path(delete,path="/api/chats/{id}",params(("id"=String,Path)),responses((status=204)))]
pub async fn remove(
    State(app): State<Shared>,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    let mut tx = app.history.begin().await.map_err(|_| INTERNAL)?;
    let removed = sqlx::query("DELETE FROM chats WHERE id=?")
        .bind(&id)
        .execute(&mut *tx)
        .await
        .map_err(|_| INTERNAL)?;
    if removed.rows_affected() == 0 {
        return Err(StatusCode::NOT_FOUND);
    }
    sqlx::query("DELETE FROM history WHERE chat=?")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|_| INTERNAL)?;
    tx.commit().await.map_err(|_| INTERNAL)?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn chat_id(headers: &HeaderMap) -> Result<Option<&str>, StatusCode> {
    headers
        .get("x-chat-id")
        .map(|v| v.to_str().map_err(|_| StatusCode::BAD_REQUEST))
        .transpose()
}

pub async fn binding(
    db: &SqlitePool,
    headers: &HeaderMap,
    for_query: bool,
) -> Result<(String, String), StatusCode> {
    let Some(chat) = chat_id(headers)? else {
        // Original v1 clients (including the independent acceptance runner).
        if headers.contains_key("x-database-id") || headers.contains_key("x-privacygate-tab") {
            return Err(StatusCode::BAD_REQUEST);
        }
        return Ok(("legacy".into(), "default".into()));
    };
    let (source, archived): (Option<String>, bool) =
        sqlx::query_as("SELECT source,archived FROM chats WHERE id=?")
            .bind(chat)
            .fetch_optional(db)
            .await
            .map_err(|_| INTERNAL)?
            .ok_or(StatusCode::NOT_FOUND)?;
    let source = source.ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
    if (for_query && archived)
        || headers.get("x-database-id").and_then(|v| v.to_str().ok()) != Some(&source)
    {
        return Err(StatusCode::CONFLICT);
    }
    Ok((chat.into(), source))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn database_binding_is_per_chat_and_rejects_stale_requests() {
        let db = data::open_history(FilePath::new(":memory:")).await.unwrap();
        sqlx::query("INSERT INTO chats(id,source) VALUES('a','first'),('b',NULL),('c','second')")
            .execute(&db)
            .await
            .unwrap();
        let mut h = HeaderMap::new();
        h.insert("x-database-id", "first".parse().unwrap());
        for (chat, expected) in [
            ("a", Ok(("a".into(), "first".into()))),
            ("b", Err(StatusCode::UNPROCESSABLE_ENTITY)),
            ("c", Err(StatusCode::CONFLICT)),
            ("d", Err(StatusCode::NOT_FOUND)),
        ] {
            h.insert("x-chat-id", chat.parse().unwrap());
            assert_eq!(binding(&db, &h, true).await, expected);
        }
        sqlx::query("UPDATE chats SET archived=1 WHERE id='a'")
            .execute(&db)
            .await
            .unwrap();
        h.insert("x-chat-id", "a".parse().unwrap());
        assert_eq!(binding(&db, &h, true).await, Err(StatusCode::CONFLICT));
        assert!(binding(&db, &h, false).await.is_ok());
        let mut tab = HeaderMap::new();
        tab.insert("x-privacygate-tab", "test".parse().unwrap());
        assert_eq!(binding(&db, &tab, true).await, Err(StatusCode::BAD_REQUEST));
    }
}
