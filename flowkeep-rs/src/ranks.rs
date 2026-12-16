//! Ранги модераторов группы (0–5).
//! 5 — создатель группы, 4 — администратор Telegram, 1–3 — модераторы,
//! назначенные командами бота. Назначать и снимать можно только ранги ниже своего.
//!
//! Команды (работают ответом на сообщение или по id):
//! +Модер [1–4] {ссылка}, !Повысить [ранг] {ссылка}, !Понизить {ссылка},
//! !Снять {ссылка}, !Модеры.

use anyhow::Result;

use crate::{
    moderation::{mention, resolve_target},
    telegram::{Message, TgClient},
    AppState,
};

pub const CREATOR_RANK: i64 = 5;
pub const ADMIN_RANK: i64 = 4;
const MAX_STORED_RANK: i64 = 4;

#[derive(Clone, Copy)]
enum Change {
    Set(i64),
    Up,
    Down,
    Unset,
}

/// Ранг пользователя в группе прямо сейчас.
pub async fn effective_rank(tg: &TgClient, state: &AppState, chat: i64, user: i64) -> Result<i64> {
    let status = tg.chat_member_status(chat, user).await?;
    match status.as_str() {
        "creator" => Ok(CREATOR_RANK),
        "administrator" => Ok(ADMIN_RANK),
        _ => stored_rank(state, chat, user).await,
    }
}

/// Ранг, назначенный командой (0, если не назначен).
async fn stored_rank(state: &AppState, chat: i64, user: i64) -> Result<i64> {
    let rank: Option<i64> =
        sqlx::query_scalar("SELECT rank FROM group_ranks WHERE chat_id = ? AND user_id = ?")
            .bind(chat)
            .bind(user)
            .fetch_optional(&state.db)
            .await?;
    Ok(rank.unwrap_or(0))
}

async fn store_rank(state: &AppState, chat: i64, user: i64, rank: i64) -> Result<()> {
    if rank <= 0 {
        sqlx::query("DELETE FROM group_ranks WHERE chat_id = ? AND user_id = ?")
            .bind(chat)
            .bind(user)
            .execute(&state.db)
            .await?;
    } else {
        sqlx::query(
            "INSERT INTO group_ranks (chat_id, user_id, rank) VALUES (?, ?, ?)
             ON CONFLICT(chat_id, user_id) DO UPDATE SET rank = excluded.rank",
        )
        .bind(chat)
        .bind(user)
        .bind(rank)
        .execute(&state.db)
        .await?;
    }
    Ok(())
}

/// Команды рангов. false — команда не из этого набора.
pub async fn handle_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    command: &str,
    args: &str,
) -> Result<bool> {
    if !matches!(command, "/modset" | "/modup" | "/moddown" | "/modunset" | "/mods") {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(true);
    };
    let chat = msg.chat.id;

    let caller_rank = effective_rank(tg, state, chat, from.id).await?;
    if caller_rank < 1 {
        tg.send_message(chat, "Эта команда только для модераторов группы.", None).await?;
        return Ok(true);
    }

    if command == "/mods" {
        list(tg, state, chat).await?;
        return Ok(true);
    }

    // Необязательное число первым словом: «/modset 2 @user».
    let args = args.trim();
    let mut parts = args.splitn(2, char::is_whitespace);
    let first = parts.next().unwrap_or("");
    let (number, rest) = match first.parse::<i64>() {
        Ok(n) => (Some(n), parts.next().unwrap_or("").to_string()),
        Err(_) => (None, args.to_string()),
    };

    let Some((target, name, _)) = resolve_target(msg, &rest) else {
        tg.send_message(
            chat,
            "Ответьте на сообщение участника или укажите его id. Например: +Модер 2 (ответом)",
            None,
        )
        .await?;
        return Ok(true);
    };

    if target == from.id {
        tg.send_message(chat, "Нельзя менять собственный ранг.", None).await?;
        return Ok(true);
    }

    let target_rank = effective_rank(tg, state, chat, target).await?;
    if target_rank >= ADMIN_RANK {
        tg.send_message(
            chat,
            "Ранг администраторов и создателя Telegram меняется в настройках группы.",
            None,
        )
        .await?;
        return Ok(true);
    }
    if target_rank >= caller_rank {
        tg.send_message(chat, "Нельзя менять ранг участника с рангом не ниже вашего.", None)
            .await?;
        return Ok(true);
    }

    let change = match command {
        "/modset" => Change::Set(number.unwrap_or(1)),
        "/modup" => number.map_or(Change::Up, Change::Set),
        "/moddown" => Change::Down,
        _ => Change::Unset,
    };
    let current = stored_rank(state, chat, target).await?;
    let new_rank = match change {
        Change::Set(n) => n,
        Change::Up => current + 1,
        Change::Down => current - 1,
        Change::Unset => 0,
    };
    if !(0..=MAX_STORED_RANK).contains(&new_rank) || new_rank >= caller_rank {
        let max = (caller_rank - 1).min(MAX_STORED_RANK);
        tg.send_message(chat, &format!("Можно назначить ранг от 1 до {max}."), None)
            .await?;
        return Ok(true);
    }

    store_rank(state, chat, target, new_rank).await?;
    let who = mention(target, name.as_deref());
    let text = if new_rank == 0 {
        format!("🔻 {who} больше не модератор.")
    } else {
        format!("🛡 {who} — модератор, ранг {new_rank}.")
    };
    tg.send_rich(chat, &text, None).await?;
    Ok(true)
}

async fn list(tg: &TgClient, state: &AppState, chat: i64) -> Result<()> {
    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT user_id, rank FROM group_ranks WHERE chat_id = ? ORDER BY rank DESC, user_id",
    )
    .bind(chat)
    .fetch_all(&state.db)
    .await?;
    if rows.is_empty() {
        tg.send_message(
            chat,
            "Модераторов с рангом пока нет. Назначить: ответьте на сообщение и напишите +Модер",
            None,
        )
        .await?;
        return Ok(());
    }
    let mut lines = vec!["🛡 Модераторы группы:".to_string()];
    for (user, rank) in rows {
        lines.push(format!("ранг {rank} — <a href=\"tg://user?id={user}\">{user}</a>"));
    }
    lines.push("Создатель — ранг 5, администраторы Telegram — 4.".to_string());
    tg.send_rich(chat, &lines.join("\n"), None).await?;
    Ok(())
}
