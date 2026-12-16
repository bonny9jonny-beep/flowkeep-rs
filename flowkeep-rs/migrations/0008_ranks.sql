-- Ранги модераторов группы: 1–4. Ранг 0 — строки нет.
-- 5 — создатель группы и 4 — администратор Telegram определяются через API.
CREATE TABLE IF NOT EXISTS group_ranks (
    chat_id  INTEGER NOT NULL,
    user_id  INTEGER NOT NULL,
    rank     INTEGER NOT NULL CHECK (rank BETWEEN 1 AND 4),
    PRIMARY KEY (chat_id, user_id)
);
