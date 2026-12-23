use super::Db;
use crate::error::AppError;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SavedPeerRow {
    pub peer_id: i64,
    pub peer_public_id: String,
    pub peer_nickname: String,
    pub peer_tag: String,
    pub local_alias: Option<String>,
}

pub async fn request_save(db: &Db, owner_id: i64, peer_id: i64) -> Result<bool, AppError> {
    if owner_id == peer_id {
        return Err(AppError::InvalidInput("cannot save yourself".to_owned()));
    }

    let mut transaction = db.begin().await?;
    sqlx::query(
        "INSERT INTO saved_peers (owner_id, peer_id, status)
         VALUES ($1, $2, 'pending')
         ON CONFLICT (owner_id, peer_id) DO NOTHING",
    )
    .bind(owner_id)
    .bind(peer_id)
    .execute(&mut *transaction)
    .await?;

    let reciprocal = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM saved_peers WHERE owner_id = $1 AND peer_id = $2",
    )
    .bind(peer_id)
    .bind(owner_id)
    .fetch_one(&mut *transaction)
    .await?;

    let mutual = reciprocal > 0;
    if mutual {
        sqlx::query(
            "UPDATE saved_peers SET status = 'mutual', updated_at = CURRENT_TIMESTAMP
             WHERE (owner_id = $1 AND peer_id = $2) OR (owner_id = $3 AND peer_id = $4)",
        )
        .bind(owner_id)
        .bind(peer_id)
        .bind(peer_id)
        .bind(owner_id)
        .execute(&mut *transaction)
        .await?;
    }

    transaction.commit().await?;
    Ok(mutual)
}

pub async fn has_pending(db: &Db, owner_id: i64, peer_id: i64) -> Result<bool, AppError> {
    let count = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM saved_peers
         WHERE owner_id = $1 AND peer_id = $2 AND status = 'pending'",
    )
    .bind(owner_id)
    .bind(peer_id)
    .fetch_one(db)
    .await?;
    Ok(count > 0)
}

pub async fn decline_save(db: &Db, owner_id: i64, peer_id: i64) -> Result<(), AppError> {
    sqlx::query(
        "DELETE FROM saved_peers
         WHERE status = 'pending'
           AND ((owner_id = $1 AND peer_id = $2) OR (owner_id = $3 AND peer_id = $4))",
    )
    .bind(owner_id)
    .bind(peer_id)
    .bind(peer_id)
    .bind(owner_id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn remove_saved(db: &Db, owner_id: i64, peer_id: i64) -> Result<(), AppError> {
    let mut transaction = db.begin().await?;
    sqlx::query("DELETE FROM saved_peers WHERE owner_id = $1 AND peer_id = $2")
        .bind(owner_id)
        .bind(peer_id)
        .execute(&mut *transaction)
        .await?;
    sqlx::query(
        "UPDATE saved_peers SET status = 'pending', updated_at = CURRENT_TIMESTAMP
         WHERE owner_id = $1 AND peer_id = $2 AND status = 'mutual'",
    )
    .bind(peer_id)
    .bind(owner_id)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(())
}

pub async fn list_mutual(db: &Db, owner_id: i64) -> Result<Vec<SavedPeerRow>, AppError> {
    let rows = sqlx::query_as::<_, SavedPeerRow>(
        "SELECT p.peer_id, u.public_id AS peer_public_id, u.nickname AS peer_nickname,
                u.tag AS peer_tag, p.local_alias
         FROM saved_peers p
         JOIN users u ON u.id = p.peer_id
         WHERE p.owner_id = $1 AND p.status = 'mutual'
         ORDER BY LOWER(u.nickname)",
    )
    .bind(owner_id)
    .fetch_all(db)
    .await?;
    Ok(rows)
}

pub async fn set_local_alias(
    db: &Db,
    owner_id: i64,
    peer_id: i64,
    alias: Option<&str>,
) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE saved_peers SET local_alias = $1, updated_at = CURRENT_TIMESTAMP
         WHERE owner_id = $2 AND peer_id = $3",
    )
    .bind(alias)
    .bind(owner_id)
    .bind(peer_id)
    .execute(db)
    .await?;
    Ok(())
}
