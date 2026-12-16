CREATE TABLE IF NOT EXISTS users (
    user_id         INTEGER PRIMARY KEY,
    encrypted_key   BLOB,
    analysis_mode   INTEGER NOT NULL DEFAULT 0,
    autoreply       INTEGER NOT NULL DEFAULT 0,
    created_at      TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at      TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS business_connections (
    business_connection_id TEXT PRIMARY KEY,
    user_id                INTEGER NOT NULL REFERENCES users(user_id) ON DELETE CASCADE,
    owner_chat_id          INTEGER NOT NULL,
    is_enabled             INTEGER NOT NULL DEFAULT 1,
    can_reply              INTEGER NOT NULL DEFAULT 0,
    created_at             TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at             TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_bc_user ON business_connections(user_id);

CREATE TABLE IF NOT EXISTS message_history (
    id                     INTEGER PRIMARY KEY AUTOINCREMENT,
    business_connection_id TEXT NOT NULL REFERENCES business_connections(business_connection_id) ON DELETE CASCADE,
    chat_id                INTEGER NOT NULL,
    message_id             INTEGER NOT NULL,
    sender_id              INTEGER,
    is_from_owner          INTEGER NOT NULL DEFAULT 0,
    text                   TEXT NOT NULL,
    sent_at                INTEGER NOT NULL,
    UNIQUE (business_connection_id, chat_id, message_id)
);

CREATE INDEX IF NOT EXISTS idx_history_chat
    ON message_history(business_connection_id, chat_id, sent_at DESC);
