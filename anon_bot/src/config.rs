use std::{fmt::Display, str::FromStr};

use zeroize::Zeroizing;

use crate::error::AppError;

#[derive(Clone)]
pub struct Config {
    pub bot_token: Zeroizing<String>,
    pub database_url: String,
    pub target_group_id: Option<i64>,
    pub admin_ids: Vec<i64>,
    pub rate_limit_posts_per_minute: u32,
    pub rate_limit_nick_changes_per_hour: u32,
    pub rate_limit_save_requests_per_minute: u32,
    pub rate_limit_dialog_starts_per_minute: u32,
}

impl Config {
    pub fn from_env() -> Result<Self, AppError> {
        dotenvy::dotenv().ok();

        let bot_token = std::env::var("BOT_TOKEN")
            .map(Zeroizing::new)
            .map_err(|_| AppError::Config("BOT_TOKEN is not set".to_owned()))?;
        let database_url = std::env::var("DATABASE_URL")
            .unwrap_or_else(|_| "sqlite://anon_bot.db?mode=rwc".to_owned());
        let target_group_id = std::env::var("TARGET_GROUP_ID")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .map(|value| parse_env("TARGET_GROUP_ID", &value))
            .transpose()?;
        let admin_ids = std::env::var("ADMIN_IDS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| {
                value.parse::<i64>().map_err(|_| {
                    AppError::Config(format!("ADMIN_IDS contains invalid value: {value}"))
                })
            })
            .collect::<Result<Vec<_>, _>>()?;

        Ok(Self {
            bot_token,
            database_url,
            target_group_id,
            admin_ids,
            rate_limit_posts_per_minute: parse_env(
                "RATE_LIMIT_POSTS_PER_MINUTE",
                &std::env::var("RATE_LIMIT_POSTS_PER_MINUTE").unwrap_or_else(|_| "5".to_owned()),
            )?,
            rate_limit_nick_changes_per_hour: parse_env(
                "RATE_LIMIT_NICK_CHANGES_PER_HOUR",
                &std::env::var("RATE_LIMIT_NICK_CHANGES_PER_HOUR")
                    .unwrap_or_else(|_| "5".to_owned()),
            )?,
            rate_limit_save_requests_per_minute: parse_env(
                "RATE_LIMIT_SAVE_REQUESTS_PER_MINUTE",
                &std::env::var("RATE_LIMIT_SAVE_REQUESTS_PER_MINUTE")
                    .unwrap_or_else(|_| "10".to_owned()),
            )?,
            rate_limit_dialog_starts_per_minute: parse_env(
                "RATE_LIMIT_DIALOG_STARTS_PER_MINUTE",
                &std::env::var("RATE_LIMIT_DIALOG_STARTS_PER_MINUTE")
                    .unwrap_or_else(|_| "10".to_owned()),
            )?,
        })
    }

    pub fn is_admin(&self, telegram_id: i64) -> bool {
        self.admin_ids.contains(&telegram_id)
    }
}

fn parse_env<T>(key: &str, value: &str) -> Result<T, AppError>
where
    T: FromStr,
    T::Err: Display,
{
    value
        .trim()
        .parse::<T>()
        .map_err(|error| AppError::Config(format!("{key} has invalid value: {error}")))
}
