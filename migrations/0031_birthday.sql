-- День рождения пользователя (0 — не указан).
ALTER TABLE users ADD COLUMN birth_day INTEGER NOT NULL DEFAULT 0;
ALTER TABLE users ADD COLUMN birth_month INTEGER NOT NULL DEFAULT 0;

-- Отметка об отправленном поздравлении, чтобы не дублировать.
CREATE TABLE IF NOT EXISTS birthday_notified (
    chat_id INTEGER NOT NULL,
    user_id INTEGER NOT NULL,
    year    INTEGER NOT NULL,
    PRIMARY KEY (chat_id, user_id, year)
);
