//! Сетка чатов: глобальные роли (модератор, администратор) и действия во всех
//! известных боту чатах. Список чатов берётся из known_chats, глобальные баны —
//! из global_bans (команды /gban и /gunban).

use anyhow::Result;

use crate::{
    antispam,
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

/// Команды сетки чатов. false — команда не из этого набора.
pub async fn handle_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    command: &str,
    args: &str,
) -> Result<bool> {
    if !matches!(
        command,
        "/chats" | "/glmod_add" | "/glmod_del" | "/gladmin_add" | "/gladmin_del" | "/grid_mods"
            | "/grid_bans" | "/grid_kick"
    ) {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(true);
    };
    let chat = msg.chat.id;
    if !antispam::is_admin(tg, &state.antispam, chat, from.id).await.unwrap_or(false) {
        tg.send_message(chat, "Команды сетки чатов доступны только администраторам группы.", None)
            .await?;
        return Ok(true);
    }
    let args = args.trim();

    match command {
        "/chats" => {
            let rows: Vec<(i64, String)> =
                sqlx::query_as("SELECT chat_id, title FROM known_chats ORDER BY title")
                    .fetch_all(&state.db)
                    .await?;
            let text = if rows.is_empty() {
                "Известных чатов нет.".to_string()
            } else {
                let lines: Vec<String> = rows
                    .iter()
                    .map(|(id, title)| {
                        let title = if title.is_empty() {
                            "без названия".to_string()
                        } else {
                            title.clone()
                        };
                        format!("• {} — <code>{id}</code>", moderation::esc(&title))
                    })
                    .collect();
                format!("🌐 <b>Известные чаты ({})</b>\n{}", rows.len(), lines.join("\n"))
            };
            tg.send_rich(chat, &text, None).await?;
        }
        "/glmod_add" | "/glmod_del" | "/gladmin_add" | "/gladmin_del" => {
            let Some((target, name, _)) = resolve_target(msg, args) else {
                tg.send_message(chat, "Ответьте на сообщение участника или укажите его id.", None)
                    .await?;
                return Ok(true);
            };
            let adding = matches!(command, "/glmod_add" | "/gladmin_add");
            let role = if matches!(command, "/glmod_add" | "/glmod_del") {
                "mod"
            } else {
                "admin"
            };
            let who = mention(target, name.as_deref());
            if adding {
                sqlx::query("INSERT OR REPLACE INTO global_roles (user_id, role, name, created_at) VALUES (?, ?, ?, ?)")
                    .bind(target)
                    .bind(role)
                    .bind(name.clone().unwrap_or_default())
                    .bind(now_secs())
                    .execute(&state.db)
                    .await?;
                let label = if role == "admin" {
                    "глобальный администратор"
                } else {
                    "глобальный модератор"
                };
                tg.send_rich(chat, &format!("✅ {who} — {label} сети."), None)
                    .await?;
            } else {
                sqlx::query("DELETE FROM global_roles WHERE user_id = ? AND role = ?")
                    .bind(target)
                    .bind(role)
                    .execute(&state.db)
                    .await?;
                tg.send_rich(chat, &format!("{who}: глобальная роль снята."), None)
                    .await?;
            }
        }
        "/grid_mods" => {
            let rows: Vec<(i64, String, String)> = sqlx::query_as(
                "SELECT user_id, role, name FROM global_roles ORDER BY role, user_id",
            )
            .fetch_all(&state.db)
            .await?;
            let text = if rows.is_empty() {
                "Глобальных ролей нет. Назначить: +Глмодер или +Гладмин (ответом).".to_string()
            } else {
                let lines: Vec<String> = rows
                    .iter()
                    .map(|(user, role, name)| {
                        let label = if role == "admin" {
                            "гладмин"
                        } else {
                            "глмодер"
                        };
                        format!("• {} — {label}", mention(*user, Some(name.as_str())))
                    })
                    .collect();
                format!("🌐 <b>Глобальные роли</b>\n{}", lines.join("\n"))
            };
            tg.send_rich(chat, &text, None).await?;
        }
        "/grid_bans" => {
            let rows: Vec<(i64, String)> =
                sqlx::query_as("SELECT user_id, reason FROM global_bans ORDER BY user_id")
                    .fetch_all(&state.db)
                    .await?;
            let text = if rows.is_empty() {
                "Глобальных банов нет. Забанить во всех чатах: /gban (ответом).".to_string()
            } else {
                let lines: Vec<String> = rows
                    .iter()
                    .map(|(user, reason)| {
                        let reason = if reason.is_empty() {
                            "без причины".to_string()
                        } else {
                            moderation::esc(reason)
                        };
                        format!("• {} — {reason}", mention(*user, None))
                    })
                    .collect();
                format!("🚫 <b>Глобальные баны</b>\n{}", lines.join("\n"))
            };
            tg.send_rich(chat, &text, None).await?;
        }
        "/grid_kick" => {
            let Some((target, name, _)) = resolve_target(msg, args) else {
                tg.send_message(chat, "Ответьте на сообщение участника или укажите его id.", None)
                    .await?;
                return Ok(true);
            };
            let chats: Vec<i64> =
                sqlx::query_scalar("SELECT chat_id FROM known_chats")
                    .fetch_all(&state.db)
                    .await?;
            let mut done = 0;
            for chat_id in &chats {
                if tg.ban_member(*chat_id, target, 0).await.is_ok() {
                    let _ = tg.unban_member(*chat_id, target).await;
                    done += 1;
                }
            }
            tg.send_rich(
                chat,
                &format!(
                    "✅ {} исключён из {} чатов.",
                    mention(target, name.as_deref()),
                    done
                ),
                None,
            )
            .await?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}
