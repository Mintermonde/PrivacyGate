use anyhow::{Context, Result, ensure};
use serde::Serialize;
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
};
use std::path::Path;
use utoipa::ToSchema;

const TABLES: &[(&str, &str)] = &[
    ("Catalog_Организации", "Ref_Key Description ИНН"),
    ("Catalog_Склады", "Ref_Key Description"),
    (
        "Catalog_Номенклатура",
        "Ref_Key Code Description Группа ЕдиницаИзмерения ЦенаЗакупки ЦенаПродажи DeletionMark",
    ),
    (
        "Catalog_Контрагенты",
        "Ref_Key Code Description ТипКонтрагента ИНН Телефон ЭлектроннаяПочта Адрес ДатаРождения КонтактноеЛицо КаналПродаж ОсновнойМенеджер_Key DeletionMark Комментарий",
    ),
    (
        "Catalog_ФизическиеЛица",
        "Ref_Key Description ДатаРождения ИНН СНИЛС ПаспортныеДанные АдресРегистрации Телефон",
    ),
    (
        "Catalog_Сотрудники",
        "Ref_Key Code ФизическоеЛицо_Key Description Должность Оклад Организация_Key",
    ),
    (
        "Document_ЗаказКлиента",
        "Ref_Key Number Date Posted DeletionMark Организация_Key Контрагент_Key Менеджер_Key Статус СуммаДокумента АдресДоставки Комментарий",
    ),
    (
        "Document_ЗаказКлиента_Товары",
        "Ref_Key LineNumber Номенклатура_Key Склад_Key Количество Цена СкидкаПроцент Сумма",
    ),
    (
        "Document_РеализацияТоваровУслуг",
        "Ref_Key Number Date Posted DeletionMark ЗаказКлиента_Key Организация_Key Контрагент_Key СуммаДокумента",
    ),
    (
        "Document_ПоступлениеДенежныхСредств",
        "Ref_Key Number Date Posted Организация_Key Контрагент_Key ЗаказКлиента_Key СуммаДокумента НазначениеПлатежа",
    ),
    (
        "Document_ПоступлениеТоваровУслуг",
        "Ref_Key Number Date Posted Организация_Key Контрагент_Key СуммаДокумента",
    ),
    (
        "Document_ПоступлениеТоваровУслуг_Товары",
        "Ref_Key LineNumber Номенклатура_Key Количество Цена Сумма",
    ),
    (
        "Document_НачислениеЗарплаты",
        "Период Организация_Key Сотрудник_Key Начислено НДФЛ КВыплате",
    ),
    (
        "AccumulationRegister_ТоварыНаСкладах",
        "Period Recorder RecordType Номенклатура_Key Склад_Key Количество",
    ),
    (
        "InformationRegister_Сообщения",
        "Номер Дата Канал Направление Контрагент_Key ЗаказКлиента_Key Текст",
    ),
];

#[derive(Serialize, ToSchema)]
pub struct Table {
    name: &'static str,
    count: i64,
}

#[derive(Serialize, ToSchema)]
pub struct Schema {
    connected: bool,
    source: String,
    reference_date: String,
    as_of: String,
    schema_valid: bool,
    tables: Vec<Table>,
}

pub async fn open(file: &Path, reference_date: chrono::NaiveDate) -> Result<(SqlitePool, Schema)> {
    let options = SqliteConnectOptions::new()
        .filename(file)
        .read_only(true)
        .create_if_missing(false)
        .pragma("query_only", "ON")
        .pragma("trusted_schema", "OFF");
    let db = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await
        .context("Cannot open read-only dataset")?;
    let mut tables = Vec::new();
    for &(name, columns) in TABLES {
        let fields: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info(?)")
            .bind(name)
            .fetch_all(&db)
            .await?;
        ensure!(
            columns
                .split_whitespace()
                .all(|c| fields.iter().any(|f| f == c)),
            "Schema mismatch: {name}"
        );
        let count = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM \"{name}\""))
            .fetch_one(&db)
            .await?;
        tables.push(Table { name, count });
    }
    let as_of = reference_date
        .pred_opt()
        .context("Invalid reference date")?
        .to_string();
    Ok((
        db,
        Schema {
            connected: true,
            source: format!(
                "{} · SQLite (только чтение)",
                file.file_name().unwrap_or_default().to_string_lossy()
            ),
            reference_date: reference_date.to_string(),
            as_of,
            schema_valid: true,
            tables,
        },
    ))
}

pub async fn history_db() -> Result<SqlitePool> {
    open_history(Path::new(".private/chats.sqlite3")).await
}

// Keep ciphertext as BLOB so old TEXT records can be migrated transactionally.
pub fn seal(value: &str) -> Result<Vec<u8>> {
    #[cfg(windows)]
    return windows_dpapi::encrypt_data(
        value.as_bytes(),
        windows_dpapi::Scope::User,
        Some(b"PrivacyGate/history/v1"),
    );
    #[cfg(not(windows))]
    Ok(value.as_bytes().to_vec())
}

pub fn reveal(bytes: Vec<u8>) -> Result<String> {
    if bytes.is_empty() {
        return Ok(String::new());
    }
    #[cfg(windows)]
    let bytes = windows_dpapi::decrypt_data(
        &bytes,
        windows_dpapi::Scope::User,
        Some(b"PrivacyGate/history/v1"),
    )?;
    Ok(String::from_utf8(bytes)?)
}

pub async fn open_history(file: &Path) -> Result<SqlitePool> {
    let db = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(file)
                .create_if_missing(true)
                .pragma("secure_delete", "ON")
                .pragma("trusted_schema", "OFF"),
        )
        .await?;
    let mut tx = db.begin().await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS chats(
        id TEXT PRIMARY KEY, title TEXT NOT NULL DEFAULT '', pinned INTEGER DEFAULT 0,
        archived INTEGER NOT NULL DEFAULT 0, source TEXT,
        created TEXT DEFAULT CURRENT_TIMESTAMP, updated INTEGER DEFAULT 0)",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS history(
        id TEXT PRIMARY KEY, result TEXT NOT NULL, chat TEXT NOT NULL, source TEXT NOT NULL)",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS chat_history ON history(chat)")
        .execute(&mut *tx)
        .await?;
    #[cfg(windows)]
    for (table, column) in [("history", "result"), ("chats", "title")] {
        let select = format!(
            "SELECT id,{column} FROM {table} WHERE typeof({column})='text' AND {column}<>'' LIMIT 64"
        );
        let update = format!("UPDATE {table} SET {column}=? WHERE id=?");
        loop {
            let rows: Vec<(String, String)> = sqlx::query_as(&select).fetch_all(&mut *tx).await?;
            if rows.is_empty() {
                break;
            }
            for (id, value) in rows {
                sqlx::query(&update)
                    .bind(seal(&value)?)
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
            }
        }
    }
    sqlx::query("INSERT INTO chats(id) SELECT ? WHERE NOT EXISTS (SELECT 1 FROM chats)")
        .bind(uuid::Uuid::new_v4().to_string())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(db)
}
