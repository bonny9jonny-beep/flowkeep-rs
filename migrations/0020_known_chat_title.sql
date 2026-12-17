-- Название группы для консоли (команда chats)
ALTER TABLE known_chats ADD COLUMN title TEXT NOT NULL DEFAULT '';
