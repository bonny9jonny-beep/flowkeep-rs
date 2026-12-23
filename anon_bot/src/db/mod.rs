use std::str::FromStr;

use sqlx::{
    AnyPool,
    any::{AnyConnectOptions, AnyPoolOptions},
};

use crate::error::AppError;

pub mod dialogs;
pub mod groups;
pub mod messages;
pub mod moderation;
pub mod saved;
pub mod users;

pub type Db = AnyPool;

pub async fn connect(database_url: &str) -> Result<Db, AppError> {
    sqlx::any::install_default_drivers();
    let options = AnyConnectOptions::from_str(database_url)
        .map_err(|error| AppError::Config(format!("invalid DATABASE_URL: {error}")))?;
    let is_sqlite = database_url.starts_with("sqlite:");
    let is_postgres =
        database_url.starts_with("postgres:") || database_url.starts_with("postgresql:");

    let pool = AnyPoolOptions::new()
        .max_connections(if database_url == "sqlite::memory:" {
            1
        } else {
            5
        })
        .after_connect(move |connection, _metadata| {
            Box::pin(async move {
                if is_sqlite {
                    sqlx::query("PRAGMA foreign_keys = ON")
                        .execute(&mut *connection)
                        .await?;
                    sqlx::query("PRAGMA journal_mode = WAL")
                        .execute(&mut *connection)
                        .await?;
                    sqlx::query("PRAGMA busy_timeout = 10000")
                        .execute(&mut *connection)
                        .await?;
                }
                Ok(())
            })
        })
        .connect_with(options)
        .await?;

    if is_postgres {
        sqlx::migrate!("./migrations/postgres").run(&pool).await?;
    } else {
        sqlx::migrate!("./migrations/sqlite").run(&pool).await?;
    }

    Ok(pool)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sqlite_dialog_message_and_group_mapping_work() {
        let pool = match connect("sqlite::memory:").await {
            Ok(pool) => pool,
            Err(error) => panic!("failed to connect: {error}"),
        };
        let alice = match users::ensure_user(&pool, 2001).await {
            Ok(user) => user,
            Err(error) => panic!("failed to create alice: {error}"),
        };
        let bob = match users::ensure_user(&pool, 2002).await {
            Ok(user) => user,
            Err(error) => panic!("failed to create bob: {error}"),
        };
        let session = match dialogs::create_session(&pool, alice.id, bob.id).await {
            Ok(session) => session,
            Err(error) => panic!("failed to create dialog: {error}"),
        };
        let inserted = messages::insert_message(
            &pool,
            session.id,
            alice.id,
            bob.id,
            100,
            1000,
            200,
            2000,
            None,
            Some("hello"),
        )
        .await;
        assert!(matches!(inserted, Ok(())));
        let mapped = messages::find_reply_map(&pool, 200, 2000).await;
        assert!(
            matches!(mapped, Ok(Some(row)) if row.dialog_id == session.id && row.sender_message_id == 1000)
        );

        let post = match groups::create_group_post(
            &pool,
            alice.id,
            -100,
            None,
            None,
            None,
            "anonymous",
            Some("hello"),
        )
        .await
        {
            Ok(post) => post,
            Err(error) => panic!("failed to create group post: {error}"),
        };
        let marked = groups::mark_sent(&pool, post.id, 5000).await;
        assert!(matches!(marked, Ok(())));
        let by_message = groups::get_by_message(&pool, -100, 5000).await;
        assert!(matches!(by_message, Ok(Some(row)) if row.public_id == post.public_id));
    }

    #[tokio::test]
    async fn sqlite_migrations_and_mutual_save_work() {
        let pool = match connect("sqlite::memory:").await {
            Ok(pool) => pool,
            Err(error) => panic!("failed to connect: {error}"),
        };
        let alice = match users::ensure_user(&pool, 1001).await {
            Ok(user) => user,
            Err(error) => panic!("failed to create alice: {error}"),
        };
        let bob = match users::ensure_user(&pool, 1002).await {
            Ok(user) => user,
            Err(error) => panic!("failed to create bob: {error}"),
        };
        let first = saved::request_save(&pool, alice.id, bob.id).await;
        assert!(matches!(first, Ok(false)));
        let second = saved::request_save(&pool, bob.id, alice.id).await;
        assert!(matches!(second, Ok(true)));
        let saved_peers = saved::list_mutual(&pool, alice.id).await;
        assert!(matches!(saved_peers, Ok(rows) if rows.len() == 1));
    }
}
