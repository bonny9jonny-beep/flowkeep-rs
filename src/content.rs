//! Содержимое группы: закрепление, правила, приветствие новичкам, заметки.
//! Читать может любой участник, менять — только модераторы группы.

use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::Result;

/// Сколько вступлений за минуту считаем рейдом.
const RAID_JOINS: usize = 8;

/// Запоминает вступление и возвращает true, когда за минуту набралось RAID_JOINS.
fn raid_check(chat: i64) -> bool {
    static JOINS: OnceLock<Mutex<HashMap<i64, Vec<i64>>>> = OnceLock::new();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let mut map = JOINS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let list = map.entry(chat).or_default();
    list.retain(|t| now - t < 60);
    list.push(now);
    list.len() == RAID_JOINS
}

use crate::{
    db::Db,
    ranks,
    telegram::{ChatMemberUpdated, Message, TgClient},
    AppState,
};

async fn get_text(db: &Db, chat: i64, key: &str) -> Result<Option<String>> {
    let body: Option<String> = sqlx::query_scalar("SELECT body FROM group_texts WHERE chat_id = ? AND key = ?")
        .bind(chat)
        .bind(key)
        .fetch_optional(db)
        .await?;
    Ok(body)
}

async fn set_text(db: &Db, chat: i64, key: &str, body: &str) -> Result<()> {
    sqlx::query("INSERT OR REPLACE INTO group_texts (chat_id, key, body) VALUES (?, ?, ?)")
        .bind(chat)
        .bind(key)
        .bind(body)
        .execute(db)
        .await?;
    Ok(())
}

/// Команды закрепления, правил, приветствия и заметок. Для остальных возвращает false.
pub async fn handle_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    command: &str,
    args: &str,
) -> Result<bool> {
    if !matches!(
        command,
        "/pin" | "/unpin" | "/rules" | "/setrules" | "/welcome" | "/setwelcome"
            | "/notes" | "/note" | "/setnote" | "/delnote" | "/joinlink" | "/unjoinlink"
            | "/chatlink"
    ) {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(true);
    };
    let chat = msg.chat.id;
    let args = args.trim();

    let needs_mod = matches!(
        command,
        "/pin" | "/unpin" | "/setrules" | "/setwelcome" | "/setnote" | "/delnote" | "/joinlink"
            | "/unjoinlink"
    );
    if needs_mod && ranks::effective_rank(tg, state, chat, from.id).await.unwrap_or(0) < 1 {
        tg.send_message(chat, "Эта команда только для модераторов группы.", None).await?;
        return Ok(true);
    }

    match command {
        "/pin" => match msg.reply_to_message.as_ref() {
            Some(reply) => {
                tg.pin_message(chat, reply.message_id).await?;
                tg.send_message(chat, "Закреплено.", None).await?;
            }
            None => {
                tg.send_message(chat, "Ответьте командой /pin на сообщение, которое закрепить.", None).await?;
            }
        },
        "/unpin" => {
            let target = msg.reply_to_message.as_ref().map(|r| r.message_id);
            tg.unpin_message(chat, target).await?;
            tg.send_message(chat, "Откреплено.", None).await?;
        }
        "/rules" => {
            let text = get_text(&state.db, chat, "rules")
                .await?
                .unwrap_or_else(|| "Правила не заданы. Модераторы: /setrules текст.".to_string());
            tg.send_message(chat, &text, None).await?;
        }
        "/setrules" => {
            if args.is_empty() {
                tg.send_message(chat, "Формат: /setrules текст правил", None).await?;
            } else {
                set_text(&state.db, chat, "rules", args).await?;
                tg.send_message(chat, "Правила сохранены.", None).await?;
            }
        }
        "/welcome" => {
            let text = get_text(&state.db, chat, "welcome")
                .await?
                .unwrap_or_else(|| "Приветствие не задано. Модераторы: /setwelcome текст.".to_string());
            tg.send_message(chat, &text, None).await?;
        }
        "/setwelcome" => {
            if args.is_empty() {
                tg.send_message(chat, "Формат: /setwelcome текст. Вместо имени вставляйте {name}.", None).await?;
            } else {
                set_text(&state.db, chat, "welcome", args).await?;
                tg.send_message(chat, "Приветствие сохранено.", None).await?;
            }
        }
        "/joinlink" => {
            let link = tg.create_invite_link(chat, true).await?;
            if link.is_empty() {
                tg.send_message(
                    chat,
                    "Не удалось создать ссылку. Дайте боту право приглашать участников.",
                    None,
                )
                .await?;
            } else {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                sqlx::query("INSERT OR REPLACE INTO group_invite_links (chat_id, link, created_at) VALUES (?, ?, ?)")
                    .bind(chat)
                    .bind(&link)
                    .bind(now)
                    .execute(&state.db)
                    .await?;
                tg.send_rich(chat, &format!("✅ Чат-ссылка по заявкам создана:\n{link}"), None)
                    .await?;
            }
        }
        "/unjoinlink" => {
            let link: Option<String> =
                sqlx::query_scalar("SELECT link FROM group_invite_links WHERE chat_id = ?")
                    .bind(chat)
                    .fetch_optional(&state.db)
                    .await?;
            match link {
                Some(link) => {
                    let _ = tg.revoke_invite_link(chat, &link).await;
                    sqlx::query("DELETE FROM group_invite_links WHERE chat_id = ?")
                        .bind(chat)
                        .execute(&state.db)
                        .await?;
                    tg.send_message(chat, "✅ Ссылка по заявкам отозвана.", None).await?;
                }
                None => {
                    tg.send_message(
                        chat,
                        "Ссылки по заявкам нет. Создать: +Чат ссылка по заявкам",
                        None,
                    )
                    .await?;
                }
            }
        }
        "/chatlink" => {
            let link: Option<String> =
                sqlx::query_scalar("SELECT link FROM group_invite_links WHERE chat_id = ?")
                    .bind(chat)
                    .fetch_optional(&state.db)
                    .await?;
            let text = link
                .unwrap_or_else(|| "Чат-ссылки по заявкам нет. Создать: +Чат ссылка по заявкам".to_string());
            tg.send_message(chat, &text, None).await?;
        }
        "/notes" => {
            let names: Vec<(String,)> = sqlx::query_as("SELECT name FROM group_notes WHERE chat_id = ? ORDER BY name")
                .bind(chat)
                .fetch_all(&state.db)
                .await?;
            let text = if names.is_empty() {
                "Заметок нет.".to_string()
            } else {
                format!("Заметки: {}", names.into_iter().map(|(n,)| n).collect::<Vec<_>>().join(", "))
            };
            tg.send_message(chat, &text, None).await?;
        }
        "/note" => {
            let body: Option<String> = sqlx::query_scalar("SELECT body FROM group_notes WHERE chat_id = ? AND name = ?")
                .bind(chat)
                .bind(args)
                .fetch_optional(&state.db)
                .await?;
            let text = body.unwrap_or_else(|| format!("Заметки «{args}» нет. Список: /notes"));
            tg.send_message(chat, &text, None).await?;
        }
        "/setnote" => match args.split_once(' ') {
            Some((name, body)) if !body.trim().is_empty() => {
                sqlx::query("INSERT OR REPLACE INTO group_notes (chat_id, name, body) VALUES (?, ?, ?)")
                    .bind(chat)
                    .bind(name)
                    .bind(body.trim())
                    .execute(&state.db)
                    .await?;
                tg.send_message(chat, &format!("Заметка «{name}» сохранена."), None).await?;
            }
            _ => {
                tg.send_message(chat, "Формат: /setnote имя текст заметки", None).await?;
            }
        },
        "/delnote" => {
            let done = sqlx::query("DELETE FROM group_notes WHERE chat_id = ? AND name = ?")
                .bind(chat)
                .bind(args)
                .execute(&state.db)
                .await?
                .rows_affected()
                > 0;
            let text = if done { "Заметка удалена." } else { "Такой заметки нет." };
            tg.send_message(chat, text, None).await?;
        }
        _ => {}
    }
    Ok(true)
}

/// Приветствие новичку: когда участник вошёл в группу, пишем текст из /setwelcome.
pub async fn on_join(tg: &TgClient, state: &AppState, cm: &ChatMemberUpdated) -> Result<()> {
    if cm.chat.kind == "private" || cm.new_chat_member.status != "member" {
        return Ok(());
    }
    let was_in = cm.old_chat_member.as_ref().map_or(false, |m| {
        matches!(m.status.as_str(), "member" | "administrator" | "creator" | "restricted")
    });
    if was_in {
        return Ok(());
    }
    if raid_check(cm.chat.id) {
        tg.send_message(
            cm.chat.id,
            "⚠️ За минуту вступило много участников: возможен рейд. Модераторы, проверьте новичков.",
            None,
        )
        .await?;
    }
    let Some(template) = get_text(&state.db, cm.chat.id, "welcome").await? else {
        return Ok(());
    };
    let name = cm.new_chat_member.user.first_name.clone().unwrap_or_else(|| "друг".to_string());
    tg.send_message(cm.chat.id, &template.replace("{name}", &name), None).await
}
