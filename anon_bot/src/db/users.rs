use sqlx::error::ErrorKind;
use uuid::Uuid;

use super::Db;
use crate::error::AppError;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct UserRow {
    pub id: i64,
    pub telegram_id: i64,
    pub public_id: String,
    pub nickname: String,
    pub tag: String,
    pub bio: String,
}

#[derive(Debug, Clone)]
pub struct PublicProfile {
    pub public_id: String,
    pub nickname: String,
    pub tag: String,
    pub bio: String,
}

impl From<UserRow> for PublicProfile {
    fn from(user: UserRow) -> Self {
        Self {
            public_id: user.public_id,
            nickname: user.nickname,
            tag: user.tag,
            bio: user.bio,
        }
    }
}

pub async fn ensure_user(db: &Db, telegram_id: i64) -> Result<UserRow, AppError> {
    let public_id = Uuid::new_v4().to_string();
    let suffix: String = public_id.chars().take(8).collect();
    let nickname = format!("guest_{suffix}");
    let tag = format!("tag_{suffix}");

    sqlx::query(
        "INSERT INTO users (telegram_id, public_id, nickname, tag)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (telegram_id) DO NOTHING",
    )
    .bind(telegram_id)
    .bind(&public_id)
    .bind(&nickname)
    .bind(&tag)
    .execute(db)
    .await?;

    get_by_telegram_id(db, telegram_id)
        .await?
        .ok_or_else(|| AppError::NotFound("user row".to_owned()))
}

pub async fn get_by_telegram_id(db: &Db, telegram_id: i64) -> Result<Option<UserRow>, AppError> {
    let user = sqlx::query_as::<_, UserRow>(
        "SELECT id, telegram_id, public_id, nickname, tag, bio FROM users WHERE telegram_id = $1",
    )
    .bind(telegram_id)
    .fetch_optional(db)
    .await?;
    Ok(user)
}

pub async fn get_by_id(db: &Db, id: i64) -> Result<Option<UserRow>, AppError> {
    let user = sqlx::query_as::<_, UserRow>(
        "SELECT id, telegram_id, public_id, nickname, tag, bio FROM users WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    Ok(user)
}

pub async fn get_by_public_id(db: &Db, public_id: &str) -> Result<Option<UserRow>, AppError> {
    let user = sqlx::query_as::<_, UserRow>(
        "SELECT id, telegram_id, public_id, nickname, tag, bio FROM users WHERE public_id = $1",
    )
    .bind(public_id)
    .fetch_optional(db)
    .await?;
    Ok(user)
}

pub async fn set_nickname(db: &Db, id: i64, nickname: &str) -> Result<(), AppError> {
    sqlx::query("UPDATE users SET nickname = $1, updated_at = CURRENT_TIMESTAMP WHERE id = $2")
        .bind(nickname)
        .bind(id)
        .execute(db)
        .await
        .map_err(|error| write_error(error, "nickname"))?;
    Ok(())
}

pub async fn set_tag(db: &Db, id: i64, tag: &str) -> Result<(), AppError> {
    sqlx::query("UPDATE users SET tag = $1, updated_at = CURRENT_TIMESTAMP WHERE id = $2")
        .bind(tag)
        .bind(id)
        .execute(db)
        .await
        .map_err(|error| write_error(error, "tag"))?;
    Ok(())
}

pub async fn set_bio(db: &Db, id: i64, bio: &str) -> Result<(), AppError> {
    sqlx::query("UPDATE users SET bio = $1, updated_at = CURRENT_TIMESTAMP WHERE id = $2")
        .bind(bio)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn list_all(db: &Db) -> Result<Vec<UserRow>, AppError> {
    let users = sqlx::query_as::<_, UserRow>(
        "SELECT id, telegram_id, public_id, nickname, tag, bio FROM users ORDER BY id",
    )
    .fetch_all(db)
    .await?;
    Ok(users)
}

pub async fn count(db: &Db) -> Result<i64, AppError> {
    let count = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM users")
        .fetch_one(db)
        .await?;
    Ok(count)
}

fn write_error(error: sqlx::Error, field: &str) -> AppError {
    let is_unique = error
        .as_database_error()
        .map(|database| database.kind() == ErrorKind::UniqueViolation)
        .unwrap_or(false);
    if is_unique {
        AppError::Conflict(format!("{field} is already taken"))
    } else {
        AppError::Database(error)
    }
}
