-- Тексты группы: правила (key = 'rules') и приветствие (key = 'welcome')
CREATE TABLE IF NOT EXISTS group_texts (
    chat_id INTEGER NOT NULL,
    key     TEXT NOT NULL,
    body    TEXT NOT NULL,
    PRIMARY KEY (chat_id, key)
);
-- Заметки группы: короткие названия с текстом
CREATE TABLE IF NOT EXISTS group_notes (
    chat_id INTEGER NOT NULL,
    name    TEXT NOT NULL,
    body    TEXT NOT NULL,
    PRIMARY KEY (chat_id, name)
);
