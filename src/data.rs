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
    source: &'static str,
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
            source: "company.sqlite · SQLite (read-only)",
            reference_date: reference_date.to_string(),
            as_of,
            schema_valid: true,
            tables,
        },
    ))
}

pub async fn history_db() -> Result<SqlitePool> {
    // Keep an operator's history only for the lifetime of the process.
    let db = SqlitePoolOptions::new()
        .max_connections(1)
        .idle_timeout(None)
        .max_lifetime(None)
        .connect("sqlite::memory:")
        .await?;
    sqlx::query("CREATE TABLE history(id TEXT PRIMARY KEY, result TEXT NOT NULL)")
        .execute(&db)
        .await?;
    Ok(db)
}
