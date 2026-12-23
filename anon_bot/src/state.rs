use teloxide::Bot;

use crate::{config::Config, db::Db, services::moderation::RateLimiter};

pub struct AppState {
    pub bot: Bot,
    pub config: Config,
    pub db: Db,
    pub limiter: RateLimiter,
}
