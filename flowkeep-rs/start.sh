#!/data/data/com.termux/files/usr/bin/bash
# Запускает два бота из одного проекта: обычный (.env.chat) и бизнес (.env.business).
cd "$(dirname "$0")" || exit 1
BIN=./target/release/flowkeep-rs

[ -x "$BIN" ] || { echo "Нет сборки. Сначала: cargo build --release"; exit 1; }
[ -f .env.chat ] && [ -f .env.business ] || { echo "Нужны файлы .env.chat и .env.business"; exit 1; }

mkdir -p logs
./stop.sh >/dev/null 2>&1

ENV_FILE=.env.chat ROLE=chat nohup "$BIN" >> logs/chat.log 2>&1 &
echo $! > logs/chat.pid
sleep 4   # даём первому процессу применить миграции, прежде чем стартует второй
ENV_FILE=.env.business ROLE=business nohup "$BIN" >> logs/business.log 2>&1 &
echo $! > logs/business.pid

echo "Оба бота запущены."
echo "Логи: logs/chat.log и logs/business.log"
