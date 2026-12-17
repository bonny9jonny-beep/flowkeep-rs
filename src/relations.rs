//! Отношения (отн): предложить и принять пару, расстаться, действия с партнёром.
//! /rel — предложить (ответом), показать партнёра; /rel обнять — действие партнёру;
//! /unrel — расстаться. Фразы: «отн», «развотн».

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde_json::{json, Value};

use crate::{
    db::Db,
    social,
    telegram::{CallbackQuery, Message, TgClient, User},
    AppState,
};

pub async fn partner_of(db: &Db, user: i64) -> Result<Option<i64>> {
    let p: Option<i64> = sqlx::query_scalar("SELECT partner_id FROM partners WHERE user_id = ?")
        .bind(user)
        .fetch_optional(db)
        .await?;
    Ok(p)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn mention(id: i64, label: &str) -> String {
    format!("<a href=\"tg://user?id={id}\">{}</a>", esc(label))
}

fn name_of(u: &User) -> String {
    u.first_name.clone().unwrap_or_else(|| "участник".to_string())
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn no_markup() -> Value {
    json!({ "inline_keyboard": [] })
}

/// Команды отношений. Для остальных возвращает false.
pub async fn handle_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    command: &str,
    args: &str,
) -> Result<bool> {
    if !matches!(command, "/rel" | "/unrel") {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(true);
    };
    let chat = msg.chat.id;
    let args = args.trim();

    if command == "/unrel" || matches!(args, "развод" | "стоп") {
        return unrel(tg, state, chat, from.id).await.map(|_| true);
    }

    // «.отн обнять» — действие партнёру.
    if let Some((_, verb)) = social::ACTIONS.iter().find(|(name, _)| *name == args.to_lowercase()) {
        let pid = match partner_of(&state.db, from.id).await? {
            Some(p) => p,
            None => match crate::economy::spouse_of(&state.db, from.id).await? {
                Some(s) => s,
                None => {
                    tg.send_message(chat, "У вас нет отношений. Предложите ответом на сообщение: /rel", None).await?;
                    return Ok(true);
                }
            },
        };
        tg.send_rich(chat, &format!("{} {verb} {}", esc(&name_of(from)), mention(pid, "партнёра")), None)
            .await?;
        return Ok(true);
    }

    if !args.is_empty() {
        tg.send_message(chat, "Формат: /rel (ответом — предложить), /rel обнять, /unrel", None).await?;
        return Ok(true);
    }

    match msg.reply_to_message.as_ref().and_then(|r| r.from.clone()) {
        Some(target) => request(tg, state, chat, from, &target).await?,
        None => match partner_of(&state.db, from.id).await? {
            Some(pid) => {
                tg.send_rich(chat, &format!("💞 Ваш партнёр: {}", mention(pid, "партнёр")), None).await?;
            }
            None => {
                tg.send_message(chat, "У вас нет отношений. Предложите ответом на сообщение: /rel", None).await?;
            }
        },
    }
    Ok(true)
}

async fn request(tg: &TgClient, state: &AppState, chat: i64, from: &User, target: &User) -> Result<()> {
    if target.id == from.id {
        tg.send_message(chat, "Нельзя предложить отношения себе.", None).await?;
        return Ok(());
    }
    if partner_of(&state.db, from.id).await?.is_some() {
        tg.send_message(chat, "Вы уже в отношениях. Расстаться: /unrel", None).await?;
        return Ok(());
    }
    if partner_of(&state.db, target.id).await?.is_some() {
        tg.send_message(chat, "Этот участник уже в отношениях.", None).await?;
        return Ok(());
    }
    let markup = json!({ "inline_keyboard": [[
        { "text": "💞 Да", "callback_data": format!("rel:y:{}:{}", from.id, target.id) },
        { "text": "💔 Нет", "callback_data": format!("rel:n:{}:{}", from.id, target.id) }
    ]]});
    let text = format!(
        "💌 {} предлагает отношения {}. Ответить может только {}.",
        esc(&name_of(from)),
        mention(target.id, &name_of(target)),
        mention(target.id, "адресат")
    );
    tg.send_rich(chat, &text, Some(markup)).await?;
    Ok(())
}

async fn unrel(tg: &TgClient, state: &AppState, chat: i64, user: i64) -> Result<()> {
    let Some(pid) = partner_of(&state.db, user).await? else {
        tg.send_message(chat, "У вас нет отношений.", None).await?;
        return Ok(());
    };
    sqlx::query("DELETE FROM partners WHERE user_id IN (?, ?)")
        .bind(user)
        .bind(pid)
        .execute(&state.db)
        .await?;
    tg.send_message(chat, "💔 Отношения завершены.", None).await
}

/// Кнопки «Да» и «Нет» под предложением. Ответить может только адресат.
pub async fn handle_callback(tg: &TgClient, state: &AppState, cq: CallbackQuery) -> Result<()> {
    let Some(msg) = cq.message.as_ref() else {
        return tg.answer_callback(&cq.id, "Сообщение недоступно").await;
    };
    let (chat, mid) = (msg.chat.id, msg.message_id);
    let data = cq.data.clone().unwrap_or_default();
    let parts: Vec<&str> = data.split(':').collect();
    if parts.len() != 4 {
        return tg.answer_callback(&cq.id, "Некорректная кнопка").await;
    }
    let yes = parts[1] == "y";
    let from: i64 = parts[2].parse().unwrap_or(0);
    let to: i64 = parts[3].parse().unwrap_or(0);
    if cq.from.id != to {
        return tg.answer_callback(&cq.id, "Ответить может только адресат").await;
    }
    if !yes {
        tg.answer_callback(&cq.id, "Отказ").await?;
        return tg.edit_rich(chat, mid, "💔 Предложение отклонено.", Some(no_markup())).await;
    }
    if partner_of(&state.db, from).await?.is_some() || partner_of(&state.db, to).await?.is_some() {
        tg.answer_callback(&cq.id, "Кто-то уже в отношениях").await?;
        return tg.edit_rich(chat, mid, "Не получилось: кто-то уже в отношениях.", Some(no_markup())).await;
    }
    let now = now_secs();
    for (a, b) in [(from, to), (to, from)] {
        sqlx::query("INSERT OR REPLACE INTO partners (user_id, partner_id, created_at) VALUES (?, ?, ?)")
            .bind(a)
            .bind(b)
            .bind(now)
            .execute(&state.db)
            .await?;
    }
    tg.answer_callback(&cq.id, "Ура!").await?;
    tg.edit_rich(chat, mid, "💞 Теперь вы в отношениях!", Some(no_markup())).await
}
