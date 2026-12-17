//! Команды администраторов группы: /mute, /unmute, /ban, /unban, /kick, /warn,
//! /kicksilent, /purge, /delmsg, /antispam, /addword, /delword, /words.
//! Работает ответом на сообщение или по id.
//! Время: 10м, 2ч, 3д, 1н или «навсегда».

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;

use crate::{antispam, db::Db, ranks, telegram::{Message, TgClient}, AppState};

const WARN_LIMIT: i64 = 3;
const WARN_MUTE_SECS: i64 = 86_400;
const DEFAULT_MUTE_SECS: i64 = 3_600;

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub(crate) fn mention(id: i64, name: Option<&str>) -> String {
    format!("<a href=\"tg://user?id={id}\">{}</a>", esc(name.unwrap_or("игрок")))
}

/// «10м» → 600, «2ч» → 7200, «навсегда» → 0. None — не время.
fn parse_duration(token: &str) -> Option<i64> {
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
fn human(secs: i64) -> String {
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

async fn add_warn(db: &Db, chat: i64, user: i64) -> Result<i64> {
    sqlx::query(
        "INSERT INTO group_warns (chat_id, user_id, count) VALUES (?, ?, 1)
         ON CONFLICT(chat_id, user_id) DO UPDATE SET count = count + 1",
    )
    .bind(chat)
    .bind(user)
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
async fn delete_last(tg: &TgClient, msg: &Message, chat: i64, args: &str) -> Result<()> {
    let n: Option<i32> = args
        .split_whitespace()
        .next()
        .and_then(|s| s.parse().ok())
        .filter(|n| (1..=MAX_DELMSG).contains(n));
    let Some(n) = n else {
        tg.send_message(chat, &format!("Укажите число от 1 до {MAX_DELMSG}: -Смс 10"), None)
            .await?;
        return Ok(());
    };
    let first = (msg.message_id - n).max(1);
    let ids: Vec<i32> = (first..=msg.message_id).collect();
    delete_ids(tg, chat, &ids).await;
    if !is_silent(args) {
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
            | "/addword" | "/delword" | "/words" | "/purge" | "/delmsg"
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
        "/mute" | "/unmute" | "/ban" | "/unban" | "/kick" | "/kicksilent" | "/warn" | "/purge" | "/delmsg"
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

        "/purge" => purge(tg, msg, chat, args).await?,
        "/delmsg" => delete_last(tg, msg, chat, args).await?,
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
    match act(tg, state, chat, command, target, &who, &rest).await {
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
) -> Result<String> {
    let now = now_secs();
    match command {
        "/mute" => {
            let (secs, reason) = split_duration(rest, DEFAULT_MUTE_SECS);
            let until = if secs == 0 { 0 } else { now + secs };
            tg.restrict_member(chat, target, until, false).await?;
            Ok(format!("🔇 {who} в муте {}.{}", human(secs), reason_text(&reason)))
        }
        "/unmute" => {
            tg.restrict_member(chat, target, 0, true).await?;
            Ok(format!("🔊 {who} снова может писать."))
        }
        "/ban" => {
            let (secs, reason) = split_duration(rest, 0);
            let until = if secs == 0 { 0 } else { now + secs };
            tg.ban_member(chat, target, until).await?;
            sqlx::query("INSERT OR REPLACE INTO group_bans (chat_id, user_id, name, reason, created_at) VALUES (?, ?, ?, ?, ?)")
                .bind(chat)
                .bind(target)
                .bind(who.to_string())
                .bind(reason.to_string())
                .bind(now)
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
            // /warn: на третьем предупреждении мут на сутки и сброс счётчика.
            let count = add_warn(&state.db, chat, target).await?;
            let reason = reason_text(rest.trim());
            if count >= WARN_LIMIT {
                reset_warns(&state.db, chat, target).await?;
                tg.restrict_member(chat, target, now + WARN_MUTE_SECS, false).await?;
                Ok(format!("⚠️ {who}: предупреждение {count} из {WARN_LIMIT}. Мут на сутки.{reason}"))
            } else {
                Ok(format!("⚠️ {who}: предупреждение {count} из {WARN_LIMIT}.{reason}"))
            }
        }
    }
}
