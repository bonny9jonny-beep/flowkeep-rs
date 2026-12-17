//! Консоль владельца: команды в окне Termux, пока бот запущен.
//! Видно сообщения из групп и бизнес-чатов, выдача шоколадок, список групп.
//! Работает только с stdin процесса, из чатов эти команды недоступны.

use std::sync::Arc;

use anyhow::Result;
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::{economy, AppState};

pub async fn run(state: Arc<AppState>) {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    println!("Консоль готова. Напишите help — список команд.");
    while let Ok(Some(line)) = lines.next_line().await {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match handle(&state, line).await {
            Ok(out) => println!("{out}"),
            Err(e) => println!("Ошибка: {e}"),
        }
    }
}

async fn handle(state: &AppState, line: &str) -> Result<String> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    match parts.as_slice() {
        ["help"] => Ok([
            "Команды консоли:",
            "  chats            — группы, которые видит бот: id и название",
            "  users            — сколько пользователей в базе",
            "  balance ID       — баланс пользователя",
            "  give ID N        — выдать N 🍫 пользователю",
            "  give all N       — выдать N 🍫 всем пользователям из базы",
        ]
        .join("\n")),
        ["chats"] => {
            let rows: Vec<(i64, String)> =
                sqlx::query_as("SELECT chat_id, title FROM known_chats ORDER BY title").fetch_all(&state.db).await?;
            if rows.is_empty() {
                return Ok("Групп пока нет. Бот запоминает группу, когда в ней пишут.".to_string());
            }
            Ok(rows
                .iter()
                .map(|(id, title)| format!("{id}  {}", if title.is_empty() { "(без названия)" } else { title }))
                .collect::<Vec<_>>()
                .join("\n"))
        }
        ["users"] => {
            let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users").fetch_one(&state.db).await?;
            Ok(format!("Пользователей в базе: {n}"))
        }
        ["balance", id] => {
            let uid: i64 = id.parse()?;
            let b = economy::balance(&state.db, uid).await?;
            Ok(format!("Баланс {uid}: {b} 🍫"))
        }
        ["give", "all", n] => {
            let amount: i64 = n.parse()?;
            if amount < 1 {
                return Ok("Сумма должна быть больше нуля.".to_string());
            }
            let users: Vec<(i64,)> = sqlx::query_as("SELECT user_id FROM users").fetch_all(&state.db).await?;
            for (uid,) in &users {
                economy::payout(&state.db, *uid, amount, "console_gift").await?;
            }
            Ok(format!("Выдано по {amount} 🍫 каждому: {} пользователям.", users.len()))
        }
        ["give", id, n] => {
            let uid: i64 = id.parse()?;
            let amount: i64 = n.parse()?;
            if amount < 1 {
                return Ok("Сумма должна быть больше нуля.".to_string());
            }
            crate::db::ensure_user(&state.db, uid).await?;
            economy::payout(&state.db, uid, amount, "console_gift").await?;
            Ok(format!("Выдано {amount} 🍫 пользователю {uid}."))
        }
        _ => Ok("Неизвестная команда. help — список команд.".to_string()),
    }
}
