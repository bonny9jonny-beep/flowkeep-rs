-- История курса шоколада: по одной точке на каждый час
CREATE TABLE IF NOT EXISTS market_history (
    ts    INTEGER PRIMARY KEY,
    price INTEGER NOT NULL
);
