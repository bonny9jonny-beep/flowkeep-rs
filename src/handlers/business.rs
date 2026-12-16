use anyhow::Result;
use tracing::{info, warn};

use crate::{
    calc, db,
    error::AppError,
    handlers::private::load_user_key,
    llm::{AI_SYSTEM_PROMPT, SCAM_SYSTEM_PROMPT},
    telegram::{BusinessConnection, Message, TgClient},
    AppState,
};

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
    let Some(text) = msg.text.clone() else {
        return Ok(());
    };

    let sender_id = msg.from.as_ref().map(|u| u.id);
    let is_from_owner = sender_id == Some(conn.user_id);

    db::save_message(
        &state.db,
        &bc_id,
        msg.chat.id,
        msg.message_id,
        sender_id,
        is_from_owner,
        &text,
        msg.date,
    )
    .await?;

    if !is_from_owner {
        return Ok(());
    }

    if text.starts_with(".scam") {
        handle_scam(tg, state, &msg, &conn).await
    } else if let Some(expr) = text.strip_prefix(".calc") {
        handle_calc(tg, &conn, &msg, expr.trim()).await
    } else if let Some(query) = text.strip_prefix(".ai ") {
        handle_ai(tg, state, &msg, &conn, query.trim()).await
    } else {
        Ok(())
    }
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
