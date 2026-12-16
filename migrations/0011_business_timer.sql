-- Таймер в имени бизнес-аккаунта: базовое имя и флаг включения
CREATE TABLE IF NOT EXISTS bc_timers (
    business_connection_id TEXT PRIMARY KEY,
    base_name TEXT NOT NULL,
    enabled   INTEGER NOT NULL DEFAULT 1
);
