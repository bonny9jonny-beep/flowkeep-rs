-- Ириски: баланс и время последнего ежедневного бонуса
CREATE TABLE IF NOT EXISTS balances (
    user_id     INTEGER PRIMARY KEY REFERENCES users (user_id) ON DELETE CASCADE,
    iris        INTEGER NOT NULL DEFAULT 0 CHECK (iris >= 0),
    last_daily  INTEGER NOT NULL DEFAULT 0
);

-- Журнал всех движений Ирисок (переводы, бонусы, покупки)
CREATE TABLE IF NOT EXISTS transactions (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    from_user   INTEGER,
    to_user     INTEGER,
    amount      INTEGER NOT NULL CHECK (amount > 0),
    kind        TEXT    NOT NULL,
    created_at  INTEGER NOT NULL
);

-- Купленные дома (один дом каждого вида на пользователя)
CREATE TABLE IF NOT EXISTS user_houses (
    user_id     INTEGER NOT NULL REFERENCES users (user_id) ON DELETE CASCADE,
    house_code  TEXT    NOT NULL,
    bought_at   INTEGER NOT NULL,
    PRIMARY KEY (user_id, house_code)
);

-- Платежи Telegram Stars. charge_id уникален: повторная доставка не зачислит дважды
CREATE TABLE IF NOT EXISTS star_payments (
    charge_id   TEXT    PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users (user_id) ON DELETE CASCADE,
    stars       INTEGER NOT NULL,
    iris        INTEGER NOT NULL,
    paid_at     INTEGER NOT NULL
);
