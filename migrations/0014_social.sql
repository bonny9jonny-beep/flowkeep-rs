-- Закладки участника в группе: название -> текст сообщения
CREATE TABLE IF NOT EXISTS user_bookmarks (
    chat_id INTEGER NOT NULL,
    user_id INTEGER NOT NULL,
    name    TEXT NOT NULL,
    body    TEXT NOT NULL,
    PRIMARY KEY (chat_id, user_id, name)
);
