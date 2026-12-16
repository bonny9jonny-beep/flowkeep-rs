use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use tracing::{info, warn};

use crate::{
    calc, db,
    error::AppError,
    handlers::private::load_user_key,
    llm::{AI_SYSTEM_PROMPT, SCAM_SYSTEM_PROMPT},
    telegram::{BusinessConnection, DeletedBusinessMessages, Message, TgClient},
    AppState,
};

/// Сколько дней хранить входящие сообщения для пересылки удалённых.
const KEEP_DAYS: i64 = 7;
const MODE_CLONE: &str = "clone";
const MODE_MUTE: &str = "mute";

pub async fn handle_connection(state: &AppState, conn: BusinessConnection) -> Result<()> {
    let user_id = conn.user.id;
    db::ensure_user(&state.db, user_id).await?;
    db::upsert_business_connection(
        &state.db,
        &conn.id,
        user_id,
        conn.user_chat_id,
        conn.is_enabled,
        conn.can_reply(),
    )
    .await?;
    info!(bc_id = %conn.id, enabled = conn.is_enabled, "business connection обновлён");
    Ok(())
}

pub async fn handle_message(tg: &TgClient, state: &AppState, msg: Message) -> Result<()> {
    let Some(bc_id) = msg.business_connection_id.clone() else {
        return Ok(());
    };
    let Some(conn) = db::get_business_connection(&state.db, &bc_id).await? else {
        warn!(bc_id = %bc_id, "сообщение от неизвестного бизнес-подключения");
        return Ok(());
    };
    if conn.is_enabled == 0 {
        return Ok(());
    }
    if msg.from.as_ref().map(|u| u.is_bot).unwrap_or(false) {
        return Ok(());
    }
    let Some((kind, file_id, body)) = content(&msg) else {
        return Ok(());
    };

    let sender_id = msg.from.as_ref().map(|u| u.id);
    let is_from_owner = sender_id == Some(conn.user_id);
    let from_name = msg
        .from
        .as_ref()
        .and_then(|u| u.first_name.clone())
        .unwrap_or_default();

    // Текст для анализа (.scam, .ai) и полная копия для пересылки удалённых.
    db::save_message(
        &state.db,
        &bc_id,
        msg.chat.id,
        msg.message_id,
        sender_id,
        is_from_owner,
        &body,
        msg.date,
    )
    .await?;
    db::save_bc_message(
        &state.db,
        &bc_id,
        msg.chat.id,
        msg.message_id,
        sender_id,
        &from_name,
        &kind,
        file_id.as_deref(),
        &body,
        msg.date,
    )
    .await?;
    db::delete_old_bc_messages(&state.db, now_secs() - KEEP_DAYS * 86_400).await?;

    if !is_from_owner {
        return handle_incoming(tg, state, &bc_id, &msg).await;
    }
    if kind != "text" {
        return Ok(());
    }
    dispatch_owner_command(tg, state, &msg, &conn, body.trim()).await
}

/// Сообщение собеседника: мут удаляет его, клон копирует обратно в чат.
async fn handle_incoming(tg: &TgClient, state: &AppState, bc_id: &str, msg: &Message) -> Result<()> {
    let chat = msg.chat.id;
    if db::has_chat_mode(&state.db, bc_id, chat, MODE_MUTE).await? {
        if let Err(e) = tg.delete_business_messages(bc_id, &[msg.message_id]).await {
            warn!(error = %e, "мут: не удалось удалить сообщение");
        }
        return Ok(());
    }
    if db::has_chat_mode(&state.db, bc_id, chat, MODE_CLONE).await? {
        if let Err(e) = tg.copy_message(chat, chat, msg.message_id, bc_id).await {
            warn!(error = %e, "клон: не удалось скопировать сообщение");
        }
    }
    Ok(())
}

/// Команды владельца в бизнес-чате.
async fn dispatch_owner_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    conn: &db::BusinessConnectionRow,
    text: &str,
) -> Result<()> {
    let bc = conn.business_connection_id.as_str();
    let chat = msg.chat.id;
    match text {
        ".clone" => {
            db::set_chat_mode(&state.db, bc, chat, MODE_CLONE, true).await?;
            reply(tg, conn, chat, "Клон включён: сообщения собеседника копируются в этот чат.").await
        }
        ".unclone" => {
            db::set_chat_mode(&state.db, bc, chat, MODE_CLONE, false).await?;
            reply(tg, conn, chat, "Клон выключен.").await
        }
        ".mute" => {
            db::set_chat_mode(&state.db, bc, chat, MODE_MUTE, true).await?;
            reply(tg, conn, chat, "Мут включён: сообщения собеседника удаляются сразу.").await
        }
        ".unmute" => {
            db::set_chat_mode(&state.db, bc, chat, MODE_MUTE, false).await?;
            reply(tg, conn, chat, "Мут выключен.").await
        }
        _ => {
            if text.starts_with(".scam") {
                handle_scam(tg, state, msg, conn).await
            } else if let Some(expr) = text.strip_prefix(".calc") {
                handle_calc(tg, conn, msg, expr.trim()).await
            } else if let Some(query) = text.strip_prefix(".ai ") {
                handle_ai(tg, state, msg, conn, query.trim()).await
            } else {
                Ok(())
            }
        }
    }
}

/// Удалённые сообщения собеседника приходят владельцу в личку с ботом.
pub async fn handle_deleted(tg: &TgClient, state: &AppState, del: DeletedBusinessMessages) -> Result<()> {
    let bc_id = del.business_connection_id.clone();
    let Some(conn) = db::get_business_connection(&state.db, &bc_id).await? else {
        return Ok(());
    };
    if conn.is_enabled == 0 {
        return Ok(());
    }
    // Удаления, которые сделал мут, не показываем.
    if db::has_chat_mode(&state.db, &bc_id, del.chat.id, MODE_MUTE).await? {
        return Ok(());
    }

    for message_id in del.message_ids {
        // Сообщения, пришедшие до подключения бота, не сохранены и не пересылаются.
        let Some(row) = db::get_bc_message(&state.db, &bc_id, del.chat.id, message_id).await? else {
            continue;
        };
        // Свои удаления владельца не пересылаем.
        if row.from_id == Some(conn.user_id) {
            continue;
        }
        let who = if row.from_name.is_empty() {
            "собеседник".to_string()
        } else {
            row.from_name.clone()
        };
        let head = format!("🗑 Удалено сообщение\nОт: {who}");

        let result = match row.file_id.as_deref() {
            Some(fid) if row.kind != "text" => {
                let caption = if row.text.is_empty() {
                    head
                } else {
                    format!("{head}\n\n{}", row.text)
                };
                tg.send_file(conn.owner_chat_id, &row.kind, fid, &caption, None).await
            }
            _ => {
                tg.send_message(conn.owner_chat_id, &format!("{head}\n\n{}", row.text), None)
                    .await
            }
        };
        if let Err(e) = result {
            warn!(error = %e, "не удалось переслать удалённое сообщение");
        }
    }
    Ok(())
}

pub async fn handle_edited(state: &AppState, msg: Message) -> Result<()> {
    let Some(bc_id) = msg.business_connection_id.clone() else {
        return Ok(());
    };
    let Some(conn) = db::get_business_connection(&state.db, &bc_id).await? else {
        return Ok(());
    };
    let Some(text) = msg.text.clone() else {
        return Ok(());
    };
    let sender_id = msg.from.as_ref().map(|u| u.id);

    db::save_message(
        &state.db,
        &bc_id,
        msg.chat.id,
        msg.message_id,
        sender_id,
        sender_id == Some(conn.user_id),
        &text,
        msg.date,
    )
    .await?;
    Ok(())
}

/// Тип, file_id и текст (или подпись) входящего сообщения. None — сообщение без содержимого.
fn content(msg: &Message) -> Option<(String, Option<String>, String)> {
    if let Some((kind, file_id)) = msg.media() {
        let caption = msg.caption.clone().unwrap_or_default();
        return Some((kind.to_string(), Some(file_id), caption));
    }
    msg.text.clone().map(|t| ("text".to_string(), None, t))
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

async fn handle_calc(
    tg: &TgClient,
    conn: &db::BusinessConnectionRow,
    msg: &Message,
    expr: &str,
) -> Result<()> {
    let out = if expr.is_empty() {
        "Формат: .calc 2+3*4".to_string()
    } else {
        match calc::evaluate(expr) {
            Ok(v) => format!("{expr} = {}", calc::format_number(v)),
            Err(e) => format!("Не получилось посчитать: {e}"),
        }
    };
    reply(tg, conn, msg.chat.id, &out).await
}

async fn handle_scam(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    conn: &db::BusinessConnectionRow,
) -> Result<()> {
    let key = match load_user_key(state, conn.user_id).await {
        Ok(k) => k,
        Err(AppError::MissingApiKey) => {
            return reply(tg, conn, msg.chat.id, "Ключ Gemini не задан. Добавьте его в личке с ботом командой /set_key.").await;
        }
        Err(e) => return Err(e.into()),
    };

    let history = db::last_messages(
        &state.db,
        &conn.business_connection_id,
        msg.chat.id,
        state.history_limit,
    )
    .await?;
    let prompt = format!("Переписка для анализа:\n<<<\n{}\n>>>", render_transcript(&history));

    let verdict = match state.llm.generate(&key, Some(SCAM_SYSTEM_PROMPT), &prompt).await {
        Ok(v) => v,
        Err(e) => {
            warn!(error = %e, "запрос к Gemini (.scam) не удался");
            format!("Не получилось проанализировать переписку: {e}")
        }
    };
    reply(tg, conn, msg.chat.id, &verdict).await
}

async fn handle_ai(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    conn: &db::BusinessConnectionRow,
    query: &str,
) -> Result<()> {
    if query.is_empty() {
        return reply(tg, conn, msg.chat.id, "Формат: .ai <запрос>").await;
    }
    let key = match load_user_key(state, conn.user_id).await {
        Ok(k) => k,
        Err(AppError::MissingApiKey) => {
            return reply(tg, conn, msg.chat.id, "Ключ Gemini не задан. Добавьте его в личке с ботом командой /set_key.").await;
        }
        Err(e) => return Err(e.into()),
    };

    let history = db::last_messages(
        &state.db,
        &conn.business_connection_id,
        msg.chat.id,
        state.history_limit,
    )
    .await?;
    let prompt = format!(
        "Переписка:\n<<<\n{}\n>>>\n\nЗапрос владельца: {query}",
        render_transcript(&history)
    );

    let answer = match state.llm.generate(&key, Some(AI_SYSTEM_PROMPT), &prompt).await {
        Ok(v) => v,
        Err(e) => format!("Не получилось ответить: {e}"),
    };
    reply(tg, conn, msg.chat.id, &answer).await
}

async fn reply(
    tg: &TgClient,
    conn: &db::BusinessConnectionRow,
    chat_id: i64,
    text: &str,
) -> Result<()> {
    if conn.can_reply == 0 {
        return tg.send_message(conn.owner_chat_id, text, None).await;
    }
    tg.send_message(chat_id, text, Some(&conn.business_connection_id)).await
}

fn render_transcript(rows: &[db::HistoryRow]) -> String {
    rows.iter()
        .map(|r| {
            let who = if r.is_from_owner != 0 { "Владелец" } else { "Собеседник" };
            format!("[{who}]: {}", r.text)
        })
        .collect::<Vec<_>>()
        .join("\n")
}
