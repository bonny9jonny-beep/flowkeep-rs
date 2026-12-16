-- Учёт сообщений: одна строка на (чат, пользователь, день). День считается по МСК.
CREATE TABLE IF NOT EXISTS message_stats (
    chat_id   INTEGER NOT NULL,
    user_id   INTEGER NOT NULL,
    day       INTEGER NOT NULL,
    messages  INTEGER NOT NULL DEFAULT 0,
    name      TEXT    NOT NULL DEFAULT '',
    PRIMARY KEY (chat_id, user_id, day)
);

CREATE INDEX IF NOT EXISTS idx_message_stats_chat_day
    ON message_stats (chat_id, day);
