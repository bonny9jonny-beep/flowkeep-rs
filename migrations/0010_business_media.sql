-- Все входящие сообщения бизнес-чатов с медиа: нужны, чтобы переслать удалённое.
CREATE TABLE IF NOT EXISTS bc_messages (
    business_connection_id TEXT NOT NULL,
    chat_id     INTEGER NOT NULL,
    message_id  INTEGER NOT NULL,
    from_id     INTEGER,
    from_name   TEXT NOT NULL DEFAULT '',
    kind        TEXT NOT NULL,
    file_id     TEXT,
    text        TEXT NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (business_connection_id, chat_id, message_id)
);
CREATE INDEX IF NOT EXISTS idx_bc_messages_created ON bc_messages (created_at);

-- Режимы по чатам: клон (эхо собеседника) и мут (сообщения собеседника удаляются).
CREATE TABLE IF NOT EXISTS bc_chat_modes (
    business_connection_id TEXT NOT NULL,
    chat_id INTEGER NOT NULL,
    mode    TEXT NOT NULL CHECK (mode IN ('clone', 'mute')),
    PRIMARY KEY (business_connection_id, chat_id, mode)
);
