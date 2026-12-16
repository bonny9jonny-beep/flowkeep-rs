use anyhow::Result;
use sqlx::{sqlite::SqlitePoolOptions, Pool, Sqlite};

use crate::error::AppError;

pub type Db = Pool<Sqlite>;

pub async fn connect(url: &str) -> Result<Db> {
    let pool = SqlitePoolOptions::new()
        .max_connections(8)
        .connect(url)
        .await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

pub async fn ensure_user(db: &Db, user_id: i64) -> Result<(), AppError> {
    sqlx::query("INSERT OR IGNORE INTO users (user_id) VALUES (?)")
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn set_encrypted_key(db: &Db, user_id: i64, blob: &[u8]) -> Result<(), AppError> {
    sqlx::query("UPDATE users SET encrypted_key = ?, updated_at = datetime('now') WHERE user_id = ?")
        .bind(blob)
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn get_encrypted_key(db: &Db, user_id: i64) -> Result<Option<Vec<u8>>, AppError> {
    let row: Option<(Option<Vec<u8>>,)> =
        sqlx::query_as("SELECT encrypted_key FROM users WHERE user_id = ?")
            .bind(user_id)
            .fetch_optional(db)
            .await?;
    Ok(row.and_then(|(k,)| k))
}

pub async fn delete_key(db: &Db, user_id: i64) -> Result<(), AppError> {
    sqlx::query("UPDATE users SET encrypted_key = NULL, updated_at = datetime('now') WHERE user_id = ?")
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(())
}

#[derive(Clone, Copy)]
pub enum Flag {
    AnalysisMode,
    Autoreply,
}

pub async fn set_flag(db: &Db, user_id: i64, column: Flag, value: bool) -> Result<(), AppError> {
    // Имя колонки берётся из закрытого enum, а не из пользовательского ввода.
    let sql = match column {
        Flag::AnalysisMode => "UPDATE users SET analysis_mode = ? WHERE user_id = ?",
        Flag::Autoreply => "UPDATE users SET autoreply = ? WHERE user_id = ?",
    };
    sqlx::query(sql)
        .bind(value as i64)
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
pub struct UserFlags {
    pub analysis_mode: i64,
    pub autoreply: i64,
}

pub async fn get_flags(db: &Db, user_id: i64) -> Result<Option<UserFlags>, AppError> {
    let row = sqlx::query_as::<_, UserFlags>(
        "SELECT analysis_mode, autoreply FROM users WHERE user_id = ?",
    )
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    Ok(row)
}

pub async fn upsert_business_connection(
    db: &Db,
    bc_id: &str,
    user_id: i64,
    owner_chat_id: i64,
    is_enabled: bool,
    can_reply: bool,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO business_connections
            (business_connection_id, user_id, owner_chat_id, is_enabled, can_reply)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(business_connection_id) DO UPDATE SET
            is_enabled = excluded.is_enabled,
            can_reply  = excluded.can_reply,
            updated_at = datetime('now')",
    )
    .bind(bc_id)
    .bind(user_id)
    .bind(owner_chat_id)
    .bind(is_enabled as i64)
    .bind(can_reply as i64)
    .execute(db)
    .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
pub struct BusinessConnectionRow {
    pub business_connection_id: String,
    pub user_id: i64,
    pub owner_chat_id: i64,
    pub is_enabled: i64,
    pub can_reply: i64,
}

pub async fn get_business_connection(
    db: &Db,
    bc_id: &str,
) -> Result<Option<BusinessConnectionRow>, AppError> {
    let row = sqlx::query_as::<_, BusinessConnectionRow>(
        "SELECT business_connection_id, user_id, owner_chat_id, is_enabled, can_reply
         FROM business_connections WHERE business_connection_id = ?",
    )
    .bind(bc_id)
    .fetch_optional(db)
    .await?;
    Ok(row)
}

#[allow(clippy::too_many_arguments)]
pub async fn save_message(
    db: &Db,
    bc_id: &str,
    chat_id: i64,
    message_id: i32,
    sender_id: Option<i64>,
    is_from_owner: bool,
    text: &str,
    sent_at: i64,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT OR REPLACE INTO message_history
            (business_connection_id, chat_id, message_id, sender_id, is_from_owner, text, sent_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(bc_id)
    .bind(chat_id)
    .bind(message_id)
    .bind(sender_id)
    .bind(is_from_owner as i64)
    .bind(text)
    .bind(sent_at)
    .execute(db)
    .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
pub struct HistoryRow {
    pub is_from_owner: i64,
    pub text: String,
}

pub async fn last_messages(
    db: &Db,
    bc_id: &str,
    chat_id: i64,
    limit: i64,
) -> Result<Vec<HistoryRow>, AppError> {
    let mut rows = sqlx::query_as::<_, HistoryRow>(
        "SELECT is_from_owner, text FROM message_history
         WHERE business_connection_id = ? AND chat_id = ?
         ORDER BY sent_at DESC, id DESC LIMIT ?",
    )
    .bind(bc_id)
    .bind(chat_id)
    .bind(limit)
    .fetch_all(db)
    .await?;
    rows.reverse();
    Ok(rows)
}
