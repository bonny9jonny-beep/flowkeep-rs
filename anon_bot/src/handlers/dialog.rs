use teloxide::{
    payloads::SendMessageSetters,
    requests::Requester,
    types::{CallbackQuery, ChatId, Message},
};

use super::{callback_chat_id, ensure_user, public_profile, required_args, user_by_public_id};
use crate::{
    db::{
        dialogs::{self, DialogRow},
        moderation, saved,
        users::{self, UserRow},
    },
    error::AppError,
    services::{matchmaking, nicknames, routing},
    state::AppState,
    ui,
};

pub async fn search(state: &AppState, message: &Message) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    let result = matchmaking::join(state, user.id).await?;
    if !result.matched {
        state
            .bot
            .send_message(message.chat.id, "Вы добавлены в очередь поиска")
            .await?;
        return Ok(());
    }

    let session = result
        .session
        .ok_or_else(|| AppError::NotFound("dialog session".to_owned()))?;
    notify_dialog_started(state, &session, &user).await
}

pub async fn next(state: &AppState, message: &Message) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    matchmaking::stop(state, user.id).await?;
    search(state, message).await
}

pub async fn stop(state: &AppState, message: &Message) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    matchmaking::stop(state, user.id).await?;
    state
        .bot
        .send_message(message.chat.id, "Поиск и диалог остановлены")
        .await?;
    Ok(())
}

pub async fn route(state: &AppState, user: &UserRow, message: &Message) -> Result<(), AppError> {
    match routing::route_private_message(state, user, message).await? {
        routing::RouteOutcome::Routed => Ok(()),
        routing::RouteOutcome::NoDialog => {
            if message.text().is_some() {
                state
                    .bot
                    .send_message(
                        message.chat.id,
                        "Активного диалога нет. Используйте /search или /saved",
                    )
                    .await?;
            }
            Ok(())
        }
        routing::RouteOutcome::Blocked => {
            state
                .bot
                .send_message(message.chat.id, "Этот диалог заблокирован")
                .await?;
            Ok(())
        }
    }
}

pub async fn open_saved(
    state: &AppState,
    message: &Message,
    args: Option<&str>,
) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    let public_id = required_args(args, "/open <public_id>")?;
    let peer = user_by_public_id(state, public_id).await?;
    if !saved::list_mutual(&state.db, user.id)
        .await?
        .iter()
        .any(|row| row.peer_id == peer.id)
    {
        return Err(AppError::NotFound("saved peer".to_owned()));
    }
    if moderation::is_blocked(&state.db, user.id, peer.id).await? {
        return Err(AppError::Forbidden);
    }
    let session = dialogs::create_session(&state.db, user.id, peer.id).await?;
    notify_dialog_started(state, &session, &user).await
}

pub async fn save(state: &AppState, message: &Message) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    let peer = active_peer(state, user.id).await?;
    super::saved::request_between(state, &user, &peer).await
}

pub async fn block(
    state: &AppState,
    message: &Message,
    args: Option<&str>,
) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    let peer = match args {
        Some(public_id) => user_by_public_id(state, public_id).await?,
        None => active_peer(state, user.id).await?,
    };
    block_user(state, &user, &peer).await?;
    state
        .bot
        .send_message(message.chat.id, "Пользователь заблокирован")
        .await?;
    Ok(())
}

pub async fn unblock(
    state: &AppState,
    message: &Message,
    args: Option<&str>,
) -> Result<(), AppError> {
    let from = message
        .from()
        .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
    let user = ensure_user(state, from).await?;
    let public_id = required_args(args, "/unblock <public_id>")?;
    let peer = user_by_public_id(state, public_id).await?;
    moderation::unblock(&state.db, user.id, peer.id).await?;
    state
        .bot
        .send_message(message.chat.id, "Блокировка снята")
        .await?;
    Ok(())
}

pub async fn block_callback(
    state: &AppState,
    query: &CallbackQuery,
    peer_public_id: &str,
) -> Result<(), AppError> {
    let user = ensure_user(state, &query.from).await?;
    let peer = user_by_public_id(state, peer_public_id).await?;
    block_user(state, &user, &peer).await?;
    state
        .bot
        .send_message(callback_chat_id(query)?, "Пользователь заблокирован")
        .await?;
    Ok(())
}

pub async fn notify_dialog_started(
    state: &AppState,
    session: &DialogRow,
    user: &UserRow,
) -> Result<(), AppError> {
    let peer_id = dialogs::peer_id(session, user.id)?;
    let peer = users::get_by_id(&state.db, peer_id)
        .await?
        .ok_or_else(|| AppError::NotFound("dialog peer".to_owned()))?;
    let user_profile = public_profile(user);
    let peer_profile = public_profile(&peer);
    let user_name = nicknames::display_name(&user_profile);
    let peer_name = nicknames::display_name(&peer_profile);

    state
        .bot
        .send_message(
            ChatId(user.telegram_id),
            format!("Анонимный диалог: {peer_name}"),
        )
        .reply_markup(ui::dialog_keyboard(&peer.public_id))
        .await?;
    state
        .bot
        .send_message(
            ChatId(peer.telegram_id),
            format!("Анонимный диалог: {user_name}"),
        )
        .reply_markup(ui::dialog_keyboard(&user.public_id))
        .await?;
    Ok(())
}

async fn active_peer(state: &AppState, user_id: i64) -> Result<UserRow, AppError> {
    let session = dialogs::active_for_user(&state.db, user_id)
        .await?
        .ok_or_else(|| AppError::NotFound("active dialog".to_owned()))?;
    let peer_id = dialogs::peer_id(&session, user_id)?;
    users::get_by_id(&state.db, peer_id)
        .await?
        .ok_or_else(|| AppError::NotFound("dialog peer".to_owned()))
}

async fn block_user(state: &AppState, user: &UserRow, peer: &UserRow) -> Result<(), AppError> {
    moderation::block(&state.db, user.id, peer.id).await?;
    let (user_a_id, user_b_id) = if user.id < peer.id {
        (user.id, peer.id)
    } else {
        (peer.id, user.id)
    };
    if let Some(session) = dialogs::active_between(&state.db, user_a_id, user_b_id).await? {
        dialogs::close(&state.db, session.id).await?;
    }
    Ok(())
}
