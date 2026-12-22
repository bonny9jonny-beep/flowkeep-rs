//! Ранги модераторов группы (0–5).
//! 5 — создатель группы, 4 — администратор Telegram, 1–3 — модераторы,
//! назначенные командами бота. Назначать и снимать можно только ранги ниже своего.
//!
//! Команды (работают ответом на сообщение или по id):
//! +Модер [1–4] {ссылка}, !Повысить [ранг] {ссылка}, !Понизить {ссылка},
//! !Снять {ссылка}, !Модеры.
//! Ещё: !Модер лог, !Кто назначил {ссылка}, !Снимаю полномочия,
//! Снять вышедших, !Снять всех (очистка состава — только администраторы Telegram).

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;

use crate::{
    antispam,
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
        _ => {
            if crate::creator::is_bot_creator(state, chat, user).await? {
                return Ok(CREATOR_RANK);
            }
            let stored = stored_rank(state, chat, user).await?;
            Ok(stored.max(global_rank(state, user).await?))
        }
    }
}

/// Глобальная роль сети чатов: администратор — rank 4, модератор — rank 2.
async fn global_rank(state: &AppState, user: i64) -> Result<i64> {
    let role: Option<String> = sqlx::query_scalar("SELECT role FROM global_roles WHERE user_id = ?")
        .bind(user)
        .fetch_optional(&state.db)
        .await?;
    Ok(match role.as_deref() {
        Some("admin") => ADMIN_RANK,
        Some("mod") => 2,
        _ => 0,
    })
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
    if !matches!(
        command,
        "/modset" | "/modup" | "/moddown" | "/modunset" | "/mods" | "/modlog" | "/modassigned"
            | "/modresign" | "/modclear" | "/modclearleft"
    ) {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(true);
    };
    let chat = msg.chat.id;

    if command == "/modresign" {
        resign(tg, state, chat, from.id).await?;
        return Ok(true);
    }
    if matches!(command, "/modclear" | "/modclearleft") {
        if !antispam::is_admin(tg, &state.antispam, chat, from.id).await.unwrap_or(false) {
            tg.send_message(chat, "Эта команда только для администраторов группы.", None)
                .await?;
            return Ok(true);
        }
        if command == "/modclear" {
            clear_all(tg, state, chat, from.id).await?;
        } else {
            clear_left(tg, state, chat, from.id).await?;
        }
        return Ok(true);
    }

    let caller_rank = effective_rank(tg, state, chat, from.id).await?;
    if caller_rank < 1 {
        tg.send_message(chat, "Эта команда только для модераторов группы.", None).await?;
        return Ok(true);
    }

    if command == "/mods" {
        list(tg, state, chat).await?;
        return Ok(true);
    }

    if command == "/modlog" {
        show_log(tg, state, chat).await?;
        return Ok(true);
    }

    if command == "/modassigned" {
        let Some((target, name, _)) = resolve_target(msg, args) else {
            tg.send_message(
                chat,
                "Ответьте на сообщение участника или укажите его id. Например: !кто назначил 123456789",
                None,
            )
            .await?;
            return Ok(true);
        };
        show_assigned(tg, state, chat, target, name.as_deref()).await?;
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
    let action = match command {
        "/modset" => "set",
        "/modup" => "up",
        "/moddown" => "down",
        _ => "unset",
    };
    log_change(state, chat, target, from.id, action, new_rank).await?;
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

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn user_link(id: i64) -> String {
    format!("<a href=\"tg://user?id={id}\">{id}</a>")
}

async fn log_change(
    state: &AppState,
    chat: i64,
    user: i64,
    actor: i64,
    action: &str,
    rank: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO group_mod_log (chat_id, user_id, actor_id, action, rank, created_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(chat)
    .bind(user)
    .bind(actor)
    .bind(action)
    .bind(rank)
    .bind(now_secs())
    .execute(&state.db)
    .await?;
    Ok(())
}

fn action_label(action: &str) -> &'static str {
    match action {
        "set" => "назначил ранг",
        "up" => "повысил ранг",
        "down" => "понизил ранг",
        "unset" => "снял ранг",
        "clear" => "снял ранг у всех модераторов",
        "clearleft" => "снял ранг у вышедшего",
        "resign" => "снял с себя полномочия",
        _ => "изменил ранг",
    }
}

/// !Снимаю полномочия: участник сам сдаёт назначенный ботом ранг.
async fn resign(tg: &TgClient, state: &AppState, chat: i64, user: i64) -> Result<()> {
    let stored = stored_rank(state, chat, user).await?;
    if stored == 0 {
        tg.send_message(
            chat,
            "У вас нет ранга, назначенного ботом. Ранг создателя или администратора Telegram снимается в настройках группы.",
            None,
        )
        .await?;
        return Ok(());
    }
    store_rank(state, chat, user, 0).await?;
    log_change(state, chat, user, user, "resign", 0).await?;
    tg.send_message(chat, "✅ Вы сняли с себя полномочия модератора.", None)
        .await?;
    Ok(())
}

/// !Снять всех: чистка всего списка модераторов группы.
async fn clear_all(tg: &TgClient, state: &AppState, chat: i64, actor: i64) -> Result<()> {
    let users: Vec<i64> = sqlx::query_scalar("SELECT user_id FROM group_ranks WHERE chat_id = ?")
        .bind(chat)
        .fetch_all(&state.db)
        .await?;
    for user in &users {
        store_rank(state, chat, *user, 0).await?;
        log_change(state, chat, *user, actor, "clear", 0).await?;
    }
    tg.send_message(
        chat,
        &format!("✅ Снят ранг у {} модераторов.", users.len()),
        None,
    )
    .await?;
    Ok(())
}

/// Снять вышедших: убирает ранг у участников, которые покинули группу.
async fn clear_left(tg: &TgClient, state: &AppState, chat: i64, actor: i64) -> Result<()> {
    let users: Vec<i64> = sqlx::query_scalar("SELECT user_id FROM group_ranks WHERE chat_id = ?")
        .bind(chat)
        .fetch_all(&state.db)
        .await?;
    let mut removed = 0;
    for user in &users {
        let status = tg.chat_member_status(chat, *user).await.unwrap_or_default();
        if status == "left" || status == "kicked" {
            store_rank(state, chat, *user, 0).await?;
            log_change(state, chat, *user, actor, "clearleft", 0).await?;
            removed += 1;
        }
    }
    tg.send_message(
        chat,
        &format!(
            "✅ Проверено модераторов: {}. Снят ранг у {} вышедших.",
            users.len(),
            removed
        ),
        None,
    )
    .await?;
    Ok(())
}

/// !Модер лог: последние изменения рангов с указанием исполнителя.
async fn show_log(tg: &TgClient, state: &AppState, chat: i64) -> Result<()> {
    let rows: Vec<(i64, i64, String, i64, i64)> = sqlx::query_as(
        "SELECT user_id, actor_id, action, rank, created_at FROM group_mod_log
         WHERE chat_id = ? ORDER BY id DESC LIMIT 20",
    )
    .bind(chat)
    .fetch_all(&state.db)
    .await?;
    if rows.is_empty() {
        tg.send_message(
            chat,
            "Журнал рангов пуст. Назначения появятся здесь после выхода этой версии.",
            None,
        )
        .await?;
        return Ok(());
    }
    let mut lines = vec!["📜 Журнал изменений рангов:".to_string()];
    for (user, actor, action, rank, ts) in rows {
        let when = chrono::DateTime::from_timestamp(ts, 0)
            .map(|d| d.format("%d.%m %H:%M").to_string())
            .unwrap_or_default();
        let rank_text = if rank > 0 {
            format!(", ранг {rank}")
        } else {
            String::new()
        };
        lines.push(format!(
            "• {when} — {}: {}{rank_text}; кто: {}",
            user_link(user),
            action_label(&action),
            user_link(actor)
        ));
    }
    tg.send_rich(chat, &lines.join("\n"), None).await?;
    Ok(())
}

/// !Кто назначил {ссылка}: источник последнего назначения ранга участнику.
async fn show_assigned(
    tg: &TgClient,
    state: &AppState,
    chat: i64,
    target: i64,
    name: Option<&str>,
) -> Result<()> {
    let row: Option<(i64, String, i64)> = sqlx::query_as(
        "SELECT actor_id, action, rank FROM group_mod_log
         WHERE chat_id = ? AND user_id = ? ORDER BY id DESC LIMIT 1",
    )
    .bind(chat)
    .bind(target)
    .fetch_optional(&state.db)
    .await?;
    let who = mention(target, name);
    let text = match row {
        Some((actor, action, rank)) if rank > 0 && matches!(action.as_str(), "set" | "up") => {
            format!("{who} — ранг {rank}. Кто назначил: {}", user_link(actor))
        }
        Some((actor, action, rank)) => {
            let rank_text = if rank > 0 {
                format!(", ранг {rank}")
            } else {
                String::new()
            };
            format!(
                "{who}: последнее действие — {}{rank_text}, кто: {}",
                action_label(&action),
                user_link(actor)
            )
        }
        None => format!(
            "{who}: данных о назначении ранга нет (ранг мог быть выдан до включения журнала)."
        ),
    };
    tg.send_rich(chat, &text, None).await?;
    Ok(())
}
