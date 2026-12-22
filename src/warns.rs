//! Предупреждения и баны: /warns, /unwarn, /warnlist, /mywarns, /banlist, /amnesty,
//! а также управление (/warnclear, /warnclearall, /warnlimit, /warnperiod, /muteperiod,
//! /reason, /modtags). Счётчики варнов — в group_warns, баны — в group_bans,
//! муты — в group_mutes, настройки модерации — в group_mod_settings.

use anyhow::Result;

use crate::{
    antispam,
    db::Db,
    moderation, ranks,
    telegram::{ChatMemberUpdated, Message, TgClient},
    AppState,
};

/// Настройки модерации чата. Значения по умолчанию — как до появления group_mod_settings.
#[derive(Clone, Copy)]
pub struct ModSettings {
    pub warn_limit: i64,
    pub warn_period_secs: i64,
    pub default_mute_secs: i64,
    pub show_mod_ids: bool,
}

impl Default for ModSettings {
    fn default() -> Self {
        Self {
            warn_limit: 3,
            warn_period_secs: 0,
            default_mute_secs: 3_600,
            show_mod_ids: false,
        }
    }
}

/// Настройки модерации чата; строки может не быть — тогда значения по умолчанию.
pub async fn mod_settings(db: &Db, chat: i64) -> Result<ModSettings> {
    let row: Option<(i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT warn_limit, warn_period_secs, default_mute_secs, show_mod_ids
         FROM group_mod_settings WHERE chat_id = ?",
    )
    .bind(chat)
    .fetch_optional(db)
    .await?;
    Ok(row
        .map(|(warn_limit, warn_period_secs, default_mute_secs, show_mod_ids)| ModSettings {
            warn_limit,
            warn_period_secs,
            default_mute_secs,
            show_mod_ids: show_mod_ids == 1,
        })
        .unwrap_or_default())
}

async fn save_settings(db: &Db, chat: i64, settings: &ModSettings) -> Result<()> {
    sqlx::query(
        "INSERT INTO group_mod_settings (chat_id, warn_limit, warn_period_secs, default_mute_secs, show_mod_ids)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(chat_id) DO UPDATE SET warn_limit = excluded.warn_limit,
             warn_period_secs = excluded.warn_period_secs,
             default_mute_secs = excluded.default_mute_secs,
             show_mod_ids = excluded.show_mod_ids",
    )
    .bind(chat)
    .bind(settings.warn_limit)
    .bind(settings.warn_period_secs)
    .bind(settings.default_mute_secs)
    .bind(if settings.show_mod_ids { 1 } else { 0 })
    .execute(db)
    .await?;
    Ok(())
}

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
    if !matches!(
        command,
        "/warns" | "/unwarn" | "/warnlist" | "/mywarns" | "/banlist" | "/amnesty" | "/warnclear"
            | "/warnclearall" | "/warnlimit" | "/warnperiod" | "/muteperiod" | "/reason"
            | "/modtags"
    ) {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(true);
    };
    let chat = msg.chat.id;
    let settings = mod_settings(&state.db, chat).await?;

    if command == "/mywarns" {
        let n = warn_count(&state.db, chat, from.id).await?;
        tg.send_message(
            chat,
            &format!("У вас предупреждений: {n} из {}.", settings.warn_limit),
            None,
        )
        .await?;
        return Ok(true);
    }

    // Настройки модерации меняет только администратор Telegram.
    if matches!(command, "/warnlimit" | "/warnperiod" | "/muteperiod" | "/modtags") {
        if !antispam::is_admin(tg, &state.antispam, chat, from.id).await.unwrap_or(false) {
            tg.send_message(chat, "Эта команда только для администраторов группы.", None)
                .await?;
            return Ok(true);
        }
        return settings_command(tg, state, chat, command, args, settings).await;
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
                format!("Снято предупреждение у {who}: {n} из {}.", settings.warn_limit)
            } else {
                format!("У {who}: {n} из {} предупреждений.", settings.warn_limit)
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
                    .map(|(uid, n)| format!("• <a href=\"tg://user?id={uid}\">участник</a> — {n} из {}", settings.warn_limit))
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
        "/warnclear" => {
            // «Снять варны N {ссылка}»: уменьшить счётчик на N.
            let args = args.trim();
            let mut parts = args.splitn(2, char::is_whitespace);
            let first = parts.next().unwrap_or("");
            let rest = parts.next().unwrap_or("").to_string();
            let Ok(n) = first.parse::<i64>() else {
                tg.send_message(
                    chat,
                    "Формат: !снять варны N (ответом или id). Например: !снять варны 2",
                    None,
                )
                .await?;
                return Ok(true);
            };
            if n <= 0 {
                tg.send_message(chat, "Число должно быть положительным.", None)
                    .await?;
                return Ok(true);
            }
            let Some((target, _, who)) = moderation::resolve_target(msg, &rest) else {
                tg.send_message(chat, "Ответьте на сообщение участника или укажите его id.", None)
                    .await?;
                return Ok(true);
            };
            sqlx::query(
                "UPDATE group_warns SET count = MAX(count - ?, 0) WHERE chat_id = ? AND user_id = ?",
            )
            .bind(n)
            .bind(chat)
            .bind(target)
            .execute(&state.db)
            .await?;
            let left = warn_count(&state.db, chat, target).await?;
            tg.send_message(
                chat,
                &format!(
                    "✅ Снято варнов: {n}. У {who} осталось {left} из {}.",
                    settings.warn_limit
                ),
                None,
            )
            .await?;
        }
        "/warnclearall" => {
            let Some((target, _, who)) = moderation::resolve_target(msg, args) else {
                tg.send_message(chat, "Ответьте на сообщение участника или укажите его id.", None)
                    .await?;
                return Ok(true);
            };
            sqlx::query("DELETE FROM group_warns WHERE chat_id = ? AND user_id = ?")
                .bind(chat)
                .bind(target)
                .execute(&state.db)
                .await?;
            tg.send_message(chat, &format!("✅ Все варны сняты у {who}."), None)
                .await?;
        }
        "/reason" => {
            let Some((target, name, _)) = moderation::resolve_target(msg, args) else {
                tg.send_message(chat, "Ответьте на сообщение участника или укажите его id.", None)
                    .await?;
                return Ok(true);
            };
            let who = moderation::mention(target, name.as_deref());
            let ban: Option<String> = sqlx::query_scalar(
                "SELECT reason FROM group_bans WHERE chat_id = ? AND user_id = ?",
            )
            .bind(chat)
            .bind(target)
            .fetch_optional(&state.db)
            .await?;
            let mute: Option<String> = sqlx::query_scalar(
                "SELECT reason FROM group_mutes WHERE chat_id = ? AND user_id = ?",
            )
            .bind(chat)
            .bind(target)
            .fetch_optional(&state.db)
            .await?;
            let text = match (ban, mute) {
                (Some(reason), _) if !reason.is_empty() => {
                    format!("🚫 {who}: причина бана — {}", esc(&reason))
                }
                (Some(_), Some(reason)) if !reason.is_empty() => {
                    format!("🔇 {who}: причина мута — {}", esc(&reason))
                }
                (Some(_), _) => format!("🚫 {who} в бане, причина не указана."),
                (None, Some(reason)) if !reason.is_empty() => {
                    format!("🔇 {who}: причина мута — {}", esc(&reason))
                }
                (None, Some(_)) => format!("🔇 {who} в муте, причина не указана."),
                (None, None) => format!("ℹ️ У {who} нет наказаний от бота."),
            };
            tg.send_rich(chat, &text, None).await?;
        }
        _ => {}
    }
    Ok(true)
}

/// /warnlimit, /warnperiod, /muteperiod, /modtags — настройки модерации (админы Telegram).
async fn settings_command(
    tg: &TgClient,
    state: &AppState,
    chat: i64,
    command: &str,
    args: &str,
    mut settings: ModSettings,
) -> Result<bool> {
    let args = args.trim();
    match command {
        "/warnlimit" => match args.parse::<i64>() {
            Ok(n) if (1..=100).contains(&n) => {
                settings.warn_limit = n;
                save_settings(&state.db, chat, &settings).await?;
                tg.send_message(chat, &format!("✅ Лимит варнов: {n}."), None)
                    .await?;
            }
            _ => {
                tg.send_message(
                    chat,
                    "Формат: !варны лимит N (1–100). Например: !варны лимит 5",
                    None,
                )
                .await?;
            }
        },
        "/warnperiod" => match moderation::parse_duration(args) {
            Some(secs) => {
                settings.warn_period_secs = secs;
                save_settings(&state.db, chat, &settings).await?;
                let text = if secs == 0 {
                    "✅ Срок действия варнов отключён: варны действуют бессрочно.".to_string()
                } else {
                    format!("✅ Варны действуют {}.", moderation::human(secs))
                };
                tg.send_message(chat, &text, None).await?;
            }
            None => {
                tg.send_message(
                    chat,
                    "Формат: !варны период 7д (10м, 2ч, 3д, 1н или навсегда — отключить).",
                    None,
                )
                .await?;
            }
        },
        "/muteperiod" => match moderation::parse_duration(args) {
            Some(secs) => {
                settings.default_mute_secs = secs;
                save_settings(&state.db, chat, &settings).await?;
                tg.send_message(
                    chat,
                    &format!("✅ Мут по умолчанию: {}.", moderation::human(secs)),
                    None,
                )
                .await?;
            }
            None => {
                tg.send_message(
                    chat,
                    "Формат: !мут период 2ч (10м, 2ч, 3д, 1н или навсегда).",
                    None,
                )
                .await?;
            }
        },
        "/modtags" => {
            let value = match args {
                "+" | "on" | "вкл" => Some(true),
                "-" | "off" | "выкл" => Some(false),
                _ => None,
            };
            match value {
                Some(on) => {
                    settings.show_mod_ids = on;
                    save_settings(&state.db, chat, &settings).await?;
                    let state_text = if on { "включено" } else { "выключено" };
                    tg.send_message(
                        chat,
                        &format!("✅ Отображение ID модератора: {state_text}."),
                        None,
                    )
                    .await?;
                }
                None if args.is_empty() => {
                    let state_text = if settings.show_mod_ids {
                        "включено"
                    } else {
                        "выключено"
                    };
                    tg.send_message(
                        chat,
                        &format!("Отображение ID модератора: {state_text}. Изменить: !модер теги + или !модер теги -"),
                        None,
                    )
                    .await?;
                }
                None => {
                    tg.send_message(chat, "Формат: !модер теги + или !модер теги -", None)
                        .await?;
                }
            }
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
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let name = user.first_name.clone().unwrap_or_default();
    match cm.new_chat_member.status.as_str() {
        // INSERT OR IGNORE: если бан сделал сам бот, причина уже записана, её не затираем.
        "kicked" => {
            sqlx::query("INSERT OR IGNORE INTO group_bans (chat_id, user_id, name, reason, created_at) VALUES (?, ?, ?, ?, ?)")
                .bind(chat)
                .bind(user.id)
                .bind(&name)
                .bind("вручную")
                .bind(now)
                .execute(&state.db)
                .await?;
            // Реестр чистки: участник исключён.
            sqlx::query("DELETE FROM group_members WHERE chat_id = ? AND user_id = ?")
                .bind(chat)
                .bind(user.id)
                .execute(&state.db)
                .await?;
            sqlx::query("INSERT INTO group_departures (chat_id, user_id, name, kind, at) VALUES (?, ?, ?, 'kicked', ?)")
                .bind(chat)
                .bind(user.id)
                .bind(&name)
                .bind(now)
                .execute(&state.db)
                .await?;
        }
        "left" => {
            sqlx::query("DELETE FROM group_bans WHERE chat_id = ? AND user_id = ?")
                .bind(chat)
                .bind(user.id)
                .execute(&state.db)
                .await?;
            // Реестр чистки: участник вышел.
            sqlx::query("DELETE FROM group_members WHERE chat_id = ? AND user_id = ?")
                .bind(chat)
                .bind(user.id)
                .execute(&state.db)
                .await?;
            sqlx::query("INSERT INTO group_departures (chat_id, user_id, name, kind, at) VALUES (?, ?, ?, 'left', ?)")
                .bind(chat)
                .bind(user.id)
                .bind(&name)
                .bind(now)
                .execute(&state.db)
                .await?;
        }
        "member" | "administrator" | "creator" => {
            sqlx::query("DELETE FROM group_bans WHERE chat_id = ? AND user_id = ?")
                .bind(chat)
                .bind(user.id)
                .execute(&state.db)
                .await?;
            // Реестр чистки: при конфликте joined_at и last_msg_at сохраняются.
            sqlx::query(
                "INSERT INTO group_members (chat_id, user_id, name, joined_at, last_msg_at) VALUES (?, ?, ?, ?, 0)
                 ON CONFLICT(chat_id, user_id) DO UPDATE SET name = excluded.name",
            )
            .bind(chat)
            .bind(user.id)
            .bind(&name)
            .bind(now)
            .execute(&state.db)
            .await?;
        }
        _ => {}
    }
    Ok(())
}
