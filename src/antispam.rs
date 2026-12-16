//! Антиспам для групп: ссылки, пересылки, стикеры, голосовые, флуд, чёрный список слов.
//! Администраторы группы фильтрам не подчиняются. Настройка: /antispam (кнопки),
//! /addword, /delword, /words. Боту нужны права админа: удалять сообщения и ограничивать.

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::Result;
use serde_json::{json, Value};
use sqlx::Row;

use crate::{
    db::Db,
    telegram::{CallbackQuery, Message, TgClient},
    AppState,
};

const FLOOD_WINDOW_SECS: i64 = 10;
const FLOOD_MUTE_SECS: i64 = 600;
const ADMIN_CACHE_SECS: i64 = 60;

/// Память между сообщениями: кэш прав администраторов и счётчики флуда.
#[derive(Default)]
pub struct Runtime {
    admins: Mutex<HashMap<(i64, i64), (bool, i64)>>,
    flood: Mutex<HashMap<(i64, i64), Vec<i64>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[derive(Clone, Default)]
pub struct Settings {
    pub links: bool,
    pub forwards: bool,
    pub stickers: bool,
    pub voice: bool,
    pub flood_limit: i64,
}

pub async fn load_settings(db: &Db, chat: i64) -> Result<Settings> {
    let row = sqlx::query(
        "SELECT block_links, block_forwards, block_stickers, block_voice, flood_limit
         FROM group_settings WHERE chat_id = ?",
    )
    .bind(chat)
    .fetch_optional(db)
    .await?;
    Ok(match row {
        Some(r) => Settings {
            links: r.get::<i64, _>("block_links") != 0,
            forwards: r.get::<i64, _>("block_forwards") != 0,
            stickers: r.get::<i64, _>("block_stickers") != 0,
            voice: r.get::<i64, _>("block_voice") != 0,
            flood_limit: r.get::<i64, _>("flood_limit"),
        },
        None => Settings::default(),
    })
}

async fn ensure_row(db: &Db, chat: i64) -> Result<()> {
    sqlx::query("INSERT INTO group_settings (chat_id) VALUES (?) ON CONFLICT(chat_id) DO NOTHING")
        .bind(chat)
        .execute(db)
        .await?;
    Ok(())
}

/// Переключает фильтр. Имя колонки берётся только из белого списка ниже.
async fn toggle(db: &Db, chat: i64, column: &str) -> Result<()> {
    ensure_row(db, chat).await?;
    let sql = format!("UPDATE group_settings SET {column} = 1 - {column} WHERE chat_id = ?");
    sqlx::query(&sql).bind(chat).execute(db).await?;
    Ok(())
}

/// Лимит флуда по кругу: выкл → 5 → 10 → 20 → выкл.
async fn cycle_flood(db: &Db, chat: i64, current: i64) -> Result<()> {
    ensure_row(db, chat).await?;
    let next = match current {
        0 => 5,
        5 => 10,
        10 => 20,
        _ => 0,
    };
    sqlx::query("UPDATE group_settings SET flood_limit = ? WHERE chat_id = ?")
        .bind(next)
        .bind(chat)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn add_word(db: &Db, chat: i64, word: &str) -> Result<()> {
    sqlx::query("INSERT INTO group_blacklist (chat_id, word) VALUES (?, ?) ON CONFLICT DO NOTHING")
        .bind(chat)
        .bind(word)
        .execute(db)
        .await?;
    Ok(())
}

/// false — такого слова не было.
pub async fn del_word(db: &Db, chat: i64, word: &str) -> Result<bool> {
    let res = sqlx::query("DELETE FROM group_blacklist WHERE chat_id = ? AND word = ?")
        .bind(chat)
        .bind(word)
        .execute(db)
        .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn list_words(db: &Db, chat: i64) -> Result<Vec<String>> {
    let words: Vec<String> =
        sqlx::query_scalar("SELECT word FROM group_blacklist WHERE chat_id = ? ORDER BY word")
            .bind(chat)
            .fetch_all(db)
            .await?;
    Ok(words)
}

/// Администратор или создатель группы. Ответ кэшируется на минуту.
pub async fn is_admin(tg: &TgClient, rt: &Runtime, chat: i64, user: i64) -> Result<bool> {
    let now = now_secs();
    let cached = lock(&rt.admins).get(&(chat, user)).copied();
    if let Some((value, at)) = cached {
        if now - at < ADMIN_CACHE_SECS {
            return Ok(value);
        }
    }
    let status = tg.chat_member_status(chat, user).await?;
    let value = status == "creator" || status == "administrator";
    lock(&rt.admins).insert((chat, user), (value, now));
    Ok(value)
}

/// true — за последние 10 секунд пользователь превысил лимит сообщений.
fn flood_hit(rt: &Runtime, chat: i64, user: i64, now: i64, limit: i64) -> bool {
    let mut map = lock(&rt.flood);
    if map.len() > 5_000 {
        map.clear();
    }
    let times = map.entry((chat, user)).or_default();
    times.push(now);
    times.retain(|t| now - *t < FLOOD_WINDOW_SECS);
    if times.len() as i64 > limit {
        times.clear();
        return true;
    }
    false
}

/// Проверка сообщения из группы. true — сообщение нарушило правила и удалено.
pub async fn check(tg: &TgClient, state: &AppState, msg: &Message) -> Result<bool> {
    let Some(from) = msg.from.as_ref() else {
        return Ok(false);
    };
    if from.is_bot {
        return Ok(false);
    }
    let chat = msg.chat.id;
    let settings = load_settings(&state.db, chat).await?;
    let words = list_words(&state.db, chat).await?;
    let active = settings.links
        || settings.forwards
        || settings.stickers
        || settings.voice
        || settings.flood_limit > 0
        || !words.is_empty();
    if !active {
        return Ok(false);
    }
    // Если не удалось узнать статус, считаем человека админом и ничего не трогаем.
    if is_admin(tg, &state.antispam, chat, from.id).await.unwrap_or(true) {
        return Ok(false);
    }

    let text_lower = msg
        .text
        .as_deref()
        .or(msg.caption.as_deref())
        .unwrap_or("")
        .to_lowercase();
    let has_link = msg
        .entities
        .iter()
        .chain(msg.caption_entities.iter())
        .any(|e| e.kind == "url" || e.kind == "text_link");
    let bad_word = !text_lower.is_empty() && words.iter().any(|w| text_lower.contains(w.as_str()));

    let violation = (settings.links && has_link)
        || (settings.forwards && msg.forward_origin.is_some())
        || (settings.stickers && msg.sticker.is_some())
        || (settings.voice && msg.voice.is_some())
        || bad_word;
    if violation {
        let _ = tg.delete_message(chat, msg.message_id).await;
        return Ok(true);
    }

    if settings.flood_limit > 0 && flood_hit(&state.antispam, chat, from.id, msg.date, settings.flood_limit) {
        let _ = tg.delete_message(chat, msg.message_id).await;
        if tg
            .restrict_member(chat, from.id, msg.date + FLOOD_MUTE_SECS, false)
            .await
            .is_ok()
        {
            let name = esc(from.first_name.as_deref().unwrap_or("игрок"));
            let text = format!(
                "🔇 <a href=\"tg://user?id={}\">{name}</a> помолчит 10 минут: слишком много сообщений подряд.",
                from.id
            );
            let _ = tg.send_rich(chat, &text, None).await;
        }
        return Ok(true);
    }
    Ok(false)
}

fn mark(on: bool) -> &'static str {
    if on {
        "✅"
    } else {
        "❌"
    }
}

fn panel(s: &Settings) -> (String, Value) {
    let flood = if s.flood_limit > 0 {
        format!("не больше {} сообщений за 10 секунд", s.flood_limit)
    } else {
        "выкл".to_string()
    };
    let text = "<b>🛡 Антиспам FlowKeep</b>\n\nНажмите кнопку, чтобы включить или выключить фильтр. Администраторы группы фильтрам не подчиняются.\n\nСлова: <code>/addword</code>, <code>/delword</code>, <code>/words</code>\nНаказания: ответьте на сообщение командой <code>/mute</code>, <code>/ban</code>, <code>/kick</code> или <code>/warn</code>.".to_string();
    let markup = json!({ "inline_keyboard": [
        [
            { "text": format!("{} Ссылки", mark(s.links)), "callback_data": "as:links" },
            { "text": format!("{} Пересылки", mark(s.forwards)), "callback_data": "as:fwd" }
        ],
        [
            { "text": format!("{} Стикеры", mark(s.stickers)), "callback_data": "as:stk" },
            { "text": format!("{} Голосовые", mark(s.voice)), "callback_data": "as:voice" }
        ],
        [
            { "text": format!("🌊 Флуд: {flood}"), "callback_data": "as:flood" }
        ]
    ]});
    (text, markup)
}

pub async fn show_panel(tg: &TgClient, state: &AppState, chat: i64) -> Result<()> {
    let settings = load_settings(&state.db, chat).await?;
    let (text, markup) = panel(&settings);
    tg.send_rich(chat, &text, Some(markup)).await?;
    Ok(())
}

/// Кнопки панели: as:links, as:fwd, as:stk, as:voice, as:flood. Только для администраторов.
pub async fn handle_callback(tg: &TgClient, state: &AppState, cq: CallbackQuery) -> Result<()> {
    let Some(msg) = cq.message.as_ref() else {
        return tg.answer_callback(&cq.id, "Сообщение недоступно").await;
    };
    let chat = msg.chat.id;
    let admin = is_admin(tg, &state.antispam, chat, cq.from.id).await.unwrap_or(false);
    if !admin {
        return tg.answer_callback(&cq.id, "Только для администраторов").await;
    }

    let data = cq.data.clone().unwrap_or_default();
    match data.strip_prefix("as:").unwrap_or("") {
        "links" => toggle(&state.db, chat, "block_links").await?,
        "fwd" => toggle(&state.db, chat, "block_forwards").await?,
        "stk" => toggle(&state.db, chat, "block_stickers").await?,
        "voice" => toggle(&state.db, chat, "block_voice").await?,
        "flood" => {
            let current = load_settings(&state.db, chat).await?.flood_limit;
            cycle_flood(&state.db, chat, current).await?;
        }
        _ => return tg.answer_callback(&cq.id, "Неизвестная кнопка").await,
    }
    tg.answer_callback(&cq.id, "Готово").await?;
    let settings = load_settings(&state.db, chat).await?;
    let (text, markup) = panel(&settings);
    tg.edit_rich(chat, msg.message_id, &text, Some(markup)).await
}
