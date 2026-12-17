-- Отношения: у каждого участника не больше одного партнёра (две строки на пару)
CREATE TABLE IF NOT EXISTS partners (
    user_id    INTEGER PRIMARY KEY,
    partner_id INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);
-- Журнал подарков: кто, кому и что
CREATE TABLE IF NOT EXISTS gifts_log (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    from_id    INTEGER NOT NULL,
    to_id      INTEGER NOT NULL,
    gift       TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
