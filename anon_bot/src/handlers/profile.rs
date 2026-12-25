use std::time::Duration;

use teloxide::{requests::Requester, types::Message};

use super::{ensure_user, public_profile, required_args};
use crate::{db::users, error::AppError, services::nicknames, state::AppState};

const HELP: &str = "Анонимный бот:\n/search — начать поиск\n/next — следующий собеседник\n/stop — завершить диалог\n/nick <ник> — изменить ник\n/tag <тег> — изменить тег\n/bio <текст> — статус\n/saved — сохранённые\n/open <public_id> — открыть сохранённый диалог\n/group [nick|anon] [thread:ID] текст — пост в группу\n/dm <public_id> — пригласить в ЛС\n/profile — моя анонимная карточка";

pub async fn start(
    state: &AppState,
    message: &Message,
    args: Option<&str>,
) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    if let Some(payload) = args.filter(|args| args.starts_with("to_")) {
        return super::dm_anon::open_deep_link(state, message, &user, &payload[3..]).await;
    }
    let profile = public_profile(&user);
    let text = format!(
        "Анонимный профиль: {} [@{}]\n{}",
        profile.nickname, profile.tag, HELP
    );
    state.bot.send_message(message.chat.id, text).await?;
    Ok(())
}

pub async fn profile(state: &AppState, message: &Message) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    let profile = public_profile(&user);
    let bio = if profile.bio.is_empty() {
        "без статуса"
    } else {
        profile.bio.as_str()
    };
    let text = format!(
        "Ник: {}\nТег: @{}\nСтатус: {}\nPublic ID: {}",
        profile.nickname, profile.tag, bio, profile.public_id
    );
    state.bot.send_message(message.chat.id, text).await?;
    Ok(())
}

pub async fn help(state: &AppState, message: &Message) -> Result<(), AppError> {
    state.bot.send_message(message.chat.id, HELP).await?;
    Ok(())
}

pub async fn nick(state: &AppState, message: &Message, args: Option<&str>) -> Result<(), AppError> {
    change_label(state, message, args, true).await
}

pub async fn tag(state: &AppState, message: &Message, args: Option<&str>) -> Result<(), AppError> {
    change_label(state, message, args, false).await
}

pub async fn bio(state: &AppState, message: &Message, args: Option<&str>) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    let value = nicknames::validate_bio(required_args(args, "/bio <текст>")?)?;
    users::set_bio(&state.db, user.id, &value).await?;
    state
        .bot
        .send_message(message.chat.id, "Статус обновлён")
        .await?;
    Ok(())
}

async fn change_label(
    state: &AppState,
    message: &Message,
    args: Option<&str>,
    is_nickname: bool,
) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    let allowed = state
        .limiter
        .allow(
            "profile_change",
            user.id,
            state.config.rate_limit_nick_changes_per_hour,
            Duration::from_secs(60 * 60),
        )
        .await;
    if !allowed {
        return Err(AppError::RateLimited(
            "Слишком частая смена ника или тега".to_owned(),
        ));
    }

    let args = required_args(
        args,
        if is_nickname {
            "/nick <ник>"
        } else {
            "/tag <тег>"
        },
    )?;
    if is_nickname {
        let value = nicknames::validate_nickname(args)?;
        users::set_nickname(&state.db, user.id, &value).await?;
        state
            .bot
            .send_message(message.chat.id, format!("Новый ник: {value}"))
            .await?;
    } else {
        let value = nicknames::validate_tag(args)?;
        users::set_tag(&state.db, user.id, &value).await?;
        state
            .bot
            .send_message(message.chat.id, format!("Новый тег: @{value}"))
            .await?;
    }
    Ok(())
}
