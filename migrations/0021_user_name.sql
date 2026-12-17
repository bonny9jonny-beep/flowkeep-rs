-- Имя пользователя для консоли (команда players)
ALTER TABLE users ADD COLUMN name TEXT NOT NULL DEFAULT '';
