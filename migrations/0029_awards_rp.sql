-- Награды участников.
CREATE TABLE IF NOT EXISTS user_awards (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    chat_id    INTEGER NOT NULL,
    user_id    INTEGER NOT NULL,
    title      TEXT NOT NULL,
    given_by   INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);

-- Пользовательские RP-команды: текст с %user% и %target%.
CREATE TABLE IF NOT EXISTS custom_rp (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    chat_id INTEGER NOT NULL,
    name    TEXT NOT NULL,
    text    TEXT NOT NULL,
    UNIQUE (chat_id, name)
);
