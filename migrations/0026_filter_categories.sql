-- Дополнительные категории фильтра: ссылки на другие чаты, теги/упоминания, сообщения ботов.
ALTER TABLE group_settings ADD COLUMN block_chats INTEGER NOT NULL DEFAULT 0;
ALTER TABLE group_settings ADD COLUMN block_tags INTEGER NOT NULL DEFAULT 0;
ALTER TABLE group_settings ADD COLUMN block_bots INTEGER NOT NULL DEFAULT 0;
