use anyhow::{Context, Result};
use zeroize::Zeroizing;

pub struct Config {
    pub bot_token: Zeroizing<String>,
    pub database_url: String,
    pub master_key: Zeroizing<[u8; 32]>,
    pub gemini_model: String,
    pub history_limit: i64,
    /// Адрес Mini App (https). Без него команда /app скажет, что приложение не подключено.
    pub webapp_url: Option<String>,
    pub role: Role,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        // ENV_FILE — путь к своему файлу настроек (например .env.chat); иначе обычный .env.
        match std::env::var("ENV_FILE") {
            Ok(path) => {
                dotenvy::from_filename(&path).with_context(|| format!("не открыть {path}"))?;
            }
            Err(_) => {
                dotenvy::dotenv().ok();
            }
        }

        let bot_token = Zeroizing::new(
            std::env::var("BOT_TOKEN").context("BOT_TOKEN is not set")?,
        );
        let database_url = std::env::var("DATABASE_URL")
            .unwrap_or_else(|_| "sqlite://flowkeep.db?mode=rwc".to_string());

        let master_b64 = Zeroizing::new(
            std::env::var("MASTER_ENCRYPTION_KEY").context("MASTER_ENCRYPTION_KEY is not set")?,
        );
        let decoded = base64::Engine::decode(
            &base64::engine::general_purpose::STANDARD,
            master_b64.trim().as_bytes(),
        )
        .context("MASTER_ENCRYPTION_KEY must be base64")?;
        let master_key: [u8; 32] = decoded
            .try_into()
            .map_err(|_| anyhow::anyhow!("MASTER_ENCRYPTION_KEY must decode to 32 bytes"))?;

        let gemini_model =
            std::env::var("GEMINI_MODEL").unwrap_or_else(|_| "gemini-2.0-flash".to_string());
        let history_limit = std::env::var("HISTORY_LIMIT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(30_i64);

        let webapp_url = std::env::var("WEBAPP_URL")
            .ok()
            .map(|u| u.trim().to_string())
            .filter(|u| u.starts_with("https://"));

        // ROLE: chat — обычный бот (чаты, мини-приложение), business — бизнес-бот, both — всё.
        let role = match std::env::var("ROLE").unwrap_or_default().trim() {
            "chat" => Role::Chat,
            "business" => Role::Business,
            _ => Role::Both,
        };

        Ok(Self {
            bot_token,
            database_url,
            master_key: Zeroizing::new(master_key),
            gemini_model,
            history_limit,
            webapp_url,
            role,
        })
    }
}

/// Какие обновления обрабатывает этот процесс.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Role {
    /// Всё: и обычный бот, и бизнес (один токен).
    Both,
    /// Обычный бот: группы, личка, мини-приложение.
    Chat,
    /// Бизнес-бот: бизнес-сообщения, удаления, таймер в нике.
    Business,
}

impl Role {
    pub fn chat(self) -> bool {
        matches!(self, Role::Both | Role::Chat)
    }
    pub fn business(self) -> bool {
        matches!(self, Role::Both | Role::Business)
    }
}
