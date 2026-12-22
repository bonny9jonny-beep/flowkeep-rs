//! Утилиты: таймеры с уведомлением, «когда зашёл», репорты и дежурный модератор.
//! В личке доступны только таймеры; остальное — команды групп.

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

fn format_ts(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0)
        .map(|d| d.format("%d.%m.%Y %H:%M").to_string())
        .unwrap_or_default()
}

async fn require_mod(tg: &TgClient, state: &AppState, chat: i64, user: i64) -> Result<bool> {
    if ranks::effective_rank(tg, state, chat, user).await.unwrap_or(0) >= 1 {
        return Ok(true);
    }
    tg.send_message(chat, "Эта команда только для модераторов группы.", None)
        .await?;
    Ok(false)
}

/// Команды утилит. false — команда не из этого набора.
pub async fn handle_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    command: &str,
    args: &str,
) -> Result<bool> {
    if !matches!(
        command,
        "/timer" | "/timers" | "/timerdel" | "/joined" | "/report" | "/reports" | "/duty"
            | "/dutyset" | "/dutydel"
    ) {
        return Ok(false);
    }
    if msg.chat.kind == "private" && !matches!(command, "/timer" | "/timers" | "/timerdel") {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(true);
    };
    let chat = msg.chat.id;
    let args = args.trim();

    match command {
        "/timer" => {
            let mut parts = args.splitn(2, char::is_whitespace);
            let first = parts.next().unwrap_or("");
            let name = parts.next().unwrap_or("").trim().to_string();
            let Some(secs) = moderation::parse_duration(first) else {
                tg.send_message(
                    chat,
                    "Формат: /timer 10м название (10м, 2ч, 3д, 1н).",
                    None,
                )
                .await?;
                return Ok(true);
            };
            if secs <= 0 {
                tg.send_message(chat, "Срок должен быть положительным.", None)
                    .await?;
                return Ok(true);
            }
            let name = if name.is_empty() {
                first.to_string()
            } else {
                name
            };
            sqlx::query("INSERT INTO timers (chat_id, user_id, name, fire_at) VALUES (?, ?, ?, ?)")
                .bind(chat)
                .bind(from.id)
                .bind(&name)
                .bind(now_secs() + secs)
                .execute(&state.db)
                .await?;
            tg.send_message(
                chat,
                &format!("✅ Таймер «{}» на {}.", moderation::esc(&name), moderation::human(secs)),
                None,
            )
            .await?;
        }
        "/timers" => {
            let rows: Vec<(i64, String, i64)> = sqlx::query_as(
                "SELECT id, name, fire_at FROM timers WHERE chat_id = ? AND user_id = ? ORDER BY fire_at",
            )
            .bind(chat)
            .bind(from.id)
            .fetch_all(&state.db)
            .await?;
            let text = if rows.is_empty() {
                "Таймеров нет. Создать: /timer 10м название".to_string()
            } else {
                let lines: Vec<String> = rows
                    .iter()
                    .map(|(id, name, fire_at)| {
                        format!(
                            "• #{id} «{}» — {}",
                            moderation::esc(name),
                            format_ts(*fire_at)
                        )
                    })
                    .collect();
                format!("⏰ <b>Ваши таймеры</b>\n{}", lines.join("\n"))
            };
            tg.send_rich(chat, &text, None).await?;
        }
        "/timerdel" => {
            let Ok(id) = args.parse::<i64>() else {
                tg.send_message(chat, "Формат: /timerdel N (номер из /timers).", None)
                    .await?;
                return Ok(true);
            };
            let owner: Option<i64> = sqlx::query_scalar(
                "SELECT user_id FROM timers WHERE id = ? AND chat_id = ?",
            )
            .bind(id)
            .bind(chat)
            .fetch_optional(&state.db)
            .await?;
            match owner {
                Some(owner) if owner == from.id => {
                    sqlx::query("DELETE FROM timers WHERE id = ?")
                        .bind(id)
                        .execute(&state.db)
                        .await?;
                    tg.send_message(chat, "✅ Таймер удалён.", None).await?;
                }
                Some(_) => {
                    if require_mod(tg, state, chat, from.id).await? {
                        sqlx::query("DELETE FROM timers WHERE id = ?")
                            .bind(id)
                            .execute(&state.db)
                            .await?;
                        tg.send_message(chat, "✅ Таймер удалён модератором.", None)
                            .await?;
                    }
                }
                None => {
                    tg.send_message(chat, "Таймера с таким id нет.", None).await?;
                }
            }
        }
        "/joined" => {
            let Some((target, name, _)) = resolve_target(msg, args) else {
                tg.send_message(chat, "Ответьте на сообщение участника или укажите его id.", None)
                    .await?;
                return Ok(true);
            };
            let row: Option<(i64, i64)> = sqlx::query_as(
                "SELECT joined_at, last_msg_at FROM group_members WHERE chat_id = ? AND user_id = ?",
            )
            .bind(chat)
            .bind(target)
            .fetch_optional(&state.db)
            .await?;
            let who = mention(target, name.as_deref());
            let text = match row {
                Some((joined, last)) => {
                    let joined_text = if joined > 0 {
                        format_ts(joined)
                    } else {
                        "неизвестно".to_string()
                    };
                    let last_text = if last > 0 {
                        format_ts(last)
                    } else {
                        "ещё не писал".to_string()
                    };
                    format!("🕐 {who}\nВступил: {joined_text}\nПоследнее сообщение: {last_text}")
                }
                None => format!("ℹ️ По {who} нет данных — участник не в реестре чата."),
            };
            tg.send_rich(chat, &text, None).await?;
        }
        "/report" => {
            let Some((target, name, reason)) = resolve_target(msg, args) else {
                tg.send_message(
                    chat,
                    "Ответьте на сообщение нарушителя и напишите причину: /report спам.",
                    None,
                )
                .await?;
                return Ok(true);
            };
            if target == from.id {
                tg.send_message(chat, "Нельзя отправить репорт на себя.", None)
                    .await?;
                return Ok(true);
            }
            sqlx::query(
                "INSERT INTO reports (chat_id, reporter_id, target_id, reason, created_at) VALUES (?, ?, ?, ?, ?)",
            )
            .bind(chat)
            .bind(from.id)
            .bind(target)
            .bind(&reason)
            .bind(now_secs())
            .execute(&state.db)
            .await?;
            tg.send_rich(
                chat,
                &format!("✅ Репорт на {} отправлен модераторам.", mention(target, name.as_deref())),
                None,
            )
            .await?;
        }
        "/reports" => {
            if !require_mod(tg, state, chat, from.id).await? {
                return Ok(true);
            }
            let rows: Vec<(i64, i64, i64, String, i64)> = sqlx::query_as(
                "SELECT id, reporter_id, target_id, reason, created_at FROM reports
                 WHERE chat_id = ? ORDER BY id DESC LIMIT 20",
            )
            .bind(chat)
            .fetch_all(&state.db)
            .await?;
            let text = if rows.is_empty() {
                "Репортов нет.".to_string()
            } else {
                let lines: Vec<String> = rows
                    .iter()
                    .map(|(id, reporter, target, reason, at)| {
                        let reason = if reason.is_empty() {
                            "без причины".to_string()
                        } else {
                            moderation::esc(reason)
                        };
                        format!(
                            "• #{id} — {} (от {}): {reason} — {}",
                            mention(*target, None),
                            mention(*reporter, None),
                            format_ts(*at)
                        )
                    })
                    .collect();
                format!("🚩 <b>Репорты</b>\n{}", lines.join("\n"))
            };
            tg.send_rich(chat, &text, None).await?;
        }
        "/duty" => {
            let row: Option<(i64, i64)> = sqlx::query_as(
                "SELECT user_id, since FROM duty_moderators WHERE chat_id = ?",
            )
            .bind(chat)
            .fetch_optional(&state.db)
            .await?;
            let text = match row {
                Some((user, since)) => format!(
                    "🛡 Дежурный модератор: {} (с {})",
                    mention(user, None),
                    format_ts(since)
                ),
                None => "Дежурный не назначен. Назначить: /dutyset (ответом или id).".to_string(),
            };
            tg.send_rich(chat, &text, None).await?;
        }
        "/dutyset" => {
            if !require_mod(tg, state, chat, from.id).await? {
                return Ok(true);
            }
            let Some((target, name, _)) = resolve_target(msg, args) else {
                tg.send_message(chat, "Ответьте на сообщение участника или укажите его id.", None)
                    .await?;
                return Ok(true);
            };
            sqlx::query(
                "INSERT OR REPLACE INTO duty_moderators (chat_id, user_id, since) VALUES (?, ?, ?)",
            )
            .bind(chat)
            .bind(target)
            .bind(now_secs())
            .execute(&state.db)
            .await?;
            tg.send_rich(
                chat,
                &format!("✅ Дежурный: {}.", mention(target, name.as_deref())),
                None,
            )
            .await?;
        }
        "/dutydel" => {
            if !require_mod(tg, state, chat, from.id).await? {
                return Ok(true);
            }
            sqlx::query("DELETE FROM duty_moderators WHERE chat_id = ?")
                .bind(chat)
                .execute(&state.db)
                .await?;
            tg.send_message(chat, "✅ Дежурный снят.", None).await?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// Отправляет уведомления по истёкшим таймерам. Вызывается при каждом обновлении.
pub async fn notify_due(tg: &TgClient, state: &AppState) -> Result<()> {
    let rows: Vec<(i64, i64, i64, String)> = sqlx::query_as(
        "SELECT id, chat_id, user_id, name FROM timers WHERE fire_at > 0 AND fire_at <= ?",
    )
    .bind(now_secs())
    .fetch_all(&state.db)
    .await?;
    for (id, chat, user, name) in rows {
        tg.send_rich(
            chat,
            &format!(
                "⏰ Таймер «{}» истёк ({})",
                moderation::esc(&name),
                mention(user, None)
            ),
            None,
        )
        .await?;
        sqlx::query("DELETE FROM timers WHERE id = ?")
            .bind(id)
            .execute(&state.db)
            .await?;
    }
    Ok(())
}
