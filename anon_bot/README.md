# Anon Telegram bot

Отдельный Rust crate для анонимного общения через Telegram-бота. Он не обменивает реальные контакты: собеседники видят только внутренний ник, тег и public UUID. Реальный `telegram_id` хранится только для приватного маршрута бота и никогда не попадает в callback data, публичные карточки или логи обработчиков.

## Архитектура

- `src/main.rs` — `tokio`, `tracing`, пул `sqlx::AnyPool`, `teloxide::Dispatcher` и `dptree`.
- `src/config.rs` — токен, `DATABASE_URL`, целевая группа, администраторы и лимиты.
- `src/db/` — репозитории и миграции. SQLite — по умолчанию; для Postgres есть отдельная миграция.
- `src/handlers/` — команды, профиль, saved peers, диалоги, групповые посты, DM-ссылки, callbacks и администратор.
- `src/services/` — matchmaking, rate-limit, валидация ников и маршрутизация сообщений.
- `src/ui/` — inline-клавиатуры с public ID/tokens вместо реальных ID.

### Идентичность и сохранение

`users.id` — внутренний числовой ID, `users.public_id` — UUID для общения с другими пользователями. `telegram_id` используется только для обращения к Telegram. Ник и тег уникальны без учёта регистра; есть зарезервированные системные метки и cooldown на смену. Локальное имя собеседника хранится в `saved_peers.local_alias` и не меняет его глобальный ник.

Сохранение работает как два directed row: `pending` -> взаимный `mutual` в транзакции. После mutual можно открыть диалог, изменить локальный alias, удалить связь или заблокировать пользователя.

### Маршрутизация

`/search` помещает пользователя в `matchmaking_queue`; при нахождении пары создаётся `dialog_sessions` с нормализованной парой `user_a_id < user_b_id`. Частичный unique index не допускает два active dialog для одной пары.

Текст, фото, видео, голосовые и стикеры копируются через `copy_message` с `protect_content`. `anon_messages` хранит обе пары `(chat_id, message_id)`: исходную и скопированную. При reply бот находит запись по chat/message ID получателя и использует противоположный message ID как цель reply. Запись также проверяется по `dialog_id` и участнику.

Групповой пост проходит preview -> confirm. Режим `nick` подписывает «ник [@тег]», режим `anon` скрывает даже этот alias. Для медиа исходное сообщение копируется, а служебное сообщение с кнопками создаётся отдельно. `group_posts.target_chat_id` и `group_message_id` позволяют сопоставить callback с постом; callback data содержит только public ID.

DM-приглашение — одноразовый `dm_links.token` и deep link `https://t.me/<bot>?start=to_<token>`. Получатель видит alias отправителя и кнопки «Ответить», «Сохранить», «Заблокировать», «Репорт».

## Запуск

```bash
cd anon_bot
cp .env.example .env
# заполните BOT_TOKEN, TARGET_GROUP_ID и ADMIN_IDS
cargo run
```

SQLite создаёт `anon_bot.db`, включает `WAL`, `foreign_keys` и `busy_timeout = 10000` для каждого connection. Для Postgres:

```bash
DATABASE_URL=postgres://user:password@host:5432/anon_bot cargo run
```

Миграции выбираются по схеме URL: `migrations/sqlite` или `migrations/postgres`.

## Команды

- `/start`, `/help`, `/profile`
- `/nick <ник>`, `/tag <тег>`, `/bio <текст>`
- `/search`, `/next`, `/stop`, `/save`
- `/saved`, `/open <public_id>`, `/alias <public_id> <имя>`, `/unsave <public_id>`
- `/block [public_id]`, `/unblock <public_id>`
- `/group [nick|anon] [thread:ID] текст` — групповой пост; можно ответить командой на медиа
- `/dm <public_id>` — анонимное приглашение в ЛС
- `/ban <public_id>`, `/unban <public_id>`, `/stats`, `/broadcast <текст>` — только для `ADMIN_IDS`

## Проверки

```bash
cargo check
cargo test
```

Тесты покрывают валидацию ников, разбор group options, двусторонний reply mapping, применение SQLite-миграций и переход saved peer в `mutual`.

## Нюансы teloxide и SQLx

- В teloxide 0.12 `MessageId` — это `i32`, уникальный внутри chat. `copy_message(target, source, message_id)` возвращает новый `MessageId`; его нужно сохранить вместе с target chat ID. Для reply в этой версии используется setter `reply_to_message_id`; в новых версиях teloxide аналогичная возможность называется `ReplyParameters`.
- `message_thread_id` в этой версии имеет тип `i32`. Он передаётся и в `copy_message`, и в `send_message` для forum topic. В БД ID хранится как `BIGINT`, перед приведением выполняется checked conversion.
- Flood control приходит как `RequestError::RetryAfter(Duration)` (также доступен `retry_after()`). `send_text_with_retry` спит указанное время и повторяет ограниченное число попыток. Для mass broadcast нужна очередь с backoff, jitter и обработкой `BotBlocked` отдельно от остальных ошибок.
- SQL в репозиториях использует нативные `$1`, `$2`, …: Postgres понимает их напрямую, SQLite поддерживает числовые `$NNN`-параметры. Не смешивайте `?` и `$N` в одних запросах.
- SQLite PRAGMA выполняются в `after_connect`, поэтому `busy_timeout` действует на каждом connection, а не только на первом. `sqlite::memory:` использует один connection, иначе каждая connection видит свою базу.

## Production checklist

Это working scaffold, а не готовый к эксплуатации сервис. Перед production нужно:

1. Вынести rate-limit и matchmaking queue из in-memory в Redis или transactional DB store; добавить distributed locking для двух одновременных `/search`.
2. Добавить persistent outbox для сообщений, recovery pending group posts и idempotency keys.
3. Для webhooks развернуть HTTPS на сервере; long polling не требует публичного ingress из песочницы.
4. Хранить токен в secrets manager, ограничить права бота в целевой группе и настроить audit log без реальных ID и текста сообщений.
5. Добавить интеграционные тесты с Telegram sandbox, обработку `BotBlocked`, миграции Postgres в CI и политику хранения данных/согласия пользователей.
