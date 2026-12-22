-- Глобальные роли сети чатов: модератор (rank 2) и администратор (rank 4)
-- действуют во всех известных боту чатах.
CREATE TABLE IF NOT EXISTS global_roles (
    user_id    INTEGER PRIMARY KEY,
    role       TEXT NOT NULL,
    name       TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL
);
