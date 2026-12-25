use uuid::Uuid;

use super::Db;
use crate::error::AppError;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct DialogRow {
    pub id: i64,
    pub user_a_id: i64,
    pub user_b_id: i64,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct DmLinkRow {
    pub token: String,
    pub sender_id: i64,
    pub recipient_id: Option<i64>,
    pub status: String,
}

#[derive(Debug, Clone)]
pub struct MatchResult {
    pub session: Option<DialogRow>,
    pub matched: bool,
}

pub async fn create_session(
    db: &Db,
    first_user_id: i64,
    second_user_id: i64,
) -> Result<DialogRow, AppError> {
    if first_user_id == second_user_id {
        return Err(AppError::InvalidInput(
            "dialog requires two different users".to_owned(),
        ));
    }
    let (user_a_id, user_b_id) = normalize_pair(first_user_id, second_user_id);

    if let Some(existing) = active_between(db, user_a_id, user_b_id).await? {
        return Ok(existing);
    }

    let public_token = Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO dialog_sessions (user_a_id, user_b_id, public_token)
         VALUES ($1, $2, $3)",
    )
    .bind(user_a_id)
    .bind(user_b_id)
    .bind(&public_token)
    .execute(db)
    .await?;

    get_by_token(db, &public_token)
        .await?
        .ok_or_else(|| AppError::NotFound("dialog session".to_owned()))
}

pub async fn active_for_user(db: &Db, user_id: i64) -> Result<Option<DialogRow>, AppError> {
    let session = sqlx::query_as::<_, DialogRow>(
        "SELECT id, user_a_id, user_b_id
         FROM dialog_sessions
         WHERE status = 'active' AND (user_a_id = $1 OR user_b_id = $2)
         ORDER BY created_at DESC
         LIMIT 1",
    )
    .bind(user_id)
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    Ok(session)
}

pub async fn active_between(
    db: &Db,
    user_a_id: i64,
    user_b_id: i64,
) -> Result<Option<DialogRow>, AppError> {
    let session = sqlx::query_as::<_, DialogRow>(
        "SELECT id, user_a_id, user_b_id
         FROM dialog_sessions
         WHERE status = 'active' AND user_a_id = $1 AND user_b_id = $2
         LIMIT 1",
    )
    .bind(user_a_id)
    .bind(user_b_id)
    .fetch_optional(db)
    .await?;
    Ok(session)
}

pub async fn get_by_token(db: &Db, token: &str) -> Result<Option<DialogRow>, AppError> {
    let session = sqlx::query_as::<_, DialogRow>(
        "SELECT id, user_a_id, user_b_id
         FROM dialog_sessions WHERE public_token = $1",
    )
    .bind(token)
    .fetch_optional(db)
    .await?;
    Ok(session)
}

pub async fn close(db: &Db, id: i64) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE dialog_sessions SET status = 'stopped', closed_at = CURRENT_TIMESTAMP
         WHERE id = $1 AND status = 'active'",
    )
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

pub fn peer_id(session: &DialogRow, user_id: i64) -> Result<i64, AppError> {
    if session.user_a_id == user_id {
        Ok(session.user_b_id)
    } else if session.user_b_id == user_id {
        Ok(session.user_a_id)
    } else {
        Err(AppError::Forbidden)
    }
}

pub async fn join_queue(db: &Db, user_id: i64) -> Result<MatchResult, AppError> {
    let mut transaction = db.begin().await?;
    sqlx::query("DELETE FROM matchmaking_queue WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *transaction)
        .await?;

    let peer_id = sqlx::query_scalar::<_, i64>(
        "SELECT q.user_id FROM matchmaking_queue q
         WHERE q.user_id <> $1
           AND NOT EXISTS (
               SELECT 1 FROM blocks b
               WHERE (b.blocker_id = q.user_id AND b.blocked_id = $2)
                  OR (b.blocker_id = $3 AND b.blocked_id = q.user_id)
           )
         ORDER BY q.joined_at ASC
         LIMIT 1",
    )
    .bind(user_id)
    .bind(user_id)
    .bind(user_id)
    .fetch_optional(&mut *transaction)
    .await?;

    if let Some(peer_id) = peer_id {
        sqlx::query("DELETE FROM matchmaking_queue WHERE user_id IN ($1, $2)")
            .bind(user_id)
            .bind(peer_id)
            .execute(&mut *transaction)
            .await?;
        let (user_a_id, user_b_id) = normalize_pair(user_id, peer_id);
        let public_token = Uuid::new_v4().to_string();
        sqlx::query(
            "INSERT INTO dialog_sessions (user_a_id, user_b_id, public_token)
             VALUES ($1, $2, $3)",
        )
        .bind(user_a_id)
        .bind(user_b_id)
        .bind(&public_token)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;

        let session = get_by_token(db, &public_token)
            .await?
            .ok_or_else(|| AppError::NotFound("dialog session".to_owned()))?;
        Ok(MatchResult {
            session: Some(session),
            matched: true,
        })
    } else {
        sqlx::query("INSERT INTO matchmaking_queue (user_id) VALUES ($1)")
            .bind(user_id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(MatchResult {
            session: None,
            matched: false,
        })
    }
}

pub async fn leave_queue(db: &Db, user_id: i64) -> Result<(), AppError> {
    sqlx::query("DELETE FROM matchmaking_queue WHERE user_id = $1")
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn create_dm_link(
    db: &Db,
    sender_id: i64,
    recipient_id: Option<i64>,
    group_post_id: Option<i64>,
) -> Result<DmLinkRow, AppError> {
    let token = Uuid::new_v4().simple().to_string();
    sqlx::query(
        "INSERT INTO dm_links (token, sender_id, recipient_id, group_post_id)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(&token)
    .bind(sender_id)
    .bind(recipient_id)
    .bind(group_post_id)
    .execute(db)
    .await?;
    get_dm_link(db, &token)
        .await?
        .ok_or_else(|| AppError::NotFound("DM link".to_owned()))
}

pub async fn get_dm_link(db: &Db, token: &str) -> Result<Option<DmLinkRow>, AppError> {
    let link = sqlx::query_as::<_, DmLinkRow>(
        "SELECT token, sender_id, recipient_id, status
         FROM dm_links WHERE token = $1",
    )
    .bind(token)
    .fetch_optional(db)
    .await?;
    Ok(link)
}

pub async fn mark_dm_link_used(db: &Db, token: &str, recipient_id: i64) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE dm_links SET status = 'used', recipient_id = $1 WHERE token = $2 AND status = 'open'",
    )
    .bind(recipient_id)
    .bind(token)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn revoke_dm_link(db: &Db, token: &str) -> Result<(), AppError> {
    sqlx::query("UPDATE dm_links SET status = 'revoked' WHERE token = $1")
        .bind(token)
        .execute(db)
        .await?;
    Ok(())
}

fn normalize_pair(first_user_id: i64, second_user_id: i64) -> (i64, i64) {
    if first_user_id < second_user_id {
        (first_user_id, second_user_id)
    } else {
        (second_user_id, first_user_id)
    }
}
