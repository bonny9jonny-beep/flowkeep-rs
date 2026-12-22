-- Реестр участников группы для чистки по активности:
-- Telegram не отдаёт список участников боту, поэтому участники запоминаются
-- при вступлении (track_member) и при своих сообщениях (stats::record).
CREATE TABLE IF NOT EXISTS group_members (
    chat_id     INTEGER NOT NULL,
    user_id     INTEGER NOT NULL,
    name        TEXT NOT NULL DEFAULT '',
    joined_at   INTEGER NOT NULL DEFAULT 0,
    last_msg_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (chat_id, user_id)
);

-- Журнал выходов и исключений для /wholeft.
CREATE TABLE IF NOT EXISTS group_departures (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    chat_id INTEGER NOT NULL,
    user_id INTEGER NOT NULL,
    name    TEXT NOT NULL DEFAULT '',
    kind    TEXT NOT NULL,
    at      INTEGER NOT NULL
);
