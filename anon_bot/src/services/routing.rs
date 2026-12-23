use teloxide::{RequestError, prelude::*, types::MessageId};

use crate::{
    db::{
        self, dialogs, groups,
        messages::{self, MessageMapRow},
        users::{self, UserRow},
    },
    error::AppError,
    state::AppState,
    ui,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteOutcome {
    Routed,
    NoDialog,
    Blocked,
}

pub async fn route_private_message(
    state: &AppState,
    sender: &UserRow,
    message: &Message,
) -> Result<RouteOutcome, AppError> {
    let Some(session) = dialogs::active_for_user(&state.db, sender.id).await? else {
        return Ok(RouteOutcome::NoDialog);
    };
    let peer_id = dialogs::peer_id(&session, sender.id)?;
    let Some(peer) = users::get_by_id(&state.db, peer_id).await? else {
        return Ok(RouteOutcome::NoDialog);
    };
    if db::moderation::is_blocked(&state.db, sender.id, peer.id).await? {
        return Ok(RouteOutcome::Blocked);
    }

    let reply_target = reply_target(state, session.id, sender, message).await?;
    let incoming_reply_id = message
        .reply_to_message()
        .map(|reply| i64::from(reply.id.0));
    let mut request = state
        .bot
        .copy_message(ChatId(peer.telegram_id), message.chat.id, message.id)
        .protect_content(true);
    if let Some(target) = reply_target {
        request = request.reply_to_message_id(to_message_id(target)?);
    }
    let sent = request.await?;
    let body = message
        .text()
        .or_else(|| message.caption())
        .map(str::to_owned);

    messages::insert_message(
        &state.db,
        session.id,
        sender.id,
        peer.id,
        message.chat.id.0,
        i64::from(message.id.0),
        peer.telegram_id,
        i64::from(sent.0),
        incoming_reply_id,
        body.as_deref(),
    )
    .await?;

    Ok(RouteOutcome::Routed)
}

pub async fn publish_group_post(
    state: &AppState,
    post: &groups::GroupPostRow,
    author: &UserRow,
) -> Result<i64, AppError> {
    if post.status != "pending" {
        return Err(AppError::Conflict("group post is not pending".to_owned()));
    }
    let thread_id = post.thread_id.map(to_thread_id).transpose()?;
    let target = ChatId(post.target_chat_id);
    let has_source = post.source_chat_id.is_some() && post.source_message_id.is_some();

    if let (Some(source_chat_id), Some(source_message_id)) =
        (post.source_chat_id, post.source_message_id)
    {
        let mut request = state
            .bot
            .copy_message(
                target,
                ChatId(source_chat_id),
                to_message_id(source_message_id)?,
            )
            .protect_content(true);
        if let Some(thread_id) = thread_id {
            request = request.message_thread_id(thread_id);
        }
        request.await?;
    }

    let body = if has_source {
        "[медиа]".to_owned()
    } else {
        post.body
            .clone()
            .unwrap_or_else(|| "[пустое сообщение]".to_owned())
    };
    let text = match post.signature_mode.as_str() {
        "nick" => format!("«{} [@{}]»: {body}", author.nickname, author.tag),
        _ => format!("Анонимно: {body}"),
    };
    let mut request = state
        .bot
        .send_message(target, text)
        .protect_content(true)
        .reply_markup(ui::group_post_keyboard(&post.public_id));
    if let Some(thread_id) = thread_id {
        request = request.message_thread_id(thread_id);
    }
    let sent = request.await?;
    let group_message_id = i64::from(sent.id.0);
    groups::mark_sent(&state.db, post.id, group_message_id).await?;
    Ok(group_message_id)
}

pub async fn send_text_with_retry(
    state: &AppState,
    chat_id: ChatId,
    text: &str,
    max_attempts: usize,
) -> Result<Message, AppError> {
    let attempts = max_attempts.max(1);
    for attempt in 0..attempts {
        match state.bot.send_message(chat_id, text).await {
            Ok(message) => return Ok(message),
            Err(RequestError::RetryAfter(delay)) if attempt + 1 < attempts => {
                tokio::time::sleep(delay).await;
            }
            Err(error) => return Err(AppError::Telegram(error)),
        }
    }
    Err(AppError::RateLimited(
        "Telegram rejected all delivery attempts".to_owned(),
    ))
}

async fn reply_target(
    state: &AppState,
    dialog_id: i64,
    sender: &UserRow,
    message: &Message,
) -> Result<Option<i64>, AppError> {
    let Some(reply) = message.reply_to_message() else {
        return Ok(None);
    };
    let reply_id = i64::from(reply.id.0);
    let Some(map) = messages::find_reply_map(&state.db, message.chat.id.0, reply_id).await? else {
        return Ok(None);
    };
    if map.dialog_id != dialog_id
        || (map.sender_user_id != sender.id && map.recipient_user_id != sender.id)
    {
        return Ok(None);
    }
    Ok(target_from_map(&map, message.chat.id.0, reply_id))
}

fn target_from_map(map: &MessageMapRow, chat_id: i64, reply_id: i64) -> Option<i64> {
    if map.sender_chat_id == chat_id && map.sender_message_id == reply_id {
        Some(map.recipient_message_id)
    } else if map.recipient_chat_id == chat_id && map.recipient_message_id == reply_id {
        Some(map.sender_message_id)
    } else {
        None
    }
}

fn to_message_id(value: i64) -> Result<MessageId, AppError> {
    let value = i32::try_from(value)
        .map_err(|_| AppError::InvalidInput("message id is out of range".to_owned()))?;
    Ok(MessageId(value))
}

fn to_thread_id(value: i64) -> Result<i32, AppError> {
    i32::try_from(value)
        .map_err(|_| AppError::InvalidInput("message thread id is out of range".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> MessageMapRow {
        MessageMapRow {
            dialog_id: 1,
            sender_user_id: 10,
            recipient_user_id: 20,
            sender_chat_id: 100,
            sender_message_id: 1000,
            recipient_chat_id: 200,
            recipient_message_id: 2000,
        }
    }

    #[test]
    fn reply_target_is_mapped_in_both_directions() {
        let row = map();
        assert_eq!(target_from_map(&row, 100, 1000), Some(2000));
        assert_eq!(target_from_map(&row, 200, 2000), Some(1000));
        assert_eq!(target_from_map(&row, 200, 1000), None);
    }
}
