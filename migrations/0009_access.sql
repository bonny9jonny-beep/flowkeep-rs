-- Доступ команд (ДК): минимальный ранг на команду. 0 — всем, 1–5 — от ранга, 6 — выключена.
CREATE TABLE IF NOT EXISTS group_cmd_access (
    chat_id  INTEGER NOT NULL,
    command  TEXT NOT NULL,
    min_rank INTEGER NOT NULL CHECK (min_rank BETWEEN 0 AND 6),
    PRIMARY KEY (chat_id, command)
);

-- Исключения (ЛДК): участник может пользоваться командой независимо от ДК.
CREATE TABLE IF NOT EXISTS group_cmd_exceptions (
    chat_id INTEGER NOT NULL,
    command TEXT NOT NULL,
    user_id INTEGER NOT NULL,
    PRIMARY KEY (chat_id, command, user_id)
);
