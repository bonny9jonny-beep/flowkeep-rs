use std::time::Duration;

use teloxide::{
    requests::Requester,
    types::{ChatId, Message},
};

use super::{ensure_user, required_args, user_by_public_id};
use crate::{
    db::{messages, moderation, users},
    error::AppError,
    services::routing,
    state::AppState,
};

pub async fn ban(state: &AppState, message: &Message, args: Option<&str>) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    require_admin(state, &user)?;
    let public_id = required_args(args, "/ban <public_id>")?;
    let target = user_by_public_id(state, public_id).await?;
    if target.id == user.id {
        return Err(AppError::InvalidInput("cannot ban yourself".to_owned()));
    }
    moderation::ban(&state.db, target.id).await?;
    state
        .bot
        .send_message(message.chat.id, "Пользователь забанен")
        .await?;
    Ok(())
}

pub async fn unban(
    state: &AppState,
    message: &Message,
    args: Option<&str>,
) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    require_admin(state, &user)?;
    let public_id = required_args(args, "/unban <public_id>")?;
    let target = user_by_public_id(state, public_id).await?;
    moderation::unban(&state.db, target.id).await?;
    state.bot.send_message(message.chat.id, "Бан снят").await?;
    Ok(())
}

pub async fn stats(state: &AppState, message: &Message) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    require_admin(state, &user)?;
    let text = format!(
        "Пользователей: {}\nСообщений: {}\nОткрытых репортов: {}",
        users::count(&state.db).await?,
        messages::count(&state.db).await?,
        moderation::count_open_reports(&state.db).await?
    );
    state.bot.send_message(message.chat.id, text).await?;
    Ok(())
}

pub async fn broadcast(
    state: &AppState,
    message: &Message,
    args: Option<&str>,
) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    require_admin(state, &user)?;
    let text = required_args(args, "/broadcast <текст>")?;
    let recipients = users::list_all(&state.db).await?;
    let mut delivered = 0_i64;
    for recipient in recipients {
        if moderation::is_banned(&state.db, recipient.id).await? {
            continue;
        }
        routing::send_text_with_retry(state, ChatId(recipient.telegram_id), text, 3).await?;
        delivered += 1;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    state
        .bot
        .send_message(message.chat.id, format!("Доставлено: {delivered}"))
        .await?;
    Ok(())
}

fn require_admin(state: &AppState, user: &users::UserRow) -> Result<(), AppError> {
    if state.config.is_admin(user.telegram_id) {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}
