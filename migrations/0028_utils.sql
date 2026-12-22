-- Таймеры: уведомление в чат, когда время истекло.
CREATE TABLE IF NOT EXISTS timers (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    chat_id INTEGER NOT NULL,
    user_id INTEGER NOT NULL,
    name    TEXT NOT NULL,
    fire_at INTEGER NOT NULL
);

-- Репорты на участников группы.
CREATE TABLE IF NOT EXISTS reports (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    chat_id     INTEGER NOT NULL,
    reporter_id INTEGER NOT NULL,
    target_id   INTEGER NOT NULL,
    reason      TEXT NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL
);

-- Дежурный модератор чата.
CREATE TABLE IF NOT EXISTS duty_moderators (
    chat_id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL,
    since   INTEGER NOT NULL
);
