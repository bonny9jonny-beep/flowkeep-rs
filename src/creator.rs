//! Права создателя: завещание и наследство только для реального создателя Telegram.
//! Telegram не позволяет боту передавать владельца группы, поэтому наследник получает
//! роль «создатель на уровне бота» (rank 5 в чате) через команду вступления в наследство.

use anyhow::Result;

use crate::{
    moderation::{self, mention, resolve_target},
    telegram::{Message, TgClient},
    AppState,
};

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

async fn is_tg_creator(tg: &TgClient, chat: i64, user: i64) -> bool {
    tg.chat_member_status(chat, user)
        .await
        .map(|s| s == "creator")
        .unwrap_or(false)
}

/// true — пользователь созданник на уровне бота в этом чате (rank 5).
pub async fn is_bot_creator(state: &AppState, chat: i64, user: i64) -> Result<bool> {
    let row: Option<i64> = sqlx::query_scalar(
        "SELECT user_id FROM group_bot_creators WHERE chat_id = ? AND user_id = ?",
    )
    .bind(chat)
    .bind(user)
    .fetch_optional(&state.db)
    .await?;
    Ok(row.is_some())
}

/// Команды прав создателя. false — команда не из этого набора.
pub async fn handle_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    command: &str,
    args: &str,
) -> Result<bool> {
    if !matches!(
        command,
        "/will_add" | "/will_mine" | "/will_del" | "/inherit" | "/restore_creator"
            | "/transfer_creator"
    ) {
        return Ok(false);
    }
    if msg.chat.kind == "private" {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(true);
    };
    let chat = msg.chat.id;
    let args = args.trim();

    match command {
        "/will_add" => {
            if !is_tg_creator(tg, chat, from.id).await {
                tg.send_message(chat, "Завещание может оставить только создатель группы (Telegram).", None)
                    .await?;
                return Ok(true);
            }
            let Some((target, name, _)) = resolve_target(msg, args) else {
                tg.send_message(chat, "Ответьте на сообщение участника или укажите его id.", None)
                    .await?;
                return Ok(true);
            };
            if target == from.id {
                tg.send_message(chat, "Нельзя завещать роль самому себе.", None)
                    .await?;
                return Ok(true);
            }
            sqlx::query(
                "INSERT OR REPLACE INTO group_wills (chat_id, creator_id, successor_id, created_at) VALUES (?, ?, ?, ?)",
            )
            .bind(chat)
            .bind(from.id)
            .bind(target)
            .bind(now_secs())
            .execute(&state.db)
            .await?;
            tg.send_rich(
                chat,
                &format!("✅ Завещание сохранено: наследник {}.", mention(target, name.as_deref())),
                None,
            )
            .await?;
        }
        "/will_mine" => {
            let as_creator: Option<i64> = sqlx::query_scalar(
                "SELECT successor_id FROM group_wills WHERE chat_id = ? AND creator_id = ?",
            )
            .bind(chat)
            .bind(from.id)
            .fetch_optional(&state.db)
            .await?;
            let as_successor: Option<i64> = sqlx::query_scalar(
                "SELECT creator_id FROM group_wills WHERE chat_id = ? AND successor_id = ?",
            )
            .bind(chat)
            .bind(from.id)
            .fetch_optional(&state.db)
            .await?;
            let mut lines = vec!["📜 Ваше завещание".to_string()];
            match (as_creator, as_successor) {
                (Some(successor), _) => {
                    lines.push(format!("Вы завещали роль наследнику {}.", mention(successor, None)));
                }
                (None, Some(creator)) => {
                    lines.push(format!(
                        "Вы наследник {}. Вступить: «Вступить в наследство {}».",
                        mention(creator, None),
                        creator
                    ));
                }
                (None, None) => lines.push("Завещания и наследства нет.".to_string()),
            }
            if is_bot_creator(state, chat, from.id).await? {
                lines.push("Вы — создатель на уровне бота в этом чате (rank 5).".to_string());
            }
            tg.send_rich(chat, &lines.join("\n"), None).await?;
        }
        "/will_del" => {
            if !is_tg_creator(tg, chat, from.id).await {
                tg.send_message(chat, "Завещание может отменить только создатель группы (Telegram).", None)
                    .await?;
                return Ok(true);
            }
            let res = sqlx::query("DELETE FROM group_wills WHERE chat_id = ? AND creator_id = ?")
                .bind(chat)
                .bind(from.id)
                .execute(&state.db)
                .await?;
            let text = if res.rows_affected() > 0 {
                "✅ Завещание отменено.".to_string()
            } else {
                "Завещания нет.".to_string()
            };
            tg.send_message(chat, &text, None).await?;
        }
        "/inherit" => {
            let Some((creator, name, _)) = resolve_target(msg, args) else {
                tg.send_message(
                    chat,
                    "Укажите создателя, чьё завещание хотите принять: ответом или id.",
                    None,
                )
                .await?;
                return Ok(true);
            };
            let row: Option<i64> = sqlx::query_scalar(
                "SELECT creator_id FROM group_wills WHERE chat_id = ? AND creator_id = ? AND successor_id = ?",
            )
            .bind(chat)
            .bind(creator)
            .bind(from.id)
            .fetch_optional(&state.db)
            .await?;
            if row.is_none() {
                tg.send_rich(
                    chat,
                    &format!("ℹ️ Вы не указаны наследником {}.", mention(creator, name.as_deref())),
                    None,
                )
                .await?;
                return Ok(true);
            }
            sqlx::query("INSERT OR REPLACE INTO group_bot_creators (chat_id, user_id, since) VALUES (?, ?, ?)")
                .bind(chat)
                .bind(from.id)
                .bind(now_secs())
                .execute(&state.db)
                .await?;
            sqlx::query("DELETE FROM group_wills WHERE chat_id = ? AND creator_id = ? AND successor_id = ?")
                .bind(chat)
                .bind(creator)
                .bind(from.id)
                .execute(&state.db)
                .await?;
            tg.send_message(
                chat,
                "✅ Вы вступили в наследство: теперь вы создатель на уровне бота (rank 5 в этом чате).",
                None,
            )
            .await?;
        }
        "/restore_creator" => {
            if !is_tg_creator(tg, chat, from.id).await {
                tg.send_message(chat, "Восстановить создателя может только создатель группы (Telegram).", None)
                    .await?;
                return Ok(true);
            }
            sqlx::query("DELETE FROM group_bot_creators WHERE chat_id = ?")
                .bind(chat)
                .execute(&state.db)
                .await?;
            tg.send_message(
                chat,
                "✅ Бото-создатель снят. Роль создателя снова принадлежит вам (Telegram).",
                None,
            )
            .await?;
        }
        "/transfer_creator" => {
            tg.send_message(
                chat,
                "Telegram не позволяет боту передавать владельца группы. Используйте завещание: +Завещание {ссылка}, а наследник вступит в наследство.",
                None,
            )
            .await?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}
