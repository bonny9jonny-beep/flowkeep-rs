//! Награды участников и пользовательские RP-команды с %user% и %target%.
//! RP-команда исполняется текстом (одно слово — название) в ответ на сообщение участника.

use anyhow::Result;

use crate::{
    moderation::{self, mention, resolve_target},
    ranks,
    telegram::{Message, TgClient},
    AppState,
};

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

async fn require_mod(tg: &TgClient, state: &AppState, chat: i64, user: i64) -> Result<bool> {
    if ranks::effective_rank(tg, state, chat, user).await.unwrap_or(0) >= 1 {
        return Ok(true);
    }
    tg.send_message(chat, "Эта команда только для модераторов группы.", None)
        .await?;
    Ok(false)
}

/// Команды наград и кастомного RP. false — команда не из этого набора.
pub async fn handle_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    command: &str,
    args: &str,
) -> Result<bool> {
    if !matches!(command, "/award" | "/awarddel" | "/awards" | "/rpadd" | "/rplist" | "/rpdel") {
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
        "/award" => {
            let Some((target, name, title)) = resolve_target(msg, args) else {
                tg.send_message(
                    chat,
                    "Ответьте на сообщение участника и напишите название: /award медаль.",
                    None,
                )
                .await?;
                return Ok(true);
            };
            let title = if title.is_empty() {
                "награда".to_string()
            } else {
                title
            };
            sqlx::query(
                "INSERT INTO user_awards (chat_id, user_id, title, given_by, created_at) VALUES (?, ?, ?, ?, ?)",
            )
            .bind(chat)
            .bind(target)
            .bind(&title)
            .bind(from.id)
            .bind(now_secs())
            .execute(&state.db)
            .await?;
            // Эффект: ролик игрового автомата перед вручением награды.
            let _ = tg.send_dice(chat, "🎰").await;
            tg.send_rich(
                chat,
                &format!(
                    "🏅 {} получает награду «{}».",
                    mention(target, name.as_deref()),
                    moderation::esc(&title)
                ),
                None,
            )
            .await?;
        }
        "/awarddel" => {
            if !require_mod(tg, state, chat, from.id).await? {
                return Ok(true);
            }
            let Some((target, name, _)) = resolve_target(msg, args) else {
                tg.send_message(chat, "Ответьте на сообщение участника или укажите его id.", None)
                    .await?;
                return Ok(true);
            };
            let res = sqlx::query("DELETE FROM user_awards WHERE chat_id = ? AND user_id = ?")
                .bind(chat)
                .bind(target)
                .execute(&state.db)
                .await?;
            tg.send_rich(
                chat,
                &format!(
                    "✅ Снято наград у {}: {}.",
                    mention(target, name.as_deref()),
                    res.rows_affected()
                ),
                None,
            )
            .await?;
        }
        "/awards" => {
            let target = if args.is_empty() && msg.reply_to_message.is_none() {
                from.id
            } else {
                let Some((target, _, _)) = resolve_target(msg, args) else {
                    tg.send_message(chat, "Ответьте на сообщение участника или укажите его id.", None)
                        .await?;
                    return Ok(true);
                };
                target
            };
            let rows: Vec<(String, i64)> = sqlx::query_as(
                "SELECT title, created_at FROM user_awards WHERE chat_id = ? AND user_id = ? ORDER BY id",
            )
            .bind(chat)
            .bind(target)
            .fetch_all(&state.db)
            .await?;
            let who = mention(target, None);
            let text = if rows.is_empty() {
                format!("🎖 У {who} наград нет.")
            } else {
                let lines: Vec<String> = rows
                    .iter()
                    .map(|(title, at)| {
                        let when = chrono::DateTime::from_timestamp(*at, 0)
                            .map(|d| d.format("%d.%m %H:%M").to_string())
                            .unwrap_or_default();
                        format!("• «{}» — {when}", moderation::esc(title))
                    })
                    .collect();
                format!("🎖 <b>Награды {who}</b>\n{}", lines.join("\n"))
            };
            tg.send_rich(chat, &text, None).await?;
        }
        "/rpadd" => {
            if !require_mod(tg, state, chat, from.id).await? {
                return Ok(true);
            }
            let mut parts = args.splitn(2, char::is_whitespace);
            let name = parts.next().unwrap_or("").trim().to_lowercase();
            let text = parts.next().unwrap_or("").trim().to_string();
            if name.is_empty() || text.is_empty() || name.contains(char::is_whitespace) {
                tg.send_message(
                    chat,
                    "Формат: +рп обнять %user% обнимает %target% (название — одно слово).",
                    None,
                )
                .await?;
                return Ok(true);
            }
            if !text.contains("%user%") || !text.contains("%target%") {
                tg.send_message(chat, "Текст должен содержать %user% и %target%.", None)
                    .await?;
                return Ok(true);
            }
            sqlx::query(
                "INSERT OR REPLACE INTO custom_rp (chat_id, name, text) VALUES (?, ?, ?)",
            )
            .bind(chat)
            .bind(&name)
            .bind(&text)
            .execute(&state.db)
            .await?;
            tg.send_message(chat, &format!("✅ RP-команда «{name}» сохранена."), None)
                .await?;
        }
        "/rplist" => {
            let rows: Vec<String> = sqlx::query_scalar(
                "SELECT name FROM custom_rp WHERE chat_id = ? ORDER BY name",
            )
            .bind(chat)
            .fetch_all(&state.db)
            .await?;
            let text = if rows.is_empty() {
                "Пользовательских RP-команд нет. Добавить: +рп название текст".to_string()
            } else {
                format!("🎭 RP-команды: {}", rows.join(", "))
            };
            tg.send_message(chat, &text, None).await?;
        }
        "/rpdel" => {
            if !require_mod(tg, state, chat, from.id).await? {
                return Ok(true);
            }
            let name = args.to_lowercase();
            if name.is_empty() {
                tg.send_message(chat, "Формат: /rpdel название.", None).await?;
                return Ok(true);
            }
            let res = sqlx::query("DELETE FROM custom_rp WHERE chat_id = ? AND name = ?")
                .bind(chat)
                .bind(&name)
                .execute(&state.db)
                .await?;
            let text = if res.rows_affected() > 0 {
                format!("✅ RP-команда «{name}» удалена.")
            } else {
                format!("RP-команды «{name}» нет.")
            };
            tg.send_message(chat, &text, None).await?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// Исполнение пользовательской RP-команды текстом в ответ на сообщение участника.
pub async fn try_custom_rp(tg: &TgClient, state: &AppState, msg: &Message) -> Result<bool> {
    let (Some(from), Some(text), Some(reply)) = (
        msg.from.as_ref(),
        msg.text.as_deref(),
        msg.reply_to_message.as_ref(),
    ) else {
        return Ok(false);
    };
    let Some(target) = reply.from.as_ref() else {
        return Ok(false);
    };
    let name = text.trim().to_lowercase();
    if name.is_empty() || name.contains(char::is_whitespace) {
        return Ok(false);
    }
    let row: Option<String> = sqlx::query_scalar(
        "SELECT text FROM custom_rp WHERE chat_id = ? AND name = ?",
    )
    .bind(msg.chat.id)
    .bind(&name)
    .fetch_optional(&state.db)
    .await?;
    let Some(text) = row else {
        return Ok(false);
    };
    let user = mention(from.id, from.first_name.as_deref());
    let target = mention(target.id, target.first_name.as_deref());
    let rendered = moderation::esc(&text)
        .replace("%user%", &user)
        .replace("%target%", &target);
    tg.send_rich(msg.chat.id, &rendered, None).await?;
    Ok(true)
}
