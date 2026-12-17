-- Баны в группах: нужны для /banlist и /amnesty (Telegram сам список забаненных не отдаёт)
CREATE TABLE IF NOT EXISTS group_bans (
    chat_id    INTEGER NOT NULL,
    user_id    INTEGER NOT NULL,
    name       TEXT NOT NULL DEFAULT '',
    reason     TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    PRIMARY KEY (chat_id, user_id)
);
