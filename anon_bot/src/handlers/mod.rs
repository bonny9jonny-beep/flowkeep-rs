pub mod admin;
pub mod callbacks;
pub mod commands;
pub mod dialog;
pub mod dm_anon;
pub mod group_anon;
pub mod profile;
pub mod saved;

use teloxide::{
    requests::Requester,
    types::{CallbackQuery, ChatId, Message, User},
};

use crate::{
    db::{
        moderation, users,
        users::{PublicProfile, UserRow},
    },
    error::AppError,
    state::AppState,
};

pub async fn ensure_user(state: &AppState, from: &User) -> Result<UserRow, AppError> {
    let telegram_id = i64::try_from(from.id.0)
        .map_err(|_| AppError::InvalidInput("telegram user id is out of range".to_owned()))?;
    let user = users::ensure_user(&state.db, telegram_id).await?;
    if moderation::is_banned(&state.db, user.id).await? {
        return Err(AppError::Forbidden);
    }
    Ok(user)
}

pub fn command_args(message: &Message) -> Option<&str> {
    let text = message.text()?;
    let mut parts = text.splitn(2, |character: char| character.is_whitespace());
    parts.next()?;
    parts
        .next()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

pub fn required_args<'a>(args: Option<&'a str>, usage: &str) -> Result<&'a str, AppError> {
    args.ok_or_else(|| AppError::InvalidInput(format!("Использование: {usage}")))
}

pub fn callback_arg<'a>(query: &'a CallbackQuery, prefix: &str) -> Option<&'a str> {
    query
        .data
        .as_deref()?
        .strip_prefix(prefix)
        .filter(|value| !value.is_empty())
}

pub fn callback_chat_id(query: &CallbackQuery) -> Result<ChatId, AppError> {
    let telegram_id = i64::try_from(query.from.id.0)
        .map_err(|_| AppError::InvalidInput("telegram user id is out of range".to_owned()))?;
    Ok(ChatId(telegram_id))
}

pub fn public_profile(user: &UserRow) -> PublicProfile {
    user.clone().into()
}

pub async fn user_by_public_id(state: &AppState, public_id: &str) -> Result<UserRow, AppError> {
    users::get_by_public_id(&state.db, public_id)
        .await?
        .ok_or_else(|| AppError::NotFound("user".to_owned()))
}

pub async fn respond_result(
    state: &AppState,
    chat_id: ChatId,
    result: Result<(), AppError>,
) -> Result<(), AppError> {
    match result {
        Ok(()) => Ok(()),
        Err(AppError::InvalidInput(message))
        | Err(AppError::Conflict(message))
        | Err(AppError::RateLimited(message)) => {
            state.bot.send_message(chat_id, message).await?;
            Ok(())
        }
        Err(AppError::NotFound(_)) => {
            state.bot.send_message(chat_id, "Не найдено").await?;
            Ok(())
        }
        Err(AppError::Forbidden) => {
            state.bot.send_message(chat_id, "Доступ запрещён").await?;
            Ok(())
        }
        Err(error) => Err(error),
    }
}
