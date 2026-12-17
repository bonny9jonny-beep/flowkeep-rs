//! Предупреждения и баны: /warns, /unwarn, /warnlist, /mywarns, /banlist, /amnesty.
//! Счётчики варнов — в group_warns (их ведёт /warn), баны — в group_bans (их пишут /ban и голосование).

use anyhow::Result;

use crate::{
    db::Db,
    moderation, ranks,
    telegram::{ChatMemberUpdated, Message, TgClient},
    AppState,
};

/// Столько предупреждений, потом мут на сутки (как в /warn).
const WARN_LIMIT: i64 = 3;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

async fn warn_count(db: &Db, chat: i64, user: i64) -> Result<i64> {
    let n: Option<i64> = sqlx::query_scalar("SELECT count FROM group_warns WHERE chat_id = ? AND user_id = ?")
        .bind(chat)
        .bind(user)
        .fetch_optional(db)
        .await?;
    Ok(n.unwrap_or(0))
}

/// Команды предупреждений и банов. Для остальных возвращает false.
pub async fn handle_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    command: &str,
    args: &str,
) -> Result<bool> {
    if !matches!(command, "/warns" | "/unwarn" | "/warnlist" | "/mywarns" | "/banlist" | "/amnesty") {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(true);
    };
    let chat = msg.chat.id;

    if command == "/mywarns" {
        let n = warn_count(&state.db, chat, from.id).await?;
        tg.send_message(chat, &format!("У вас предупреждений: {n} из {WARN_LIMIT}."), None)
            .await?;
        return Ok(true);
    }

    if ranks::effective_rank(tg, state, chat, from.id).await.unwrap_or(0) < 1 {
        tg.send_message(chat, "Эта команда только для модераторов группы.", None).await?;
        return Ok(true);
    }

    match command {
        "/warns" | "/unwarn" => {
            let Some((target, _, who)) = moderation::resolve_target(msg, args) else {
                tg.send_message(chat, "Укажите участника: ответом на его сообщение или с @ником.", None)
                    .await?;
                return Ok(true);
            };
            if command == "/unwarn" {
                sqlx::query("UPDATE group_warns SET count = MAX(count - 1, 0) WHERE chat_id = ? AND user_id = ?")
                    .bind(chat)
                    .bind(target)
                    .execute(&state.db)
                    .await?;
            }
            let n = warn_count(&state.db, chat, target).await?;
            let text = if command == "/unwarn" {
                format!("Снято предупреждение у {who}: {n} из {WARN_LIMIT}.")
            } else {
                format!("У {who}: {n} из {WARN_LIMIT} предупреждений.")
            };
            tg.send_message(chat, &text, None).await?;
        }
        "/warnlist" => {
            let rows: Vec<(i64, i64)> = sqlx::query_as(
                "SELECT user_id, count FROM group_warns WHERE chat_id = ? AND count > 0 ORDER BY count DESC LIMIT 30",
            )
            .bind(chat)
            .fetch_all(&state.db)
            .await?;
            let text = if rows.is_empty() {
                "Предупреждений нет.".to_string()
            } else {
                let lines: Vec<String> = rows
                    .iter()
                    .map(|(uid, n)| format!("• <a href=\"tg://user?id={uid}\">участник</a> — {n} из {WARN_LIMIT}"))
                    .collect();
                format!("⚠️ <b>Предупреждения</b>\n{}", lines.join("\n"))
            };
            tg.send_rich(chat, &text, None).await?;
        }
        "/banlist" => {
            let rows: Vec<(i64, String, String)> = sqlx::query_as(
                "SELECT user_id, name, reason FROM group_bans WHERE chat_id = ? ORDER BY created_at DESC LIMIT 30",
            )
            .bind(chat)
            .fetch_all(&state.db)
            .await?;
            let text = if rows.is_empty() {
                "Банов нет.".to_string()
            } else {
                let lines: Vec<String> = rows
                    .iter()
                    .map(|(uid, name, reason)| {
                        let name = if name.is_empty() { "участник".to_string() } else { esc(name) };
                        let reason = if reason.is_empty() { "без причины".to_string() } else { esc(reason) };
                        format!("• <a href=\"tg://user?id={uid}\">{name}</a> — {reason}")
                    })
                    .collect();
                format!("🚫 <b>Баны</b>\n{}", lines.join("\n"))
            };
            tg.send_rich(chat, &text, None).await?;
        }
        "/amnesty" => {
            let ids: Vec<(i64,)> = sqlx::query_as("SELECT user_id FROM group_bans WHERE chat_id = ?")
                .bind(chat)
                .fetch_all(&state.db)
                .await?;
            let mut freed = 0;
            for (uid,) in &ids {
                if tg.unban_member(chat, *uid).await.is_ok() {
                    freed += 1;
                }
            }
            sqlx::query("DELETE FROM group_bans WHERE chat_id = ?")
                .bind(chat)
                .execute(&state.db)
                .await?;
            tg.send_message(chat, &format!("🕊 Амнистия: разбанено {freed} участников."), None)
                .await?;
        }
        _ => {}
    }
    Ok(true)
}

/// Событие Telegram о участнике группы. Бан, сделанный вручную, попадает в банлист.
/// Выход или назначение админом с банлиста снимает. Задним числом Telegram список не отдаёт.
pub async fn track_member(state: &AppState, cm: ChatMemberUpdated) -> Result<()> {
    if cm.chat.kind == "private" {
        return Ok(());
    }
    let chat = cm.chat.id;
    let user = cm.new_chat_member.user;
    match cm.new_chat_member.status.as_str() {
        // INSERT OR IGNORE: если бан сделал сам бот, причина уже записана, её не затираем.
        "kicked" => {
            sqlx::query("INSERT OR IGNORE INTO group_bans (chat_id, user_id, name, reason, created_at) VALUES (?, ?, ?, ?, ?)")
                .bind(chat)
                .bind(user.id)
                .bind(user.first_name.clone().unwrap_or_default())
                .bind("вручную")
                .bind(std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0))
                .execute(&state.db)
                .await?;
        }
        "member" | "left" | "administrator" | "creator" => {
            sqlx::query("DELETE FROM group_bans WHERE chat_id = ? AND user_id = ?")
                .bind(chat)
                .bind(user.id)
                .execute(&state.db)
                .await?;
        }
        _ => {}
    }
    Ok(())
}
