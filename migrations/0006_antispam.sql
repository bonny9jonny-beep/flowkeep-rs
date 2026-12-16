-- Настройки антиспама для каждой группы
CREATE TABLE IF NOT EXISTS group_settings (
    chat_id         INTEGER PRIMARY KEY,
    block_links     INTEGER NOT NULL DEFAULT 0 CHECK (block_links IN (0, 1)),
    block_forwards  INTEGER NOT NULL DEFAULT 0 CHECK (block_forwards IN (0, 1)),
    block_stickers  INTEGER NOT NULL DEFAULT 0 CHECK (block_stickers IN (0, 1)),
    block_voice     INTEGER NOT NULL DEFAULT 0 CHECK (block_voice IN (0, 1)),
    -- 0 = выкл, иначе N сообщений за 10 секунд
    flood_limit     INTEGER NOT NULL DEFAULT 0 CHECK (flood_limit >= 0)
);

-- Чёрный список слов (хранится в нижнем регистре)
CREATE TABLE IF NOT EXISTS group_blacklist (
    chat_id  INTEGER NOT NULL,
    word     TEXT    NOT NULL,
    PRIMARY KEY (chat_id, word)
);

-- Предупреждения участников
CREATE TABLE IF NOT EXISTS group_warns (
    chat_id  INTEGER NOT NULL,
    user_id  INTEGER NOT NULL,
    count    INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (chat_id, user_id)
);
