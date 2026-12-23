use std::time::Duration;

use teloxide::{
    payloads::SendMessageSetters,
    requests::Requester,
    types::{CallbackQuery, ChatId, Message},
};

use super::{callback_chat_id, ensure_user, public_profile, required_args, user_by_public_id};
use crate::{
    db::{moderation, saved, users::UserRow},
    error::AppError,
    services::nicknames,
    state::AppState,
    ui,
};

pub async fn request_between(
    state: &AppState,
    requester: &UserRow,
    peer: &UserRow,
) -> Result<(), AppError> {
    if requester.id == peer.id {
        return Err(AppError::InvalidInput(
            "Нельзя сохранить самого себя".to_owned(),
        ));
    }
    let allowed = state
        .limiter
        .allow(
            "save_request",
            requester.id,
            state.config.rate_limit_save_requests_per_minute,
            Duration::from_secs(60),
        )
        .await;
    if !allowed {
        return Err(AppError::RateLimited(
            "Слишком частые запросы на сохранение".to_owned(),
        ));
    }
    if moderation::is_blocked(&state.db, requester.id, peer.id).await? {
        return Err(AppError::Forbidden);
    }

    let mutual = saved::request_save(&state.db, requester.id, peer.id).await?;
    let requester_profile = public_profile(requester);
    if mutual {
        let text = format!(
            "Вы сохранены друг другом: {} [@{}]",
            requester_profile.nickname, requester_profile.tag
        );
        state
            .bot
            .send_message(ChatId(requester.telegram_id), &text)
            .await?;
        state
            .bot
            .send_message(ChatId(peer.telegram_id), text)
            .await?;
    } else {
        state
            .bot
            .send_message(
                ChatId(requester.telegram_id),
                "Запрос на сохранение отправлен",
            )
            .await?;
        state
            .bot
            .send_message(
                ChatId(peer.telegram_id),
                format!(
                    "{} [@{}] хочет сохранить вас",
                    requester_profile.nickname, requester_profile.tag
                ),
            )
            .reply_markup(ui::save_request_keyboard(&requester.public_id))
            .await?;
    }
    Ok(())
}

pub async fn list(state: &AppState, message: &Message) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    let rows = saved::list_mutual(&state.db, user.id).await?;
    if rows.is_empty() {
        state
            .bot
            .send_message(message.chat.id, "Сохранённый список пуст")
            .await?;
        return Ok(());
    }

    let mut lines = Vec::new();
    for row in rows {
        let title = row
            .local_alias
            .as_deref()
            .unwrap_or(row.peer_nickname.as_str());
        lines.push(format!(
            "{} [@{}]\nPublic ID: {}",
            title, row.peer_tag, row.peer_public_id
        ));
    }
    state
        .bot
        .send_message(message.chat.id, lines.join("\n\n"))
        .await?;
    Ok(())
}

pub async fn alias(
    state: &AppState,
    message: &Message,
    args: Option<&str>,
) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    let args = required_args(args, "/alias <public_id> <локальное_имя>")?;
    let (public_id, alias) = split_public_id_alias(args)?;
    let peer = user_by_public_id(state, public_id).await?;
    if !saved::list_mutual(&state.db, user.id)
        .await?
        .iter()
        .any(|row| row.peer_id == peer.id)
    {
        return Err(AppError::NotFound("saved peer".to_owned()));
    }
    let alias = nicknames::validate_alias(alias)?;
    saved::set_local_alias(&state.db, user.id, peer.id, Some(&alias)).await?;
    state
        .bot
        .send_message(message.chat.id, format!("Локальное имя: {alias}"))
        .await?;
    Ok(())
}

pub async fn unsave(
    state: &AppState,
    message: &Message,
    args: Option<&str>,
) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    let public_id = required_args(args, "/unsave <public_id>")?;
    let peer = user_by_public_id(state, public_id).await?;
    saved::remove_saved(&state.db, user.id, peer.id).await?;
    state
        .bot
        .send_message(message.chat.id, "Удалено из сохранённых")
        .await?;
    Ok(())
}

pub async fn save_request_callback(
    state: &AppState,
    query: &CallbackQuery,
    peer_public_id: &str,
) -> Result<(), AppError> {
    let requester = ensure_user(state, &query.from).await?;
    let peer = user_by_public_id(state, peer_public_id).await?;
    request_between(state, &requester, &peer).await?;
    state
        .bot
        .send_message(callback_chat_id(query)?, "Запрос обработан")
        .await?;
    Ok(())
}

pub async fn accept_callback(
    state: &AppState,
    query: &CallbackQuery,
    peer_public_id: &str,
) -> Result<(), AppError> {
    let user = ensure_user(state, &query.from).await?;
    let peer = user_by_public_id(state, peer_public_id).await?;
    if !saved::has_pending(&state.db, peer.id, user.id).await? {
        return Err(AppError::NotFound("save request".to_owned()));
    }
    saved::request_save(&state.db, user.id, peer.id).await?;
    let profile = public_profile(&user);
    let text = format!(
        "Теперь вы сохранены друг другом: {} [@{}]",
        profile.nickname, profile.tag
    );
    state
        .bot
        .send_message(ChatId(user.telegram_id), &text)
        .await?;
    state
        .bot
        .send_message(ChatId(peer.telegram_id), text)
        .await?;
    Ok(())
}

pub async fn decline_callback(
    state: &AppState,
    query: &CallbackQuery,
    peer_public_id: &str,
) -> Result<(), AppError> {
    let user = ensure_user(state, &query.from).await?;
    let peer = user_by_public_id(state, peer_public_id).await?;
    saved::decline_save(&state.db, user.id, peer.id).await?;
    state
        .bot
        .send_message(callback_chat_id(query)?, "Запрос отклонён")
        .await?;
    Ok(())
}

fn split_public_id_alias(args: &str) -> Result<(&str, &str), AppError> {
    let mut parts = args.splitn(2, |character: char| character.is_whitespace());
    let public_id = parts
        .next()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AppError::InvalidInput("public_id is required".to_owned()))?;
    let alias = parts
        .next()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AppError::InvalidInput("local alias is required".to_owned()))?;
    Ok((public_id, alias))
}
