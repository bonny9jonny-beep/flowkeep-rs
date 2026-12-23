use std::sync::Arc;

use teloxide::prelude::*;

use super::{callback_arg, callback_chat_id, dialog, dm_anon, group_anon, respond_result, saved};
use crate::{error::AppError, state::AppState};

pub async fn callback(state: Arc<AppState>, query: CallbackQuery) -> Result<(), AppError> {
    state.bot.answer_callback_query(query.id.clone()).await?;
    let chat_id = callback_chat_id(&query)?;
    let result = dispatch(&state, &query).await;
    respond_result(&state, chat_id, result).await
}

async fn dispatch(state: &AppState, query: &CallbackQuery) -> Result<(), AppError> {
    if let Some(public_id) = callback_arg(query, "save_request:") {
        return saved::save_request_callback(state, query, public_id).await;
    }
    if let Some(public_id) = callback_arg(query, "save_accept:") {
        return saved::accept_callback(state, query, public_id).await;
    }
    if let Some(public_id) = callback_arg(query, "save_decline:") {
        return saved::decline_callback(state, query, public_id).await;
    }
    if let Some(public_id) = callback_arg(query, "block_user:") {
        return dialog::block_callback(state, query, public_id).await;
    }
    if let Some(public_id) = callback_arg(query, "group_confirm:") {
        return group_anon::confirm_callback(state, query, public_id).await;
    }
    if let Some(public_id) = callback_arg(query, "group_cancel:") {
        return group_anon::cancel_callback(state, query, public_id).await;
    }
    if let Some(public_id) = callback_arg(query, "group_reply:") {
        return group_anon::reply_callback(state, query, public_id).await;
    }
    if let Some(public_id) = callback_arg(query, "group_save:") {
        return group_anon::save_callback(state, query, public_id).await;
    }
    if let Some(public_id) = callback_arg(query, "group_report:") {
        return group_anon::report_callback(state, query, public_id).await;
    }
    if let Some(token) = callback_arg(query, "dm_accept:") {
        return dm_anon::accept_callback(state, query, token).await;
    }
    if let Some(token) = callback_arg(query, "dm_save:") {
        return dm_anon::save_callback(state, query, token).await;
    }
    if let Some(token) = callback_arg(query, "dm_block:") {
        return dm_anon::block_callback(state, query, token).await;
    }
    if let Some(token) = callback_arg(query, "dm_report:") {
        return dm_anon::report_callback(state, query, token).await;
    }
    Ok(())
}
