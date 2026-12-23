use super::Db;
use crate::error::AppError;

pub async fn is_blocked(
    db: &Db,
    first_user_id: i64,
    second_user_id: i64,
) -> Result<bool, AppError> {
    let count = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM blocks
         WHERE (blocker_id = $1 AND blocked_id = $2)
            OR (blocker_id = $3 AND blocked_id = $4)",
    )
    .bind(first_user_id)
    .bind(second_user_id)
    .bind(second_user_id)
    .bind(first_user_id)
    .fetch_one(db)
    .await?;
    Ok(count > 0)
}

pub async fn block(db: &Db, blocker_id: i64, blocked_id: i64) -> Result<(), AppError> {
    if blocker_id == blocked_id {
        return Err(AppError::InvalidInput("cannot block yourself".to_owned()));
    }
    sqlx::query(
        "INSERT INTO blocks (blocker_id, blocked_id) VALUES ($1, $2)
         ON CONFLICT (blocker_id, blocked_id) DO NOTHING",
    )
    .bind(blocker_id)
    .bind(blocked_id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn unblock(db: &Db, blocker_id: i64, blocked_id: i64) -> Result<(), AppError> {
    sqlx::query("DELETE FROM blocks WHERE blocker_id = $1 AND blocked_id = $2")
        .bind(blocker_id)
        .bind(blocked_id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn create_report(
    db: &Db,
    reporter_id: i64,
    target_user_id: Option<i64>,
    group_post_id: Option<i64>,
    reason: &str,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO reports (reporter_id, target_user_id, group_post_id, reason)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(reporter_id)
    .bind(target_user_id)
    .bind(group_post_id)
    .bind(reason)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn is_banned(db: &Db, user_id: i64) -> Result<bool, AppError> {
    let count =
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM banned_users WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(db)
            .await?;
    Ok(count > 0)
}

pub async fn ban(db: &Db, user_id: i64) -> Result<(), AppError> {
    sqlx::query("INSERT INTO banned_users (user_id) VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn unban(db: &Db, user_id: i64) -> Result<(), AppError> {
    sqlx::query("DELETE FROM banned_users WHERE user_id = $1")
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn count_open_reports(db: &Db) -> Result<i64, AppError> {
    let count = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM reports WHERE status = 'open'")
        .fetch_one(db)
        .await?;
    Ok(count)
}
