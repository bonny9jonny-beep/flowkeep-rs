-- Настройки модерации чата (лимит и срок варнов, мут по умолчанию, модер-теги).
CREATE TABLE IF NOT EXISTS group_mod_settings (
    chat_id           INTEGER PRIMARY KEY,
    warn_limit        INTEGER NOT NULL DEFAULT 3,
    warn_period_secs  INTEGER NOT NULL DEFAULT 0,
    default_mute_secs INTEGER NOT NULL DEFAULT 3600,
    show_mod_ids      INTEGER NOT NULL DEFAULT 0
);

-- Муты, поставленные ботом: учёт для /mutes, /muticheck и причин мута.
CREATE TABLE IF NOT EXISTS group_mutes (
    chat_id      INTEGER NOT NULL,
    user_id      INTEGER NOT NULL,
    reason       TEXT NOT NULL DEFAULT '',
    moderator_id INTEGER NOT NULL DEFAULT 0,
    until        INTEGER NOT NULL DEFAULT 0,
    created_at   INTEGER NOT NULL,
    PRIMARY KEY (chat_id, user_id)
);

-- Время последнего варна — для срока действия варнов.
ALTER TABLE group_warns ADD COLUMN last_warn_at INTEGER NOT NULL DEFAULT 0;

-- Модератор бана — для модер-тегов.
ALTER TABLE group_bans ADD COLUMN moderator_id INTEGER NOT NULL DEFAULT 0;
