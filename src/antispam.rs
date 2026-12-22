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
    pub block_chats: bool,
    pub block_tags: bool,
    pub block_bots: bool,
}

pub async fn load_settings(db: &Db, chat: i64) -> Result<Settings> {
    let row = sqlx::query(
        "SELECT block_links, block_forwards, block_stickers, block_voice, flood_limit,
                block_chats, block_tags, block_bots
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
            block_chats: r.get::<i64, _>("block_chats") != 0,
            block_tags: r.get::<i64, _>("block_tags") != 0,
            block_bots: r.get::<i64, _>("block_bots") != 0,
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

/// true — ссылка-приглашение в другой чат (t.me/+…, t.me/joinchat/…).
fn is_chat_invite_url(url: &str) -> bool {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    for host in ["t.me/", "www.t.me/", "telegram.me/"] {
        if let Some(path) = rest.strip_prefix(host) {
            return path.starts_with('+') || path.starts_with("joinchat");
        }
    }
    false
}

/// Команды категорий фильтра: /fchats_on/off, /ftags_on/off, /fbots_on/off.
pub async fn category_command(
    tg: &TgClient,
    state: &AppState,
    chat: i64,
    command: &str,
) -> Result<()> {
    let (column, label, on) = match command {
        "/fchats_on" => ("block_chats", "фильтр чатов", true),
        "/fchats_off" => ("block_chats", "фильтр чатов", false),
        "/ftags_on" => ("block_tags", "фильтр тегов", true),
        "/ftags_off" => ("block_tags", "фильтр тегов", false),
        "/fbots_on" => ("block_bots", "фильтр ботов", true),
        "/fbots_off" => ("block_bots", "фильтр ботов", false),
        _ => return Ok(()),
    };
    ensure_row(&state.db, chat).await?;
    let sql = format!("UPDATE group_settings SET {column} = ? WHERE chat_id = ?");
    sqlx::query(&sql)
        .bind(if on { 1 } else { 0 })
        .bind(chat)
        .execute(&state.db)
        .await?;
    tg.send_message(
        chat,
        &format!("✅ {label}: {}", if on { "включен" } else { "выключен" }),
        None,
    )
    .await?;
    Ok(())
}

/// Домен из URL в нижнем регистре: без схемы, пути и credentials. None — не URL.
fn url_domain(url: &str) -> Option<String> {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("").trim();
    let host = host.rsplit('@').next().unwrap_or(host).to_lowercase();
    if host.contains('.') && !host.starts_with('.') {
        Some(host)
    } else {
        None
    }
}

/// Нормализует аргумент команды в домен: принимает URL или plain domain.
pub fn normalize_domain(arg: &str) -> Option<String> {
    url_domain(arg.trim())
}

/// true — домен совпадает с записью списка или является её поддоменом.
fn domain_matches(domain: &str, listed: &str) -> bool {
    domain == listed || domain.ends_with(&format!(".{listed}"))
}

fn domains_table(whitelist: bool) -> &'static str {
    if whitelist {
        "group_link_whitelist"
    } else {
        "group_link_blacklist"
    }
}

pub async fn list_domains(db: &Db, chat: i64, whitelist: bool) -> Result<Vec<String>> {
    let sql = format!("SELECT domain FROM {} WHERE chat_id = ? ORDER BY domain", domains_table(whitelist));
    let domains: Vec<String> = sqlx::query_scalar(&sql).bind(chat).fetch_all(db).await?;
    Ok(domains)
}

pub async fn add_domain(db: &Db, chat: i64, domain: &str, whitelist: bool) -> Result<()> {
    let sql = format!(
        "INSERT INTO {} (chat_id, domain) VALUES (?, ?) ON CONFLICT DO NOTHING",
        domains_table(whitelist)
    );
    sqlx::query(&sql).bind(chat).bind(domain).execute(db).await?;
    Ok(())
}

pub async fn del_domain(db: &Db, chat: i64, domain: &str, whitelist: bool) -> Result<bool> {
    let sql = format!("DELETE FROM {} WHERE chat_id = ? AND domain = ?", domains_table(whitelist));
    let res = sqlx::query(&sql).bind(chat).bind(domain).execute(db).await?;
    Ok(res.rows_affected() > 0)
}

/// Команды фильтра ссылок: /blkadd, /blkdel, /blklist, /allow, /unallow.
pub async fn domains_command(
    tg: &TgClient,
    state: &AppState,
    chat: i64,
    command: &str,
    args: &str,
) -> Result<()> {
    let whitelist = matches!(command, "/allow" | "/unallow");
    let list_name = if whitelist {
        "белый список ссылок"
    } else {
        "чёрный список доменов"
    };
    let args = args.trim();
    if command == "/blklist" || args.is_empty() {
        let blocked = list_domains(&state.db, chat, false).await?;
        let allowed = list_domains(&state.db, chat, true).await?;
        let blocked_text = if blocked.is_empty() {
            "пуст".to_string()
        } else {
            blocked.join(", ")
        };
        let allowed_text = if allowed.is_empty() {
            "пуст".to_string()
        } else {
            allowed.join(", ")
        };
        tg.send_message(
            chat,
            &format!("🚫 Чёрный список доменов: {blocked_text}\n✅ Белый список: {allowed_text}"),
            None,
        )
        .await?;
        return Ok(());
    }
    let Some(domain) = normalize_domain(args) else {
        tg.send_message(chat, "Укажите домен или ссылку, например: +Сайты example.com", None)
            .await?;
        return Ok(());
    };
    if matches!(command, "/blkadd" | "/allow") {
        add_domain(&state.db, chat, &domain, whitelist).await?;
        tg.send_message(chat, &format!("✅ {domain} добавлен в {list_name}."), None)
            .await?;
    } else if del_domain(&state.db, chat, &domain, whitelist).await? {
        tg.send_message(chat, &format!("✅ {domain} удалён из {list_name}."), None)
            .await?;
    } else {
        tg.send_message(chat, &format!("Такого домена нет в {list_name}."), None)
            .await?;
    }
    Ok(())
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
    let chat = msg.chat.id;
    let settings = load_settings(&state.db, chat).await?;
    if from.is_bot {
        // Фильтр ботов: сообщения других ботов удаляются, иначе ботов не трогаем.
        if settings.block_bots {
            let _ = tg.delete_message(chat, msg.message_id).await;
            return Ok(true);
        }
        return Ok(false);
    }
    let words = list_words(&state.db, chat).await?;
    let blocked_domains = list_domains(&state.db, chat, false).await?;
    let active = settings.links
        || settings.forwards
        || settings.stickers
        || settings.voice
        || settings.flood_limit > 0
        || !words.is_empty()
        || !blocked_domains.is_empty()
        || settings.block_chats
        || settings.block_tags;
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

    // Фильтр конкретных доменов: чёрный список с исключениями из белого списка.
    let mut bad_domain = false;
    if !blocked_domains.is_empty() {
        let whitelist = list_domains(&state.db, chat, true).await?;
        let domains: Vec<String> = msg
            .entities
            .iter()
            .chain(msg.caption_entities.iter())
            .filter_map(|e| e.url.as_deref().and_then(url_domain))
            .collect();
        bad_domain = domains.iter().any(|domain| {
            blocked_domains.iter().any(|d| domain_matches(domain, d))
                && !whitelist.iter().any(|d| domain_matches(domain, d))
        });
    }

    // Категории фильтра: ссылки-приглашения в другие чаты и теги/упоминания.
    let mut bad_category = false;
    if settings.block_chats || settings.block_tags {
        for e in msg.entities.iter().chain(msg.caption_entities.iter()) {
            if settings.block_tags && matches!(e.kind.as_str(), "mention" | "text_mention" | "hashtag") {
                bad_category = true;
                break;
            }
            if settings.block_chats {
                if let Some(url) = e.url.as_deref() {
                    if is_chat_invite_url(url) {
                        bad_category = true;
                        break;
                    }
                }
            }
        }
    }

    let violation = (settings.links && has_link)
        || (settings.forwards && msg.forward_origin.is_some())
        || (settings.stickers && msg.sticker.is_some())
        || (settings.voice && msg.voice.is_some())
        || bad_word
        || bad_domain
        || bad_category;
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
    let text = "<b>🛡 Антиспам Крабика</b>\n\nНажмите кнопку, чтобы включить или выключить фильтр. Администраторы группы фильтрам не подчиняются.\n\nСлова: <code>/addword</code>, <code>/delword</code>, <code>/words</code>\nНаказания: ответьте на сообщение командой <code>/mute</code>, <code>/ban</code>, <code>/kick</code> или <code>/warn</code>.".to_string();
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
