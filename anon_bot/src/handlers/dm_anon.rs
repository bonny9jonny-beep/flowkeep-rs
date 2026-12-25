use teloxide::{
    payloads::SendMessageSetters,
    requests::Requester,
    types::{CallbackQuery, ChatId, Message},
};

use super::{callback_chat_id, ensure_user, public_profile, required_args, user_by_public_id};
use crate::{
    db::{
        dialogs::{self, DmLinkRow},
        moderation,
        users::{self, UserRow},
    },
    error::AppError,
    state::AppState,
    ui,
};

pub async fn create(
    state: &AppState,
    message: &Message,
    args: Option<&str>,
) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    let public_id = required_args(args, "/dm <public_id>")?;
    let recipient = user_by_public_id(state, public_id).await?;
    if recipient.id == user.id {
        return Err(AppError::InvalidInput(
            "Нельзя пригласить самого себя".to_owned(),
        ));
    }
    let link = dialogs::create_dm_link(&state.db, user.id, Some(recipient.id), None).await?;
    let me = state.bot.get_me().await?;
    let username = me
        .username
        .clone()
        .ok_or_else(|| AppError::Config("bot username is required for deep links".to_owned()))?;
    let profile = public_profile(&user);
    let url = format!("https://t.me/{username}?start=to_{}", link.token);
    state
        .bot
        .send_message(
            ChatId(recipient.telegram_id),
            format!(
                "{} [@{}] приглашает в анонимный диалог\n{url}",
                profile.nickname, profile.tag
            ),
        )
        .reply_markup(ui::dm_request_keyboard(&link.token))
        .await?;
    state
        .bot
        .send_message(message.chat.id, "Приглашение отправлено")
        .await?;
    Ok(())
}

pub async fn open_deep_link(
    state: &AppState,
    message: &Message,
    user: &UserRow,
    token: &str,
) -> Result<(), AppError> {
    let (link, sender) = link_for_recipient(state, token, user).await?;
    let profile = public_profile(&sender);
    state
        .bot
        .send_message(
            message.chat.id,
            format!(
                "{} [@{}] хочет анонимный диалог\n{}",
                profile.nickname, profile.tag, profile.bio
            ),
        )
        .reply_markup(ui::dm_keyboard(&link.token))
        .await?;
    Ok(())
}

pub async fn accept_callback(
    state: &AppState,
    query: &CallbackQuery,
    token: &str,
) -> Result<(), AppError> {
    let recipient = ensure_user(state, &query.from).await?;
    let (link, sender) = link_for_recipient(state, token, &recipient).await?;
    if link.status != "open" {
        return Err(AppError::Conflict("DM link is no longer active".to_owned()));
    }
    if moderation::is_blocked(&state.db, sender.id, recipient.id).await? {
        return Err(AppError::Forbidden);
    }
    let session = dialogs::create_session(&state.db, sender.id, recipient.id).await?;
    dialogs::mark_dm_link_used(&state.db, &link.token, recipient.id).await?;
    super::dialog::notify_dialog_started(state, &session, &sender).await?;
    Ok(())
}

pub async fn save_callback(
    state: &AppState,
    query: &CallbackQuery,
    token: &str,
) -> Result<(), AppError> {
    let recipient = ensure_user(state, &query.from).await?;
    let (_link, sender) = link_for_recipient(state, token, &recipient).await?;
    super::saved::request_between(state, &recipient, &sender).await
}

pub async fn block_callback(
    state: &AppState,
    query: &CallbackQuery,
    token: &str,
) -> Result<(), AppError> {
    let recipient = ensure_user(state, &query.from).await?;
    let (link, sender) = link_for_recipient(state, token, &recipient).await?;
    moderation::block(&state.db, recipient.id, sender.id).await?;
    dialogs::revoke_dm_link(&state.db, &link.token).await?;
    let (user_a_id, user_b_id) = if recipient.id < sender.id {
        (recipient.id, sender.id)
    } else {
        (sender.id, recipient.id)
    };
    if let Some(session) = dialogs::active_between(&state.db, user_a_id, user_b_id).await? {
        dialogs::close(&state.db, session.id).await?;
    }
    state
        .bot
        .send_message(callback_chat_id(query)?, "Пользователь заблокирован")
        .await?;
    Ok(())
}

pub async fn report_callback(
    state: &AppState,
    query: &CallbackQuery,
    token: &str,
) -> Result<(), AppError> {
    let recipient = ensure_user(state, &query.from).await?;
    let (_link, sender) = link_for_recipient(state, token, &recipient).await?;
    moderation::create_report(&state.db, recipient.id, Some(sender.id), None, "dm report").await?;
    state
        .bot
        .send_message(callback_chat_id(query)?, "Репорт отправлен администраторам")
        .await?;
    Ok(())
}

async fn link_for_recipient(
    state: &AppState,
    token: &str,
    recipient: &UserRow,
) -> Result<(DmLinkRow, UserRow), AppError> {
    let link = dialogs::get_dm_link(&state.db, token)
        .await?
        .ok_or_else(|| AppError::NotFound("DM link".to_owned()))?;
    if link.status == "revoked" {
        return Err(AppError::Conflict("DM link is no longer active".to_owned()));
    }
    if link.sender_id == recipient.id {
        return Err(AppError::InvalidInput(
            "Нельзя принять собственное приглашение".to_owned(),
        ));
    }
    if let Some(expected_recipient) = link.recipient_id {
        if expected_recipient != recipient.id {
            return Err(AppError::Forbidden);
        }
    }
    let sender = users::get_by_id(&state.db, link.sender_id)
        .await?
        .ok_or_else(|| AppError::NotFound("DM sender".to_owned()))?;
    Ok((link, sender))
}
