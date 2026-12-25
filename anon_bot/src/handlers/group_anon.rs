use std::time::Duration;

use teloxide::{
    payloads::SendMessageSetters,
    requests::Requester,
    types::{CallbackQuery, ChatId, Message},
};

use super::{callback_chat_id, ensure_user, public_profile};
use crate::{
    db::{dialogs, groups, groups::GroupPostRow, moderation, users},
    error::AppError,
    services::routing,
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
    let target_group_id = state
        .config
        .target_group_id
        .ok_or_else(|| AppError::Config("TARGET_GROUP_ID is not configured".to_owned()))?;
    let allowed = state
        .limiter
        .allow(
            "group_post",
            user.id,
            state.config.rate_limit_posts_per_minute,
            Duration::from_secs(60),
        )
        .await;
    if !allowed {
        return Err(AppError::RateLimited(
            "Слишком частые групповые посты".to_owned(),
        ));
    }

    let options = GroupOptions::parse(args)?;
    let replied = message.reply_to_message();
    let replied_text = replied.and_then(|reply| reply.text());
    let replied_caption = replied.and_then(|reply| reply.caption());
    let use_replied_media =
        replied.is_some() && (replied_caption.is_some() || replied_text.is_none());
    let (source_chat_id, source_message_id) = if use_replied_media {
        replied
            .map(|reply| (Some(reply.chat.id.0), Some(i64::from(reply.id.0))))
            .unwrap_or((None, None))
    } else {
        (None, None)
    };
    let body = if let Some(text) = replied_text.filter(|_| !use_replied_media) {
        text.to_owned()
    } else if !options.body.is_empty() {
        options.body
    } else {
        replied_caption.unwrap_or_default().to_owned()
    };
    if source_chat_id.is_none() && body.is_empty() {
        return Err(AppError::InvalidInput(
            "Использование: /group [nick|anon] [thread:ID] текст или ответом на медиа".to_owned(),
        ));
    }

    let post = groups::create_group_post(
        &state.db,
        user.id,
        target_group_id,
        source_chat_id,
        source_message_id,
        options.thread_id,
        &options.signature_mode,
        if body.is_empty() {
            None
        } else {
            Some(body.as_str())
        },
    )
    .await?;
    let preview = format!(
        "Превью группового поста ({}):\n{}",
        if options.signature_mode == "nick" {
            "подпись моим ником"
        } else {
            "полностью анонимно"
        },
        if source_chat_id.is_some() {
            "медиа будет скопировано"
        } else {
            body.as_str()
        }
    );
    state
        .bot
        .send_message(message.chat.id, preview)
        .reply_markup(ui::group_preview_keyboard(&post.public_id))
        .await?;
    Ok(())
}

pub async fn confirm_callback(
    state: &AppState,
    query: &CallbackQuery,
    public_id: &str,
) -> Result<(), AppError> {
    let user = ensure_user(state, &query.from).await?;
    let post = group_post_for_query(state, query, public_id).await?;
    if post.author_id != user.id {
        return Err(AppError::Forbidden);
    }
    let author = users::get_by_id(&state.db, post.author_id)
        .await?
        .ok_or_else(|| AppError::NotFound("post author".to_owned()))?;
    routing::publish_group_post(state, &post, &author).await?;
    state
        .bot
        .send_message(callback_chat_id(query)?, "Пост отправлен в группу")
        .await?;
    Ok(())
}

pub async fn cancel_callback(
    state: &AppState,
    query: &CallbackQuery,
    public_id: &str,
) -> Result<(), AppError> {
    let user = ensure_user(state, &query.from).await?;
    let post = group_post_for_query(state, query, public_id).await?;
    if post.author_id != user.id {
        return Err(AppError::Forbidden);
    }
    groups::cancel(&state.db, post.id).await?;
    state
        .bot
        .send_message(callback_chat_id(query)?, "Пост отменён")
        .await?;
    Ok(())
}

pub async fn reply_callback(
    state: &AppState,
    query: &CallbackQuery,
    public_id: &str,
) -> Result<(), AppError> {
    let user = ensure_user(state, &query.from).await?;
    let post = group_post_for_query(state, query, public_id).await?;
    let author = users::get_by_id(&state.db, post.author_id)
        .await?
        .ok_or_else(|| AppError::NotFound("post author".to_owned()))?;
    if user.id == author.id {
        return Err(AppError::InvalidInput(
            "Нельзя начать диалог с самим собой".to_owned(),
        ));
    }
    let link = dialogs::create_dm_link(&state.db, user.id, Some(author.id), Some(post.id)).await?;
    let user_profile = public_profile(&user);
    state
        .bot
        .send_message(
            ChatId(author.telegram_id),
            format!(
                "{} [@{}] хочет анонимный диалог",
                user_profile.nickname, user_profile.tag
            ),
        )
        .reply_markup(ui::dm_request_keyboard(&link.token))
        .await?;
    state
        .bot
        .send_message(
            callback_chat_id(query)?,
            "Запрос на диалог отправлен автору",
        )
        .await?;
    Ok(())
}

pub async fn save_callback(
    state: &AppState,
    query: &CallbackQuery,
    public_id: &str,
) -> Result<(), AppError> {
    let user = ensure_user(state, &query.from).await?;
    let post = group_post_for_query(state, query, public_id).await?;
    let author = users::get_by_id(&state.db, post.author_id)
        .await?
        .ok_or_else(|| AppError::NotFound("post author".to_owned()))?;
    super::saved::request_between(state, &user, &author).await?;
    Ok(())
}

pub async fn report_callback(
    state: &AppState,
    query: &CallbackQuery,
    public_id: &str,
) -> Result<(), AppError> {
    let user = ensure_user(state, &query.from).await?;
    let post = group_post_for_query(state, query, public_id).await?;
    moderation::create_report(
        &state.db,
        user.id,
        Some(post.author_id),
        Some(post.id),
        "group post report",
    )
    .await?;
    state
        .bot
        .send_message(callback_chat_id(query)?, "Репорт отправлен администраторам")
        .await?;
    Ok(())
}

async fn group_post_for_query(
    state: &AppState,
    query: &CallbackQuery,
    public_id: &str,
) -> Result<GroupPostRow, AppError> {
    if let Some(message) = query.message.as_ref() {
        if let Some(post) =
            groups::get_by_message(&state.db, message.chat.id.0, i64::from(message.id.0)).await?
        {
            if post.group_message_id == Some(i64::from(message.id.0)) {
                return Ok(post);
            }
        }
    }
    group_post(state, public_id).await
}

async fn group_post(state: &AppState, public_id: &str) -> Result<GroupPostRow, AppError> {
    groups::get_by_public_id(&state.db, public_id)
        .await?
        .ok_or_else(|| AppError::NotFound("group post".to_owned()))
}

struct GroupOptions {
    signature_mode: String,
    thread_id: Option<i64>,
    body: String,
}

impl GroupOptions {
    fn parse(args: Option<&str>) -> Result<Self, AppError> {
        let mut rest = args.unwrap_or_default().trim();
        let mut signature_mode = "anonymous".to_owned();
        if let Some((option, after)) = take_first_word(rest) {
            match option {
                "nick" => {
                    signature_mode = "nick".to_owned();
                    rest = after;
                }
                "anon" | "anonymous" => rest = after,
                _ => {}
            }
        }

        let mut thread_id = None;
        if let Some((option, after)) = take_first_word(rest) {
            if let Some(raw_thread_id) = option.strip_prefix("thread:") {
                thread_id =
                    Some(raw_thread_id.parse::<i64>().map_err(|_| {
                        AppError::InvalidInput("thread must be an integer".to_owned())
                    })?);
                rest = after;
            }
        }

        Ok(Self {
            signature_mode,
            thread_id,
            body: rest.trim().to_owned(),
        })
    }
}

fn take_first_word(value: &str) -> Option<(&str, &str)> {
    let split_at = value.find(char::is_whitespace).unwrap_or(value.len());
    if split_at == 0 {
        return None;
    }
    Some((&value[..split_at], value[split_at..].trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_options_parse_signature_thread_and_body() {
        match GroupOptions::parse(Some("nick thread:42 hello world")) {
            Ok(options) => {
                assert_eq!(options.signature_mode, "nick");
                assert_eq!(options.thread_id, Some(42));
                assert_eq!(options.body, "hello world");
            }
            Err(error) => panic!("failed to parse options: {error}"),
        }
    }
}
