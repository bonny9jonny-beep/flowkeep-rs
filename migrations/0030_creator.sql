-- Завещание реального создателя Telegram наследнику.
CREATE TABLE IF NOT EXISTS group_wills (
    chat_id      INTEGER PRIMARY KEY,
    creator_id   INTEGER NOT NULL,
    successor_id INTEGER NOT NULL,
    created_at   INTEGER NOT NULL
);

-- Создатель на уровне бота: наследник с rank 5 в чате.
CREATE TABLE IF NOT EXISTS group_bot_creators (
    chat_id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL,
    since   INTEGER NOT NULL
);
