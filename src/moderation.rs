//! Команды администраторов группы: /mute, /unmute, /ban, /unban, /kick, /warn,
//! /kicksilent, /purge, /delmsg, /antispam, /addword, /delword, /words.
//! Работает ответом на сообщение или по id.
//! Время: 10м, 2ч, 3д, 1н или «навсегда».

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;

use crate::{antispam, db::Db, ranks, telegram::{Message, TgClient}, warns, AppState};

/// Автоматический мут на сутки при достижении лимита варнов.
const WARN_MUTE_SECS: i64 = 86_400;

pub(crate) fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub(crate) fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub(crate) fn mention(id: i64, name: Option<&str>) -> String {
    format!("<a href=\"tg://user?id={id}\">{}</a>", esc(name.unwrap_or("игрок")))
}

/// «10м» → 600, «2ч» → 7200, «навсегда» → 0. None — не время.
pub(crate) fn parse_duration(token: &str) -> Option<i64> {
    let t = token.trim().to_lowercase();
    if t == "навсегда" || t == "forever" {
        return Some(0);
    }
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    let unit: String = t.chars().skip(digits.chars().count()).collect();
    let n: i64 = digits.parse().ok()?;
    if n <= 0 {
        return None;
    }
    let mult = match unit.as_str() {
        "с" | "s" => 1,
        "м" | "m" | "мин" => 60,
        "ч" | "h" => 3_600,
        "д" | "d" => 86_400,
        "н" | "w" => 604_800,
        _ => return None,
    };
    Some(n * mult)
}

/// Первое слово как время, остальное — причина. Нет времени — берётся значение по умолчанию.
fn split_duration(rest: &str, default: i64) -> (i64, String) {
    let rest = rest.trim();
    let mut parts = rest.splitn(2, char::is_whitespace);
    let first = parts.next().unwrap_or("");
    match parse_duration(first) {
        Some(secs) => (secs, parts.next().unwrap_or("").trim().to_string()),
        None => (default, rest.to_string()),
    }
}

/// Склонение: plural(5, ["день", "дня", "дней"]) -> "дней".
fn plural<'a>(n: i64, forms: [&'a str; 3]) -> &'a str {
    let n = n.abs() % 100;
    let last = n % 10;
    if (11..=19).contains(&n) {
        forms[2]
    } else if last == 1 {
        forms[0]
    } else if (2..=4).contains(&last) {
        forms[1]
    } else {
        forms[2]
    }
}

/// Срок для текста: «навсегда», «на 2 дня», «на 3 ч», «на 10 мин».
pub(crate) fn human(secs: i64) -> String {
    if secs == 0 {
        "навсегда".to_string()
    } else if secs % 86_400 == 0 {
        let days = secs / 86_400;
        format!("на {days} {}", plural(days, ["день", "дня", "дней"]))
    } else if secs % 3_600 == 0 {
        format!("на {} ч", secs / 3_600)
    } else {
        format!("на {} мин", (secs / 60).max(1))
    }
}

fn reason_text(reason: &str) -> String {
    if reason.is_empty() {
        String::new()
    } else {
        format!("\nПричина: {}", esc(reason))
    }
}

/// Цель наказания: автор сообщения, на которое ответили, либо id первым словом.
/// Человек из ссылки tg://user?id=... в сообщении бота (например, в уведомлении «забанен»).
fn linked_user(m: &Message) -> Option<i64> {
    m.entities.iter().find_map(|e| match (&e.url, &e.user) {
        (Some(url), _) => url.strip_prefix("tg://user?id=").and_then(|s| s.parse::<i64>().ok()),
        (None, Some(user)) => Some(user.id),
        _ => None,
    })
}

pub(crate) fn resolve_target(msg: &Message, args: &str) -> Option<(i64, Option<String>, String)> {
    if let Some(reply) = msg.reply_to_message.as_ref() {
        if let Some(user) = reply.from.as_ref() {
            if !user.is_bot {
                return Some((user.id, user.first_name.clone(), args.trim().to_string()));
            }
            // Ответили на сообщение бота: целью должен быть человек из его ссылки,
            // иначе «разбан» применится к самому боту, а участник останется в бане.
            if let Some(id) = linked_user(reply) {
                return Some((id, None, args.trim().to_string()));
            }
        }
    }
    let mut parts = args.trim().splitn(2, char::is_whitespace);
    let id: i64 = parts.next()?.parse().ok()?;
    Some((id, None, parts.next().unwrap_or("").trim().to_string()))
}

async fn add_warn(db: &Db, chat: i64, user: i64, period_secs: i64) -> Result<i64> {
    let now = now_secs();
    if period_secs > 0 {
        // Варны истекают: если с прошлого предупреждения прошёл период, счётчик стартует заново.
        let last: Option<i64> = sqlx::query_scalar(
            "SELECT last_warn_at FROM group_warns WHERE chat_id = ? AND user_id = ?",
        )
        .bind(chat)
        .bind(user)
        .fetch_optional(db)
        .await?;
        if let Some(last) = last {
            if now - last > period_secs {
                sqlx::query("UPDATE group_warns SET count = 0 WHERE chat_id = ? AND user_id = ?")
                    .bind(chat)
                    .bind(user)
                    .execute(db)
                    .await?;
            }
        }
    }
    sqlx::query(
        "INSERT INTO group_warns (chat_id, user_id, count, last_warn_at) VALUES (?, ?, 1, ?)
         ON CONFLICT(chat_id, user_id) DO UPDATE SET count = count + 1, last_warn_at = excluded.last_warn_at",
    )
    .bind(chat)
    .bind(user)
    .bind(now)
    .execute(db)
    .await?;
    let count: i64 = sqlx::query_scalar("SELECT count FROM group_warns WHERE chat_id = ? AND user_id = ?")
        .bind(chat)
        .bind(user)
        .fetch_one(db)
        .await?;
    Ok(count)
}

async fn reset_warns(db: &Db, chat: i64, user: i64) -> Result<()> {
    sqlx::query("DELETE FROM group_warns WHERE chat_id = ? AND user_id = ?")
        .bind(chat)
        .bind(user)
        .execute(db)
        .await?;
    Ok(())
}

const MAX_PURGE: i32 = 1000;
const MAX_DELMSG: i32 = 100;
/// С Premium можно удалять до 1000 сообщений за раз.
const MAX_DELMSG_PREMIUM: i32 = 1000;

/// «тихо» в аргументах: без подтверждения в чат.
fn is_silent(args: &str) -> bool {
    args.split_whitespace().any(|w| w.to_lowercase() == "тихо")
}

/// Удаляет id пакетами по 100. Если пакет не удалился (например, часть сообщений
/// уже нет), повторяет удаление поштучно и игнорирует ошибки по отдельным id.
async fn delete_ids(tg: &TgClient, chat: i64, ids: &[i32]) {
    for chunk in ids.chunks(100) {
        if tg.delete_messages(chat, chunk).await.is_err() {
            for id in chunk {
                let _ = tg.delete_message(chat, *id).await;
            }
        }
    }
}

/// !Пург — удалить всё от отмеченного (ответом) сообщения до команды включительно.
async fn purge(tg: &TgClient, msg: &Message, chat: i64, args: &str) -> Result<()> {
    let Some(start) = msg.reply_to_message.as_ref().map(|r| r.message_id) else {
        tg.send_message(chat, "Ответьте на сообщение, с которого начать чистку: !Пург", None)
            .await?;
        return Ok(());
    };
    if msg.message_id - start > MAX_PURGE {
        tg.send_message(
            chat,
            &format!("За один раз можно удалить не больше {MAX_PURGE} сообщений."),
            None,
        )
        .await?;
        return Ok(());
    }
    let ids: Vec<i32> = (start..=msg.message_id).collect();
    delete_ids(tg, chat, &ids).await;
    if !is_silent(args) {
        tg.send_message(chat, "🧹 Чистка завершена.", None).await?;
    }
    Ok(())
}

/// -Смс {число} — удалить указанное число последних сообщений перед командой.
async fn delete_last(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    chat: i64,
    args: &str,
) -> Result<()> {
    let silent = is_silent(args);
    let first_word = args.split_whitespace().next().unwrap_or("");
    if first_word.parse::<i32>().is_err() {
        // «-Смс» (или «-Смс тихо») ответом: удалить одно отмеченное сообщение.
        if let Some(reply) = msg.reply_to_message.as_ref() {
            tg.delete_message(chat, reply.message_id).await?;
            if !silent {
                tg.send_message(chat, "🧹 Готово.", None).await?;
            }
            return Ok(());
        }
    }
    let premium = match msg.from.as_ref() {
        Some(from) => crate::economy::premium_until(&state.db, from.id).await.unwrap_or(0)
            > now_secs(),
        None => false,
    };
    let max = if premium { MAX_DELMSG_PREMIUM } else { MAX_DELMSG };
    let n: Option<i32> = args
        .split_whitespace()
        .next()
        .and_then(|s| s.parse().ok())
        .filter(|n| (1..=max).contains(n));
    let Some(n) = n else {
        tg.send_message(
            chat,
            &format!("Укажите число от 1 до {max}: -Смс 10. Или ответьте на сообщение, чтобы удалить одно."),
            None,
        )
        .await?;
        return Ok(());
    };
    let first = (msg.message_id - n).max(1);
    let ids: Vec<i32> = (first..=msg.message_id).collect();
    delete_ids(tg, chat, &ids).await;
    if !silent {
        tg.send_message(chat, "🧹 Готово.", None).await?;
    }
    Ok(())
}

/// Команды модерации. false — команда не из этого набора.
pub async fn handle_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    command: &str,
    args: &str,
) -> Result<bool> {
    let known = matches!(
        command,
        "/mute" | "/unmute" | "/ban" | "/unban" | "/kick" | "/kicksilent" | "/warn" | "/antispam"
            | "/addword" | "/delword" | "/words" | "/purge" | "/delmsg" | "/mutes" | "/muticheck"
            | "/blkadd" | "/blkdel" | "/blklist" | "/allow" | "/unallow" | "/fchats_on" | "/fchats_off"
            | "/ftags_on" | "/ftags_off" | "/fbots_on" | "/fbots_off"
    );
    if !known {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(true);
    };
    let chat = msg.chat.id;

    let is_punish = matches!(
        command,
        "/mute" | "/unmute" | "/ban" | "/unban" | "/kick" | "/kicksilent" | "/warn" | "/purge"
            | "/delmsg" | "/mutes" | "/muticheck"
    );
    // Наказания доступны модераторам с рангом (админы Telegram имеют ранг 4).
    // Настройки группы — только администраторам Telegram.
    let admin = if is_punish {
        ranks::effective_rank(tg, state, chat, from.id).await.unwrap_or(0) >= 1
    } else {
        antispam::is_admin(tg, &state.antispam, chat, from.id).await.unwrap_or(false)
    };
    if !admin {
        let text = if is_punish {
            "Эта команда только для модераторов группы."
        } else {
            "Эта команда только для администраторов группы."
        };
        tg.send_message(chat, text, None)
            .await?;
        return Ok(true);
    }

    match command {
        "/antispam" => antispam::show_panel(tg, state, chat).await?,

        "/addword" => {
            let word = args.trim().to_lowercase();
            if word.is_empty() {
                tg.send_message(chat, "Укажите слово: /addword слово", None).await?;
            } else {
                antispam::add_word(&state.db, chat, &word).await?;
                tg.send_message(chat, "Слово добавлено в чёрный список.", None).await?;
            }
        }

        "/delword" => {
            let word = args.trim().to_lowercase();
            let text = if word.is_empty() {
                "Укажите слово: /delword слово"
            } else if antispam::del_word(&state.db, chat, &word).await? {
                "Слово удалено из чёрного списка."
            } else {
                "Такого слова нет в списке."
            };
            tg.send_message(chat, text, None).await?;
        }

        "/words" => {
            let words = antispam::list_words(&state.db, chat).await?;
            let text = if words.is_empty() {
                "Чёрный список пуст. Добавить: /addword слово".to_string()
            } else {
                format!("Слова в чёрном списке:\n{}", words.join(", "))
            };
            tg.send_message(chat, &text, None).await?;
        }

        "/blkadd" | "/blkdel" | "/blklist" | "/allow" | "/unallow" => {
            antispam::domains_command(tg, state, chat, command, args).await?;
        }
        "/fchats_on" | "/fchats_off" | "/ftags_on" | "/ftags_off" | "/fbots_on" | "/fbots_off" => {
            antispam::category_command(tg, state, chat, command).await?;
        }

        "/purge" => purge(tg, msg, chat, args).await?,
        "/delmsg" => delete_last(tg, state, msg, chat, args).await?,
        "/mutes" => show_mutes(tg, state, chat).await?,
        "/muticheck" => check_mute(tg, state, msg, chat, args).await?,
        _ => punish(tg, state, msg, chat, from.id, command, args).await?,
    }
    Ok(true)
}

async fn punish(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    chat: i64,
    caller: i64,
    command: &str,
    args: &str,
) -> Result<()> {
    let Some((target, name, rest)) = resolve_target(msg, args) else {
        tg.send_message(
            chat,
            "Ответьте на сообщение нарушителя или укажите его id. Например: /mute 10м спам",
            None,
        )
        .await?;
        return Ok(());
    };

    let lifting = matches!(command, "/unmute" | "/unban");
    if !lifting {
        if target == caller {
            tg.send_message(chat, "Нельзя наказать самого себя.", None).await?;
            return Ok(());
        }
        if antispam::is_admin(tg, &state.antispam, chat, target).await.unwrap_or(false) {
            tg.send_message(chat, "Нельзя наказать администратора.", None).await?;
            return Ok(());
        }
        let caller_rank = ranks::effective_rank(tg, state, chat, caller).await.unwrap_or(0);
        let target_rank = ranks::effective_rank(tg, state, chat, target).await.unwrap_or(0);
        if target_rank >= caller_rank {
            tg.send_message(chat, "Нельзя наказать модератора с рангом не ниже вашего.", None)
                .await?;
            return Ok(());
        }
    }

    let who = mention(target, name.as_deref());
    let silent = command == "/kicksilent";
    // Причина может быть написана со следующей строки после команды.
    let next_line_reason = msg
        .text
        .as_deref()
        .and_then(|t| t.split_once('\n'))
        .map(|(_, r)| r.trim())
        .filter(|r| !r.is_empty())
        .map(|r| r.to_string());
    match act(
        tg,
        state,
        chat,
        command,
        target,
        &who,
        &rest,
        caller,
        next_line_reason.as_deref(),
    )
    .await
    {
        Ok(text) => {
            if silent {
                // Тихий кик: убираем команду администратора, подтверждение не пишем.
                let _ = tg.delete_message(chat, msg.message_id).await;
            } else {
                tg.send_rich(chat, &text, None).await?;
            }
        }
        Err(e) => {
            tg.send_message(
                chat,
                &format!("Не получилось выполнить: {e}\nПроверьте, что бот — администратор с правом ограничивать и банить участников."),
                None,
            )
            .await?;
        }
    }
    Ok(())
}

async fn act(
    tg: &TgClient,
    state: &AppState,
    chat: i64,
    command: &str,
    target: i64,
    who: &str,
    rest: &str,
    caller: i64,
    next_line: Option<&str>,
) -> Result<String> {
    let now = now_secs();
    match command {
        "/mute" => {
            let settings = warns::mod_settings(&state.db, chat).await?;
            let (secs, reason) = split_duration(rest, settings.default_mute_secs);
            let reason = if reason.is_empty() {
                next_line.unwrap_or("").to_string()
            } else {
                reason
            };
            let until = if secs == 0 { 0 } else { now + secs };
            tg.restrict_member(chat, target, until, false).await?;
            sqlx::query(
                "INSERT OR REPLACE INTO group_mutes (chat_id, user_id, reason, moderator_id, until, created_at)
                 VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(chat)
            .bind(target)
            .bind(&reason)
            .bind(caller)
            .bind(until)
            .bind(now)
            .execute(&state.db)
            .await?;
            Ok(format!("🔇 {who} в муте {}.{}", human(secs), reason_text(&reason)))
        }
        "/unmute" => {
            tg.restrict_member(chat, target, 0, true).await?;
            sqlx::query("DELETE FROM group_mutes WHERE chat_id = ? AND user_id = ?")
                .bind(chat)
                .bind(target)
                .execute(&state.db)
                .await?;
            Ok(format!("🔊 {who} снова может писать."))
        }
        "/ban" => {
            let (secs, reason) = split_duration(rest, 0);
            let reason = if reason.is_empty() {
                next_line.unwrap_or("").to_string()
            } else {
                reason
            };
            let until = if secs == 0 { 0 } else { now + secs };
            tg.ban_member(chat, target, until).await?;
            sqlx::query("INSERT OR REPLACE INTO group_bans (chat_id, user_id, name, reason, created_at, moderator_id) VALUES (?, ?, ?, ?, ?, ?)")
                .bind(chat)
                .bind(target)
                .bind(who.to_string())
                .bind(&reason)
                .bind(now)
                .bind(caller)
                .execute(&state.db)
                .await?;
            Ok(format!("🚫 {who} забанен {}.{}", human(secs), reason_text(&reason)))
        }
        "/unban" => {
            tg.unban_member(chat, target).await?;
            sqlx::query("DELETE FROM group_bans WHERE chat_id = ? AND user_id = ?")
                .bind(chat)
                .bind(target)
                .execute(&state.db)
                .await?;
            Ok(format!("{who} разбанен."))
        }
        "/kick" | "/kicksilent" => {
            tg.ban_member(chat, target, 0).await?;
            tg.unban_member(chat, target).await?;
            Ok(format!("👢 {who} исключён из группы."))
        }
        _ => {
            // /warn: при достижении лимита мут на сутки и сброс счётчика.
            let settings = warns::mod_settings(&state.db, chat).await?;
            let count = add_warn(&state.db, chat, target, settings.warn_period_secs).await?;
            let raw_reason = rest.trim();
            let raw_reason = if raw_reason.is_empty() {
                next_line.unwrap_or("")
            } else {
                raw_reason
            };
            let reason = reason_text(raw_reason);
            if count >= settings.warn_limit {
                reset_warns(&state.db, chat, target).await?;
                let until = now + WARN_MUTE_SECS;
                tg.restrict_member(chat, target, until, false).await?;
                sqlx::query(
                    "INSERT OR REPLACE INTO group_mutes (chat_id, user_id, reason, moderator_id, until, created_at)
                     VALUES (?, ?, ?, ?, ?, ?)",
                )
                .bind(chat)
                .bind(target)
                .bind("автоматический мут за предупреждения")
                .bind(caller)
                .bind(until)
                .bind(now)
                .execute(&state.db)
                .await?;
                Ok(format!(
                    "⚠️ {who}: предупреждение {count} из {}. Мут на сутки.{reason}",
                    settings.warn_limit
                ))
            } else {
                Ok(format!(
                    "⚠️ {who}: предупреждение {count} из {}.{reason}",
                    settings.warn_limit
                ))
            }
        }
    }
}

fn mod_text(show: bool, moderator: i64) -> String {
    if show && moderator > 0 {
        format!("; модер: {moderator}")
    } else {
        String::new()
    }
}

/// /mutes: активные муты, поставленные ботом.
async fn show_mutes(tg: &TgClient, state: &AppState, chat: i64) -> Result<()> {
    let now = now_secs();
    let rows: Vec<(i64, String, i64, i64)> = sqlx::query_as(
        "SELECT user_id, reason, until, moderator_id FROM group_mutes
         WHERE chat_id = ? AND (until = 0 OR until > ?) ORDER BY created_at DESC",
    )
    .bind(chat)
    .bind(now)
    .fetch_all(&state.db)
    .await?;
    let settings = warns::mod_settings(&state.db, chat).await?;
    let text = if rows.is_empty() {
        "Активных мутов от бота нет.".to_string()
    } else {
        let mut lines = vec!["🔇 <b>Активные муты</b>".to_string()];
        for (user, reason, until, moderator) in rows {
            let term = if until == 0 {
                "навсегда".to_string()
            } else {
                human(until - now)
            };
            let reason = if reason.is_empty() {
                "без причины".to_string()
            } else {
                esc(&reason)
            };
            lines.push(format!(
                "• <a href=\"tg://user?id={user}\">участник</a> — {term}; причина: {reason}{}",
                mod_text(settings.show_mod_ids, moderator)
            ));
        }
        lines.join("\n")
    };
    tg.send_rich(chat, &text, None).await?;
    Ok(())
}

/// /muticheck {ссылка}: статус мута участника.
async fn check_mute(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    chat: i64,
    args: &str,
) -> Result<()> {
    let Some((target, name, _)) = resolve_target(msg, args) else {
        tg.send_message(chat, "Ответьте на сообщение участника или укажите его id.", None)
            .await?;
        return Ok(());
    };
    let now = now_secs();
    let row: Option<(String, i64, i64)> = sqlx::query_as(
        "SELECT reason, until, moderator_id FROM group_mutes WHERE chat_id = ? AND user_id = ?",
    )
    .bind(chat)
    .bind(target)
    .fetch_optional(&state.db)
    .await?;
    let settings = warns::mod_settings(&state.db, chat).await?;
    let who = mention(target, name.as_deref());
    let active = row.filter(|(_, until, _)| *until == 0 || *until > now);
    let text = match active {
        Some((reason, 0, moderator)) => {
            let reason = if reason.is_empty() {
                "без причины".to_string()
            } else {
                esc(&reason)
            };
            format!(
                "🔇 {who} в муте навсегда. Причина: {reason}{}",
                mod_text(settings.show_mod_ids, moderator)
            )
        }
        Some((reason, until, moderator)) => {
            let reason = if reason.is_empty() {
                "без причины".to_string()
            } else {
                esc(&reason)
            };
            format!(
                "🔇 {who} в муте ({}). Причина: {reason}{}",
                human(until - now),
                mod_text(settings.show_mod_ids, moderator)
            )
        }
        None => format!("✅ У {who} нет активного мута от бота."),
    };
    tg.send_rich(chat, &text, None).await?;
    Ok(())
}
