mod calc;
mod checkers;
mod config;
mod crypto;
mod db;
mod aliases;
mod antispam;
mod economy;
mod error;
mod extras;
mod group;
mod handlers;
mod info;
mod luck;
mod menu;
mod menu_catalog;
mod moderation;
mod stats;
mod llm;
mod telegram;
mod access;
mod api;
mod play;
mod votes;
mod warns;
mod content;
mod social;
mod relations;
mod ranks;
mod ttt;

use std::{sync::Arc, time::Duration};

use anyhow::Result;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

use crate::{config::Config, llm::GeminiClient, telegram::TgClient};

pub struct AppState {
    pub db: db::Db,
    pub master_key: zeroize::Zeroizing<[u8; 32]>,
    pub llm: GeminiClient,
    pub history_limit: i64,
    pub ttt: ttt::Games,
    pub group: group::Store,
    pub antispam: antispam::Runtime,
    pub luck: luck::Cache,
    pub http: reqwest::Client,
    pub webapp_url: Option<String>,
    pub role: config::Role,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let cfg = Config::from_env()?;
    info!("роль процесса: {:?}", cfg.role);
    let db = db::connect(&cfg.database_url).await?;

    let state = Arc::new(AppState {
        db,
        master_key: cfg.master_key.clone(),
        llm: GeminiClient::new(cfg.gemini_model.clone())?,
        history_limit: cfg.history_limit,
        ttt: ttt::new_games(),
        group: group::Store::default(),
        antispam: antispam::Runtime::default(),
        luck: luck::Cache::default(),
        webapp_url: cfg.webapp_url.clone(),
        role: cfg.role,
        http: reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()?,
    });
    let tg = Arc::new(TgClient::new(cfg.bot_token.clone())?);

    if cfg.role.chat() {
        if let Err(e) = menu::register_commands(&tg).await {
            warn!("не удалось обновить подсказку команд: {e}");
        }
    }

    // Таймер в нике: раз в минуту обновляет имя бизнес-аккаунтов с включённым таймером.
    if cfg.role.business() {
        tokio::spawn(handlers::business::run_timers(tg.clone(), state.clone()));
    }

    // API для мини-приложения: кубик, монетка, крестики-нолики на Шоколадки.
    let api_port: u16 = std::env::var("API_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8080);
    if cfg.role.chat() {
        let app = state.clone();
        let token = cfg.bot_token.as_str().to_string();
        tokio::spawn(async move {
            if let Err(e) = api::serve(app, token, api_port).await {
                warn!(error = %e, "API не запустился");
            }
        });
    }

    info!("бот запущен, жду обновления");

    // Long polling: один запрос getUpdates за раз, offset сдвигается после каждого батча.
    let mut offset: i64 = 0;
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                info!("остановка по Ctrl+C");
                break;
            }
            res = tg.get_updates(offset) => match res {
                Ok(updates) => {
                    for upd in updates {
                        offset = offset.max(upd.update_id + 1);
                        let tg = tg.clone();
                        let state = state.clone();
                        tokio::spawn(async move {
                            if let Err(e) = handlers::dispatch(&tg, &state, upd).await {
                                warn!(error = %e, "обработка обновления завершилась ошибкой");
                            }
                        });
                    }
                }
                Err(e) => {
                    warn!(error = %e, "getUpdates не удался, повтор через 3 с");
                    tokio::time::sleep(Duration::from_secs(3)).await;
                }
            }
        }
    }

    Ok(())
}
