use std::sync::Arc;

use teloxide::{prelude::*, utils::command::BotCommands};

use super::{admin, dialog, ensure_user, group_anon, profile, respond_result, saved};
use crate::{error::AppError, state::AppState};

#[derive(BotCommands, Clone, Debug)]
#[command(rename_rule = "lowercase", description = "Анонимный Telegram-бот")]
pub enum Command {
    Start,
    Help,
    Profile,
    Nick,
    Tag,
    Bio,
    Search,
    Next,
    Stop,
    Save,
    Saved,
    Open,
    Unsave,
    Alias,
    Block,
    Unblock,
    Group,
    Dm,
    Ban,
    Unban,
    Stats,
    Broadcast,
}

pub async fn command(
    state: Arc<AppState>,
    message: Message,
    command: Command,
) -> Result<(), AppError> {
    if !message.chat.is_private() {
        return Ok(());
    }
    let chat_id = message.chat.id;
    let result = dispatch(&state, &message, command).await;
    respond_result(&state, chat_id, result).await
}

pub async fn private_message(state: Arc<AppState>, message: Message) -> Result<(), AppError> {
    if !message.chat.is_private() {
        return Ok(());
    }
    let chat_id = message.chat.id;
    let result = async {
        let from = message
            .from()
            .ok_or_else(|| AppError::InvalidInput("sender is required".to_owned()))?;
        let user = ensure_user(&state, from).await?;
        dialog::route(&state, &user, &message).await
    }
    .await;
    respond_result(&state, chat_id, result).await
}

async fn dispatch(state: &AppState, message: &Message, command: Command) -> Result<(), AppError> {
    let args = super::command_args(message);
    match command {
        Command::Start => profile::start(state, message, args).await,
        Command::Help => profile::help(state, message).await,
        Command::Profile => profile::profile(state, message).await,
        Command::Nick => profile::nick(state, message, args).await,
        Command::Tag => profile::tag(state, message, args).await,
        Command::Bio => profile::bio(state, message, args).await,
        Command::Search => dialog::search(state, message).await,
        Command::Next => dialog::next(state, message).await,
        Command::Stop => dialog::stop(state, message).await,
        Command::Save => dialog::save(state, message).await,
        Command::Saved => saved::list(state, message).await,
        Command::Open => dialog::open_saved(state, message, args).await,
        Command::Unsave => saved::unsave(state, message, args).await,
        Command::Alias => saved::alias(state, message, args).await,
        Command::Block => dialog::block(state, message, args).await,
        Command::Unblock => dialog::unblock(state, message, args).await,
        Command::Group => group_anon::create(state, message, args).await,
        Command::Dm => dm_command(state, message, args).await,
        Command::Ban => admin::ban(state, message, args).await,
        Command::Unban => admin::unban(state, message, args).await,
        Command::Stats => admin::stats(state, message).await,
        Command::Broadcast => admin::broadcast(state, message, args).await,
    }
}

async fn dm_command(
    state: &AppState,
    message: &Message,
    args: Option<&str>,
) -> Result<(), AppError> {
    super::dm_anon::create(state, message, args).await
}
