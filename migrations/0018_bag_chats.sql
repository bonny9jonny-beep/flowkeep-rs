-- Ежедневный мешочек: когда последний раз получен
CREATE TABLE IF NOT EXISTS bag_claims (
    user_id    INTEGER PRIMARY KEY,
    last_claim INTEGER NOT NULL
);
-- Группы, где бот работает: нужны глобальному бану
CREATE TABLE IF NOT EXISTS known_chats (
    chat_id INTEGER PRIMARY KEY
);
