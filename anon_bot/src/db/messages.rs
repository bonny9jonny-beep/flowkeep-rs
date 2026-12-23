use super::Db;
use crate::error::AppError;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct MessageMapRow {
    pub dialog_id: i64,
    pub sender_user_id: i64,
    pub recipient_user_id: i64,
    pub sender_chat_id: i64,
    pub sender_message_id: i64,
    pub recipient_chat_id: i64,
    pub recipient_message_id: i64,
}

#[allow(clippy::too_many_arguments)]
pub async fn insert_message(
    db: &Db,
    dialog_id: i64,
    sender_user_id: i64,
    recipient_user_id: i64,
    sender_chat_id: i64,
    sender_message_id: i64,
    recipient_chat_id: i64,
    recipient_message_id: i64,
    reply_to_message_id: Option<i64>,
    body: Option<&str>,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO anon_messages
            (dialog_id, sender_user_id, recipient_user_id, sender_chat_id, sender_message_id,
             recipient_chat_id, recipient_message_id, reply_to_message_id, body)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(dialog_id)
    .bind(sender_user_id)
    .bind(recipient_user_id)
    .bind(sender_chat_id)
    .bind(sender_message_id)
    .bind(recipient_chat_id)
    .bind(recipient_message_id)
    .bind(reply_to_message_id)
    .bind(body)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn find_reply_map(
    db: &Db,
    chat_id: i64,
    reply_message_id: i64,
) -> Result<Option<MessageMapRow>, AppError> {
    let row = sqlx::query_as::<_, MessageMapRow>(
        "SELECT dialog_id, sender_user_id, recipient_user_id, sender_chat_id, sender_message_id,
                recipient_chat_id, recipient_message_id
         FROM anon_messages
         WHERE (sender_chat_id = $1 AND sender_message_id = $2)
            OR (recipient_chat_id = $3 AND recipient_message_id = $4)
         ORDER BY id DESC
         LIMIT 1",
    )
    .bind(chat_id)
    .bind(reply_message_id)
    .bind(chat_id)
    .bind(reply_message_id)
    .fetch_optional(db)
    .await?;
    Ok(row)
}

pub async fn count(db: &Db) -> Result<i64, AppError> {
    let count = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM anon_messages")
        .fetch_one(db)
        .await?;
    Ok(count)
}
