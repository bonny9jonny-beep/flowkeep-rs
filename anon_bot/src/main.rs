mod config;
mod db;
mod error;
mod handlers;
mod services;
mod state;
mod ui;

use std::sync::Arc;

use anyhow::Result;
use teloxide::prelude::*;
use tracing_subscriber::EnvFilter;

use crate::{
    config::Config,
    error::AppError,
    handlers::{callbacks, commands},
    services::moderation::RateLimiter,
    state::AppState,
};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let config = Config::from_env()?;
    let database = db::connect(&config.database_url).await?;
    let bot = Bot::new(config.bot_token.as_str().to_owned());
    let state = Arc::new(AppState {
        bot: bot.clone(),
        config,
        db: database,
        limiter: RateLimiter::new(),
    });

    let handler = dptree::entry()
        .branch(
            Update::filter_message()
                .filter_command::<commands::Command>()
                .endpoint(commands::command),
        )
        .branch(Update::filter_message().endpoint(commands::private_message))
        .branch(Update::filter_callback_query().endpoint(callbacks::callback));

    Dispatcher::builder(bot, handler)
        .dependencies(dptree::deps![state])
        .error_handler(Arc::new(|_error: AppError| async {
            tracing::error!("update handler failed");
        }))
        .enable_ctrlc_handler()
        .build()
        .dispatch()
        .await;

    Ok(())
}
