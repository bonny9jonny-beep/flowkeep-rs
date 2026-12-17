-- Кубышка: вклад с процентом
CREATE TABLE IF NOT EXISTS savings (
    user_id   INTEGER PRIMARY KEY,
    principal INTEGER NOT NULL,
    since     INTEGER NOT NULL
);
-- Ферма: уровень и время последнего сбора
CREATE TABLE IF NOT EXISTS farms (
    user_id      INTEGER PRIMARY KEY,
    level        INTEGER NOT NULL,
    last_collect INTEGER NOT NULL
);
-- Кланы и их участники
CREATE TABLE IF NOT EXISTS clans (
    name     TEXT PRIMARY KEY,
    owner_id INTEGER NOT NULL,
    treasury INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS clan_members (
    user_id INTEGER PRIMARY KEY,
    clan    TEXT NOT NULL
);
-- Биржа: один курс на всех и количество акций у каждого
CREATE TABLE IF NOT EXISTS market (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    price      INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS stocks (
    user_id INTEGER PRIMARY KEY,
    qty     INTEGER NOT NULL DEFAULT 0
);
-- Глобальные баны: владелец банит по всем группам
CREATE TABLE IF NOT EXISTS global_bans (
    user_id INTEGER PRIMARY KEY,
    reason  TEXT NOT NULL DEFAULT ''
);
