-- Фильтр ссылок: запрещённые домены и белый список исключений.
CREATE TABLE IF NOT EXISTS group_link_blacklist (
    chat_id INTEGER NOT NULL,
    domain  TEXT NOT NULL,
    PRIMARY KEY (chat_id, domain)
);

CREATE TABLE IF NOT EXISTS group_link_whitelist (
    chat_id INTEGER NOT NULL,
    domain  TEXT NOT NULL,
    PRIMARY KEY (chat_id, domain)
);

-- Чат-ссылка по заявкам, созданная ботом (одна активная на чат).
CREATE TABLE IF NOT EXISTS group_invite_links (
    chat_id    INTEGER PRIMARY KEY,
    link       TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
