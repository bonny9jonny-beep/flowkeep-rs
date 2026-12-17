-- Репутация участника в группе
CREATE TABLE IF NOT EXISTS reputation (
    chat_id INTEGER NOT NULL,
    user_id INTEGER NOT NULL,
    score   INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (chat_id, user_id)
);
-- Кто уже поднял репутацию сегодня (один раз в день на получателя)
CREATE TABLE IF NOT EXISTS rep_log (
    chat_id INTEGER NOT NULL,
    from_id INTEGER NOT NULL,
    to_id   INTEGER NOT NULL,
    day     INTEGER NOT NULL,
    PRIMARY KEY (chat_id, from_id, to_id, day)
);
-- Чеки: код, который можно обналичить
CREATE TABLE IF NOT EXISTS cheques (
    code       TEXT PRIMARY KEY,
    amount     INTEGER NOT NULL,
    creator_id INTEGER NOT NULL,
    used_by    INTEGER,
    created_at INTEGER NOT NULL
);
-- Розыгрыши в группах и их участники
CREATE TABLE IF NOT EXISTS giveaways (
    chat_id    INTEGER NOT NULL,
    message_id INTEGER NOT NULL,
    amount     INTEGER NOT NULL,
    creator_id INTEGER NOT NULL,
    open       INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (chat_id, message_id)
);
CREATE TABLE IF NOT EXISTS giveaway_entries (
    chat_id    INTEGER NOT NULL,
    message_id INTEGER NOT NULL,
    user_id    INTEGER NOT NULL,
    PRIMARY KEY (chat_id, message_id, user_id)
);
