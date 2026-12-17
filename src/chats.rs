use crate::{Api, INTERNAL, Shared, data};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use std::{collections::BTreeMap, path::Path as FilePath, sync::Arc};
use tokio::sync::OnceCell;
use utoipa::ToSchema;
use uuid::Uuid;

pub struct Database {
    pub id: String,
    name: std::sync::RwLock<String>,
    path: std::path::PathBuf,
    pub managed: bool,
    loaded: OnceCell<Arc<Connection>>,
}
pub struct Connection {
    pub pool: SqlitePool,
    pub schema: data::Schema,
}
pub type Catalog = BTreeMap<String, Arc<Database>>;

impl Database {
    fn new(path: &FilePath, managed: bool) -> anyhow::Result<Self> {
        anyhow::ensure!(path.is_file());
        Ok(Self {
            name: std::sync::RwLock::new(
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            ),
            id: format!(
                "{:x}",
                Sha256::digest(path.canonicalize()?.as_os_str().as_encoded_bytes())
            ),
            path: path.to_owned(),
            managed,
            loaded: OnceCell::new(),
        })
    }

    fn unavailable(id: String, path: std::path::PathBuf) -> Self {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        Self {
            id,
            name: std::sync::RwLock::new(name),
            path,
            managed: true,
            loaded: OnceCell::new(),
        }
    }

    pub fn display_name(&self) -> String {
        self.name
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|e| e.into_inner().clone())
    }

    pub fn set_display_name(&self, next: String) {
        if let Ok(mut g) = self.name.write() {
            *g = next;
        }
    }

    pub fn present(&self) -> bool {
        self.path.is_file()
    }

    pub async fn connect(&self, today: chrono::NaiveDate) -> anyhow::Result<Arc<Connection>> {
        anyhow::ensure!(self.present());
        self.loaded
            .get_or_try_init(|| async {
                let (pool, schema) = data::open(&self.path, today).await?;
                Ok(Arc::new(Connection { pool, schema }))
            })
            .await
            .cloned()
    }

    pub async fn available(&self) -> bool {
        match self.loaded.get() {
            Some(db) => sqlx::query("SELECT 1").execute(&db.pool).await.is_ok(),
            None => self.path.is_file(),
        }
    }
}

pub async fn connection(app: &crate::App, key: &str) -> Result<Arc<Connection>, StatusCode> {
    let catalog = app.databases.read().await;
    let db = catalog
        .values()
        .find(|db| db.id == key)
        .or_else(|| {
            if key == "default" {
                catalog.get("default")
            } else {
                None
            }
        })
        .cloned()
        .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
    drop(catalog);
    db.connect(app.today)
        .await
        .map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)
}

fn supported(path: &FilePath) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ["db", "sqlite", "sqlite3"]
                .iter()
                .any(|allowed| ext.eq_ignore_ascii_case(allowed))
        })
}

// Only the native picker supplies a path. Binding still requires the authenticated chat API.
#[cfg(feature = "native")]
pub async fn register(app: &crate::App, path: &FilePath) -> anyhow::Result<String> {
    anyhow::ensure!(path.is_absolute() && supported(path));
    let db = Database::new(path, true)?;
    db.connect(app.today).await?;
    let id = db.id.clone();
    sqlx::query("INSERT OR REPLACE INTO selected_databases(id,path) VALUES (?,?)")
        .bind(&id)
        .bind(data::seal(
            path.to_str()
                .ok_or_else(|| anyhow::anyhow!("Invalid path"))?,
        )?)
        .execute(&app.history)
        .await?;
    app.databases.write().await.insert(id.clone(), Arc::new(db));
    Ok(id)
}

pub async fn catalog(default: &FilePath, history: &SqlitePool) -> anyhow::Result<Catalog> {
    let dir = FilePath::new(".private/databases");
    let mut catalog = Catalog::new();
    if default.is_file() {
        catalog.insert("default".into(), Arc::new(Database::new(default, false)?));
    }
    if dir.is_dir() {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_file()
                && supported(&path)
                && path.canonicalize().ok() != default.canonicalize().ok()
            {
                let db = Database::new(&path, false)?;
                catalog.insert(db.id.clone(), Arc::new(db));
            }
        }
    }
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS selected_databases(id TEXT PRIMARY KEY,path BLOB NOT NULL)",
    )
    .execute(history)
    .await?;
    sqlx::query("CREATE TABLE IF NOT EXISTS source_names(id TEXT PRIMARY KEY,name BLOB NOT NULL)")
        .execute(history)
        .await?;
    for (id, encrypted) in
        sqlx::query_as::<_, (String, Vec<u8>)>("SELECT id,path FROM selected_databases")
            .fetch_all(history)
            .await?
    {
        if let Ok(path) = data::reveal(encrypted)
            && supported(FilePath::new(&path))
        {
            let file_path = FilePath::new(&path);
            if let Ok(db) = Database::new(file_path, true) {
                if db.id == id {
                    catalog.insert(id, Arc::new(db));
                }
            } else {
                catalog.insert(
                    id.clone(),
                    Arc::new(Database::unavailable(id, file_path.to_path_buf())),
                );
            }
        }
    }
    for (id, encrypted) in
        sqlx::query_as::<_, (String, Vec<u8>)>("SELECT id,name FROM source_names")
            .fetch_all(history)
            .await?
    {
        if let Ok(name) = data::reveal(encrypted)
            && let Some(db) = catalog.values().find(|db| db.id == id)
        {
            db.set_display_name(name);
        }
    }
    Ok(catalog)
}

#[derive(Serialize, ToSchema)]
pub struct DataSourceInfo {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
    pub read_only: bool,
    pub available: bool,
    pub schema_valid: Option<bool>,
    pub managed: bool,
}

#[derive(Serialize, ToSchema)]
pub struct SourceCheckResult {
    pub ok: bool,
    pub available: bool,
    pub schema_valid: bool,
    pub message: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RenameSource {
    pub name: String,
}

fn info(db: &Database) -> DataSourceInfo {
    DataSourceInfo {
        id: db.id.clone(),
        name: db.display_name(),
        kind: "sqlite",
        read_only: true,
        available: db.present(),
        schema_valid: db.loaded.get().map(|_| true),
        managed: db.managed,
    }
}

pub async fn list_sources(State(app): State<Shared>) -> Json<Vec<DataSourceInfo>> {
    let catalog = app.databases.read().await;
    Json(catalog.values().map(|db| info(db)).collect())
}

pub async fn check_source(
    State(app): State<Shared>,
    Path(id): Path<String>,
) -> Api<SourceCheckResult> {
    let db = {
        let catalog = app.databases.read().await;
        catalog
            .values()
            .find(|db| db.id == id)
            .cloned()
            .ok_or(StatusCode::NOT_FOUND)?
    };
    if !db.present() {
        return Ok(Json(SourceCheckResult {
            ok: false,
            available: false,
            schema_valid: false,
            message: "Файл базы данных недоступен или перемещён.".into(),
        }));
    }
    match db.connect(app.today).await {
        Ok(_) => Ok(Json(SourceCheckResult {
            ok: true,
            available: true,
            schema_valid: true,
            message: "Подключение в режиме чтения и схема проверены.".into(),
        })),
        Err(_) => Ok(Json(SourceCheckResult {
            ok: false,
            available: true,
            schema_valid: false,
            message: "Повреждённый файл SQLite или несовместимая схема.".into(),
        })),
    }
}

pub async fn rename_source(
    State(app): State<Shared>,
    Path(id): Path<String>,
    Json(input): Json<RenameSource>,
) -> Api<DataSourceInfo> {
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let db = {
        let catalog = app.databases.read().await;
        catalog
            .values()
            .find(|db| db.id == id)
            .cloned()
            .ok_or(StatusCode::NOT_FOUND)?
    };
    sqlx::query("INSERT OR REPLACE INTO source_names(id,name) VALUES (?,?)")
        .bind(&id)
        .bind(data::seal(name).map_err(|_| INTERNAL)?)
        .execute(&app.history)
        .await
        .map_err(|_| INTERNAL)?;
    db.set_display_name(name.to_owned());
    Ok(Json(info(&db)))
}

pub async fn remove_source(
    State(app): State<Shared>,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    let mut contexts = app.dialogues.lock().await;
    let removed = {
        let mut catalog = app.databases.write().await;
        let before = catalog.len();
        catalog.retain(|_, db| db.id != id);
        catalog.len() < before
    };
    if !removed {
        return Err(StatusCode::NOT_FOUND);
    }
    contexts.retain(|_, (key, _)| *key != id);
    sqlx::query("DELETE FROM selected_databases WHERE id=?")
        .bind(&id)
        .execute(&app.history)
        .await
        .map_err(|_| INTERNAL)?;
    sqlx::query("DELETE FROM source_names WHERE id=?")
        .bind(&id)
        .execute(&app.history)
        .await
        .map_err(|_| INTERNAL)?;
    Ok(StatusCode::NO_CONTENT)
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
    let mut contexts = app.dialogues.lock().await;
    let query = match change {
        Change::Source(source) => {
            contexts.remove(&id);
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
    let mut contexts = app.dialogues.lock().await;
    contexts.remove(&id);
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

    async fn create_synthetic_db(path: &FilePath) {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(path)
                    .create_if_missing(true),
            )
            .await
            .unwrap();
        for ddl in [
            "CREATE TABLE Catalog_Организации(Ref_Key TEXT,Description TEXT,ИНН TEXT)",
            "CREATE TABLE Catalog_Склады(Ref_Key TEXT,Description TEXT)",
            "CREATE TABLE Catalog_Номенклатура(Ref_Key TEXT,Code TEXT,Description TEXT,Группа TEXT,ЕдиницаИзмерения TEXT,ЦенаЗакупки TEXT,ЦенаПродажи TEXT,DeletionMark INTEGER)",
            "CREATE TABLE Catalog_Контрагенты(Ref_Key TEXT,Code TEXT,Description TEXT,ТипКонтрагента TEXT,ИНН TEXT,Телефон TEXT,ЭлектроннаяПочта TEXT,Адрес TEXT,ДатаРождения TEXT,КонтактноеЛицо TEXT,КаналПродаж TEXT,ОсновнойМенеджер_Key TEXT,DeletionMark INTEGER,Комментарий TEXT)",
            "CREATE TABLE Catalog_ФизическиеЛица(Ref_Key TEXT,Description TEXT,ДатаРождения TEXT,ИНН TEXT,СНИЛС TEXT,ПаспортныеДанные TEXT,АдресРегистрации TEXT,Телефон TEXT)",
            "CREATE TABLE Catalog_Сотрудники(Ref_Key TEXT,Code TEXT,ФизическоеЛицо_Key TEXT,Description TEXT,Должность TEXT,Оклад TEXT,Организация_Key TEXT)",
            "CREATE TABLE Document_ЗаказКлиента(Ref_Key TEXT,Number TEXT,Date TEXT,Posted INTEGER,DeletionMark INTEGER,Организация_Key TEXT,Контрагент_Key TEXT,Менеджер_Key TEXT,Статус TEXT,СуммаДокумента TEXT,АдресДоставки TEXT,Комментарий TEXT)",
            "CREATE TABLE Document_ЗаказКлиента_Товары(Ref_Key TEXT,LineNumber INTEGER,Номенклатура_Key TEXT,Склад_Key TEXT,Количество TEXT,Цена TEXT,СкидкаПроцент TEXT,Сумма TEXT)",
            "CREATE TABLE Document_РеализацияТоваровУслуг(Ref_Key TEXT,Number TEXT,Date TEXT,Posted INTEGER,DeletionMark INTEGER,ЗаказКлиента_Key TEXT,Организация_Key TEXT,Контрагент_Key TEXT,СуммаДокумента TEXT)",
            "CREATE TABLE Document_ПоступлениеДенежныхСредств(Ref_Key TEXT,Number TEXT,Date TEXT,Posted INTEGER,Организация_Key TEXT,Контрагент_Key TEXT,ЗаказКлиента_Key TEXT,СуммаДокумента TEXT,НазначениеПлатежа TEXT)",
            "CREATE TABLE Document_ПоступлениеТоваровУслуг(Ref_Key TEXT,Number TEXT,Date TEXT,Posted INTEGER,Организация_Key TEXT,Контрагент_Key TEXT,СуммаДокумента TEXT)",
            "CREATE TABLE Document_ПоступлениеТоваровУслуг_Товары(Ref_Key TEXT,LineNumber INTEGER,Номенклатура_Key TEXT,Количество TEXT,Цена TEXT,Сумма TEXT)",
            "CREATE TABLE Document_НачислениеЗарплаты(Период TEXT,Организация_Key TEXT,Сотрудник_Key TEXT,Начислено TEXT,НДФЛ TEXT,КВыплате TEXT)",
            "CREATE TABLE AccumulationRegister_ТоварыНаСкладах(Period TEXT,Recorder TEXT,RecordType TEXT,Номенклатура_Key TEXT,Склад_Key TEXT,Количество TEXT)",
            "CREATE TABLE InformationRegister_Сообщения(Номер TEXT,Дата TEXT,Канал TEXT,Направление TEXT,Контрагент_Key TEXT,ЗаказКлиента_Key TEXT,Текст TEXT)",
        ] {
            sqlx::query(ddl).execute(&pool).await.unwrap();
        }
        pool.close().await;
    }

    #[tokio::test]
    async fn data_source_lifecycle_persists_validates_and_isolates_without_leaks() {
        let dir = std::env::temp_dir().join(format!("pg-sources-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let valid_path = dir.join("synthetic_corp.sqlite");
        let bad_path = dir.join("incompatible.sqlite");
        create_synthetic_db(&valid_path).await;
        std::fs::write(&bad_path, b"not a sqlite database").unwrap();

        let history = data::open_history(FilePath::new(":memory:")).await.unwrap();
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let initial = catalog(FilePath::new("nonexistent.sqlite"), &history)
            .await
            .unwrap();
        assert!(initial.is_empty());

        // Incompatible / corrupted file must be rejected before registration.
        let bad_db = Database::new(&bad_path, true).unwrap();
        assert!(bad_db.connect(today).await.is_err());

        // Valid external SQLite registers, seals path, and connects read-only.
        let good_db = Database::new(&valid_path, true).unwrap();
        good_db.connect(today).await.unwrap();
        let id = good_db.id.clone();
        sqlx::query("INSERT OR REPLACE INTO selected_databases(id,path) VALUES (?,?)")
            .bind(&id)
            .bind(data::seal(valid_path.to_str().unwrap()).unwrap())
            .execute(&history)
            .await
            .unwrap();
        sqlx::query("INSERT OR REPLACE INTO source_names(id,name) VALUES (?,?)")
            .bind(&id)
            .bind(data::seal("Синтетическая база").unwrap())
            .execute(&history)
            .await
            .unwrap();

        // Info projection must never expose the filesystem path.
        let json_info = serde_json::to_string(&info(&good_db)).unwrap();
        assert!(!json_info.contains(&dir.to_string_lossy().to_string()));
        assert!(!json_info.contains("path"));

        // Simulated restart restores registered source and custom name.
        let restored = catalog(FilePath::new("nonexistent.sqlite"), &history)
            .await
            .unwrap();
        let restored_db = restored.values().find(|d| d.id == id).unwrap();
        assert_eq!(restored_db.display_name(), "Синтетическая база");
        assert!(restored_db.present());

        // Bind chat to this source; verify removing source keeps chat binding & original file.
        sqlx::query("UPDATE chats SET source=?")
            .bind(&id)
            .execute(&history)
            .await
            .unwrap();
        sqlx::query("DELETE FROM selected_databases WHERE id=?")
            .bind(&id)
            .execute(&history)
            .await
            .unwrap();
        assert!(
            valid_path.is_file(),
            "removing registration must not delete file"
        );
        let bound: Option<String> = sqlx::query_scalar("SELECT source FROM chats LIMIT 1")
            .fetch_one(&history)
            .await
            .unwrap();
        assert_eq!(bound.as_deref(), Some(id.as_str()));

        // Moved/missing file after restart stays listed as unavailable and cannot connect.
        good_db.connect(today).await.unwrap().pool.close().await;
        drop(good_db);
        sqlx::query("INSERT OR REPLACE INTO selected_databases(id,path) VALUES (?,?)")
            .bind(&id)
            .bind(data::seal(valid_path.to_str().unwrap()).unwrap())
            .execute(&history)
            .await
            .unwrap();
        std::fs::remove_file(&valid_path).unwrap();
        let after_move = catalog(FilePath::new("nonexistent.sqlite"), &history)
            .await
            .unwrap();
        let moved_db = after_move.values().find(|d| d.id == id).unwrap();
        assert!(!moved_db.present());
        assert!(moved_db.connect(today).await.is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
