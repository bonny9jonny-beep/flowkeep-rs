-- Премиум: до какого момента (UNIX-секунды) действует подписка
CREATE TABLE IF NOT EXISTS premium (
    user_id  INTEGER PRIMARY KEY REFERENCES users (user_id) ON DELETE CASCADE,
    until    INTEGER NOT NULL
);
