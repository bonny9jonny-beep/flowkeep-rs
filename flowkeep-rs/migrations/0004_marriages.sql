-- Браки: для каждой пары две строки (A→B и B→A), поэтому у человека ровно один супруг
CREATE TABLE IF NOT EXISTS marriages (
    user_id     INTEGER PRIMARY KEY REFERENCES users (user_id) ON DELETE CASCADE,
    spouse_id   INTEGER NOT NULL REFERENCES users (user_id) ON DELETE CASCADE,
    married_at  INTEGER NOT NULL,
    UNIQUE (spouse_id)
);
