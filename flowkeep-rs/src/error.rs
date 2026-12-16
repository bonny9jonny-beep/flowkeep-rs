use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("ключ Gemini не задан, добавьте его командой /set_key")]
    MissingApiKey,
    #[error("Gemini вернул ошибку: {0}")]
    Gemini(String),
    #[error("Gemini не ответил вовремя, попробуйте ещё раз")]
    GeminiTimeout,
    #[error("не получилось зашифровать или расшифровать ключ")]
    Crypto,
    #[error("ошибка базы данных, попробуйте позже")]
    Database(#[from] sqlx::Error),
}
