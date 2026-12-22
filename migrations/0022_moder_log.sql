-- Аудит изменений рангов модераторов: кто, что и когда сделал.
CREATE TABLE IF NOT EXISTS group_mod_log (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    chat_id    INTEGER NOT NULL,
    user_id    INTEGER NOT NULL,
    actor_id   INTEGER NOT NULL,
    action     TEXT NOT NULL,
    rank       INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_mod_log_chat ON group_mod_log(chat_id, id DESC);
