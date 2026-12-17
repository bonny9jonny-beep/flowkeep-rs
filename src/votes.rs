//! Голосование за наказание участника группы: /vote kick|ban|mute (ответом на сообщение или с @ником).
//! Нужно 3 голоса «за», тогда наказание выполняет бот. Голосование живёт 3 минуты.
//! Против модераторов и администраторов голосовать нельзя.

use std::{
    collections::{HashMap, HashSet},
    sync::{Mutex, MutexGuard, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::Result;
use serde_json::{json, Value};

use crate::{
    moderation, ranks,
    telegram::{CallbackQuery, Message, TgClient},
    AppState,
};

/// Сколько голосов «за» нужно, чтобы наказать.
const NEED: usize = 3;
/// Голосование живёт столько секунд.
const WINDOW_SECS: i64 = 180;
/// Мут по голосованию — на час.
const MUTE_SECS: i64 = 3600;

#[derive(Clone, Copy)]
enum Kind {
    Kick,
    Ban,
    Mute,
}

struct Vote {
    kind: Kind,
    target: i64,
    target_name: String,
    yes: HashSet<i64>,
    no: HashSet<i64>,
    deadline: i64,
}

fn store() -> MutexGuard<'static, HashMap<(i64, i32), Vote>> {
    static STORE: OnceLock<Mutex<HashMap<(i64, i32), Vote>>> = OnceLock::new();
    STORE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn verb(kind: Kind) -> &'static str {
    match kind {
        Kind::Kick => "исключить",
        Kind::Ban => "забанить",
        Kind::Mute => "дать мут на час",
    }
}

fn vote_text(kind: Kind, who: &str, yes: usize, no: usize) -> String {
    format!(
        "🗳 Голосование: {} {who}?\nЗа: {yes} · Против: {no}. Нужно {NEED} голоса «за», окно 3 минуты.",
        verb(kind)
    )
}

fn vote_markup() -> Value {
    json!({ "inline_keyboard": [[
        { "text": "✅ За", "callback_data": "vt:y" },
        { "text": "❌ Против", "callback_data": "vt:n" }
    ]]})
}

fn no_markup() -> Value {
    json!({ "inline_keyboard": [] })
}

/// /vote kick|ban|mute — открывает голосование. Для других команд возвращает false.
pub async fn handle_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    command: &str,
    args: &str,
) -> Result<bool> {
    if command != "/vote" {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(true);
    };
    let chat = msg.chat.id;

    let mut parts = args.trim().splitn(2, ' ');
    let kind = match parts.next().unwrap_or("") {
        "kick" | "кик" => Kind::Kick,
        "ban" | "бан" => Kind::Ban,
        "mute" | "мут" => Kind::Mute,
        _ => {
            tg.send_message(chat, "Формат: /vote kick|ban|mute (ответом на сообщение или с @ником)", None)
                .await?;
            return Ok(true);
        }
    };
    let rest = parts.next().unwrap_or("");

    let Some((target, _, who)) = moderation::resolve_target(msg, rest) else {
        tg.send_message(chat, "Укажите участника: ответом на его сообщение или с @ником.", None)
            .await?;
        return Ok(true);
    };
    if target == from.id {
        tg.send_message(chat, "Нельзя голосовать против себя.", None).await?;
        return Ok(true);
    }
    if ranks::effective_rank(tg, state, chat, target).await.unwrap_or(0) >= 1 {
        tg.send_message(chat, "Против модераторов и администраторов голосовать нельзя.", None)
            .await?;
        return Ok(true);
    }

    // Инициатор голосует «за» сам.
    let sent = tg
        .send_rich(chat, &vote_text(kind, &who, 1, 0), Some(vote_markup()))
        .await?;
    let mut yes = HashSet::new();
    yes.insert(from.id);
    store().insert(
        (chat, sent.message_id),
        Vote {
            kind,
            target,
            target_name: who,
            yes,
            no: HashSet::new(),
            deadline: now_secs() + WINDOW_SECS,
        },
    );
    Ok(true)
}

/// Исход обработки голоса, решается под замком, ответы отправляются после.
enum Out {
    Missing,
    Closed(&'static str),
    Alert(&'static str),
    Update(String),
    Done(Kind, i64, String),
}

/// Кнопки «За» и «Против» под сообщением голосования.
pub async fn handle_callback(tg: &TgClient, state: &AppState, cq: CallbackQuery) -> Result<()> {
    let Some(msg) = cq.message.as_ref() else {
        return tg.answer_callback(&cq.id, "Сообщение недоступно").await;
    };
    let (chat, mid) = (msg.chat.id, msg.message_id);
    let key = (chat, mid);
    let voter = cq.from.id;
    let yes_vote = cq.data.as_deref() == Some("vt:y");
    let now = now_secs();

    let out = {
        let mut map = store();
        match map.get_mut(&key) {
            None => Out::Missing,
            Some(v) if now > v.deadline => {
                map.remove(&key);
                Out::Closed("Время голосования истекло")
            }
            Some(v) if voter == v.target => Out::Alert("Нельзя голосовать за себя"),
            Some(v) => {
                if yes_vote {
                    v.no.remove(&voter);
                    v.yes.insert(voter);
                } else {
                    v.yes.remove(&voter);
                    v.no.insert(voter);
                }
                if v.yes.len() >= NEED {
                    let done = Out::Done(v.kind, v.target, v.target_name.clone());
                    map.remove(&key);
                    done
                } else if v.no.len() >= NEED {
                    map.remove(&key);
                    Out::Closed("Голосование отклонено")
                } else {
                    Out::Update(vote_text(v.kind, &v.target_name, v.yes.len(), v.no.len()))
                }
            }
        }
    };

    match out {
        Out::Missing => tg.answer_callback(&cq.id, "Голосование не найдено").await,
        Out::Alert(t) => tg.answer_callback(&cq.id, t).await,
        Out::Closed(t) => {
            tg.answer_callback(&cq.id, t).await?;
            tg.edit_rich(chat, mid, &format!("🗳 {t}."), Some(no_markup())).await
        }
        Out::Update(text) => {
            tg.answer_callback(&cq.id, "Голос учтён").await?;
            tg.edit_rich(chat, mid, &text, Some(vote_markup())).await
        }
        Out::Done(kind, target, who) => {
            tg.answer_callback(&cq.id, "Голосование принято").await?;
            let result = match execute(tg, state, chat, kind, target, &who).await {
                Ok(t) => t,
                Err(e) => format!("Не удалось выполнить: {e}. Проверьте права бота."),
            };
            tg.edit_rich(chat, mid, &result, Some(no_markup())).await
        }
    }
}

async fn execute(tg: &TgClient, state: &AppState, chat: i64, kind: Kind, target: i64, who: &str) -> Result<String> {
    match kind {
        Kind::Kick => {
            tg.ban_member(chat, target, 0).await?;
            tg.unban_member(chat, target).await?;
            Ok(format!("👢 По голосованию {who} исключён из группы."))
        }
        Kind::Ban => {
            tg.ban_member(chat, target, 0).await?;
            sqlx::query("INSERT OR REPLACE INTO group_bans (chat_id, user_id, name, reason, created_at) VALUES (?, ?, ?, ?, ?)")
                .bind(chat)
                .bind(target)
                .bind(who.to_string())
                .bind("голосование")
                .bind(now_secs())
                .execute(&state.db)
                .await?;
            Ok(format!("🚫 По голосованию {who} забанен."))
        }
        Kind::Mute => {
            tg.restrict_member(chat, target, now_secs() + MUTE_SECS, false).await?;
            Ok(format!("🔇 По голосованию {who} в муте на час."))
        }
    }
}
