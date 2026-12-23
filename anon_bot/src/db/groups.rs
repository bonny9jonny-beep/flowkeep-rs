use uuid::Uuid;

use super::Db;
use crate::error::AppError;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct GroupPostRow {
    pub id: i64,
    pub public_id: String,
    pub author_id: i64,
    pub target_chat_id: i64,
    pub source_chat_id: Option<i64>,
    pub source_message_id: Option<i64>,
    pub group_message_id: Option<i64>,
    pub thread_id: Option<i64>,
    pub signature_mode: String,
    pub body: Option<String>,
    pub status: String,
}

#[allow(clippy::too_many_arguments)]
pub async fn create_group_post(
    db: &Db,
    author_id: i64,
    target_chat_id: i64,
    source_chat_id: Option<i64>,
    source_message_id: Option<i64>,
    thread_id: Option<i64>,
    signature_mode: &str,
    body: Option<&str>,
) -> Result<GroupPostRow, AppError> {
    let public_id = Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO group_posts
            (public_id, author_id, target_chat_id, source_chat_id, source_message_id,
             thread_id, signature_mode, body)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(&public_id)
    .bind(author_id)
    .bind(target_chat_id)
    .bind(source_chat_id)
    .bind(source_message_id)
    .bind(thread_id)
    .bind(signature_mode)
    .bind(body)
    .execute(db)
    .await?;

    get_by_public_id(db, &public_id)
        .await?
        .ok_or_else(|| AppError::NotFound("group post".to_owned()))
}

pub async fn get_by_public_id(db: &Db, public_id: &str) -> Result<Option<GroupPostRow>, AppError> {
    let post = sqlx::query_as::<_, GroupPostRow>(
        "SELECT id, public_id, author_id, target_chat_id, source_chat_id, source_message_id,
                group_message_id, thread_id, signature_mode, body, status
         FROM group_posts WHERE public_id = $1",
    )
    .bind(public_id)
    .fetch_optional(db)
    .await?;
    Ok(post)
}

pub async fn get_by_message(
    db: &Db,
    target_chat_id: i64,
    group_message_id: i64,
) -> Result<Option<GroupPostRow>, AppError> {
    let post = sqlx::query_as::<_, GroupPostRow>(
        "SELECT id, public_id, author_id, target_chat_id, source_chat_id, source_message_id,
                group_message_id, thread_id, signature_mode, body, status
         FROM group_posts WHERE target_chat_id = $1 AND group_message_id = $2",
    )
    .bind(target_chat_id)
    .bind(group_message_id)
    .fetch_optional(db)
    .await?;
    Ok(post)
}

pub async fn mark_sent(db: &Db, id: i64, group_message_id: i64) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE group_posts SET status = 'sent', group_message_id = $1, sent_at = CURRENT_TIMESTAMP
         WHERE id = $2",
    )
    .bind(group_message_id)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn cancel(db: &Db, id: i64) -> Result<(), AppError> {
    sqlx::query("UPDATE group_posts SET status = 'cancelled' WHERE id = $1 AND status = 'pending'")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}
