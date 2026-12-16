#!/data/data/com.termux/files/usr/bin/bash
# Останавливает оба бота.
cd "$(dirname "$0")" || exit 1
for f in logs/chat.pid logs/business.pid; do
  if [ -f "$f" ]; then
    kill "$(cat "$f")" 2>/dev/null && echo "остановлен: $f"
    rm -f "$f"
  fi
done
