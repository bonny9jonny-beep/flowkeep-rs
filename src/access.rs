//! Доступ команд (ДК) и исключения (ЛДК).
//! Каждой команде из каталога задаётся минимальный ранг: 0 — всем, 1–5 — от ранга,
//! 6 — выключена. Исключение ЛДК даёт участнику команду независимо от ДК.
//! Команды вне каталога (модерация, настройки) не меняются этим модулем.

use anyhow::Result;

use crate::{
    antispam,
    moderation::{mention, resolve_target},
    ranks,
    telegram::{Message, TgClient},
    AppState,
};

/// Уровень «выключено».
pub const OFF: i64 = 6;

/// Настраиваемые команды. Порядок задаёт номера в списке.
pub const CATALOG: &[(&str, &str)] = &[
    ("stats", "стата"),
    ("top", "топ"),
    ("dice", "кубик"),
    ("coin", "монетка"),
    ("ttt", "крестики-нолики"),
    ("balance", "баланс"),
    ("daily", "бонусы"),
    ("pay", "передать"),
    ("shop", "магазин"),
    ("buy", "купить"),
    ("marry", "брак"),
    ("spouse", "мой брак"),
    ("divorce", "развод"),
    ("wedding", "свадьба"),
    ("houses", "мои дома"),
    ("currency", "шоколадки"),
    ("games", "игры"),
    ("menu", "меню"),
    ("help", "команды"),
];

fn in_catalog(key: &str) -> bool {
    CATALOG.iter().any(|(k, _)| *k == key)
}

/// Номер (с 1) или ключ/название команды → ключ каталога.
fn key_from_token(token: &str) -> Option<&'static str> {
    let t = token.trim().to_lowercase();
    if let Ok(n) = t.parse::<usize>() {
        return CATALOG.get(n.checked_sub(1)?).map(|(k, _)| *k);
    }
    CATALOG
        .iter()
        .find(|(k, l)| *k == t.as_str() || *l == t.as_str())
        .map(|(k, _)| *k)
}

fn describe(level: i64) -> String {
    match level {
        0 => "всем".to_string(),
        OFF => "выключена".to_string(),
        n => format!("от ранга {n}"),
    }
}

async fn level_of(state: &AppState, chat: i64, key: &str) -> Result<i64> {
    let level: Option<i64> =
        sqlx::query_scalar("SELECT min_rank FROM group_cmd_access WHERE chat_id = ? AND command = ?")
            .bind(chat)
            .bind(key)
            .fetch_optional(&state.db)
            .await?;
    Ok(level.unwrap_or(0))
}

async fn excepted(state: &AppState, chat: i64, key: &str, user: i64) -> Result<bool> {
    let row: Option<(i64,)> = sqlx::query_as(
        "SELECT 1 FROM group_cmd_exceptions WHERE chat_id = ? AND command = ? AND user_id = ?",
    )
    .bind(chat)
    .bind(key)
    .bind(user)
    .fetch_optional(&state.db)
    .await?;
    Ok(row.is_some())
}

/// Может ли пользователь выполнить команду каталога в этой группе.
pub async fn allowed(tg: &TgClient, state: &AppState, chat: i64, user: i64, key: &str) -> Result<bool> {
    if excepted(state, chat, key, user).await? {
        return Ok(true);
    }
    let level = level_of(state, chat, key).await?;
    if level == 0 {
        return Ok(true);
    }
    if level >= OFF {
        return Ok(false);
    }
    Ok(ranks::effective_rank(tg, state, chat, user).await? >= level)
}

/// Групповой фильтр: true — команду нужно молча не выполнять.
pub async fn blocked(tg: &TgClient, state: &AppState, msg: &Message, command: &str) -> Result<bool> {
    let key = command.trim_start_matches('/');
    if !in_catalog(key) {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(false);
    };
    Ok(!allowed(tg, state, msg.chat.id, from.id, key).await?)
}

async fn require_admin(tg: &TgClient, state: &AppState, chat: i64, user: i64) -> Result<bool> {
    let ok = antispam::is_admin(tg, &state.antispam, chat, user).await.unwrap_or(false);
    if !ok {
        tg.send_message(chat, "Эта команда только для администраторов группы.", None).await?;
    }
    Ok(ok)
}

async fn set_level(state: &AppState, chat: i64, key: &str, level: i64) -> Result<()> {
    if level == 0 {
        sqlx::query("DELETE FROM group_cmd_access WHERE chat_id = ? AND command = ?")
            .bind(chat)
            .bind(key)
            .execute(&state.db)
            .await?;
    } else {
        sqlx::query(
            "INSERT INTO group_cmd_access (chat_id, command, min_rank) VALUES (?, ?, ?)
             ON CONFLICT(chat_id, command) DO UPDATE SET min_rank = excluded.min_rank",
        )
        .bind(chat)
        .bind(key)
        .bind(level)
        .execute(&state.db)
        .await?;
    }
    Ok(())
}

/// Команды доступа. false — команда не из этого набора.
pub async fn handle_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    command: &str,
    args: &str,
) -> Result<bool> {
    if !matches!(
        command,
        "/acl" | "/acl_on" | "/acl_off" | "/myacl" | "/exc_add" | "/exc_del" | "/acl_reset"
    ) {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(true);
    };
    let chat = msg.chat.id;
    let args = args.trim();

    match command {
        "/myacl" => show_mine(tg, state, chat, from.id).await?,
        "/acl" if args.is_empty() => show_all(tg, state, chat).await?,
        _ if !require_admin(tg, state, chat, from.id).await? => {}
        "/acl" => {
            // «погода 2» / «3 0» / «мой брак 6»: последнее слово — уровень.
            let parsed = args
                .rsplit_once(char::is_whitespace)
                .and_then(|(tok, lvl)| Some((key_from_token(tok)?, lvl.parse::<i64>().ok()?)));
            match parsed {
                Some((key, level)) if (0..=OFF).contains(&level) => {
                    set_level(state, chat, key, level).await?;
                    let label = label_of(key);
                    tg.send_message(chat, &format!("✅ {label}: {}.", describe(level)), None)
                        .await?;
                }
                _ => {
                    tg.send_message(
                        chat,
                        "Формат: !дк погода 2 (уровни: 0 — всем, 1–5 — от ранга, 6 — выключено). Номер команды тоже подходит.",
                        None,
                    )
                    .await?;
                }
            }
        }
        "/acl_on" | "/acl_off" => {
            let level = if command == "/acl_on" { 0 } else { OFF };
            match key_from_token(args) {
                Some(key) => {
                    set_level(state, chat, key, level).await?;
                    let label = label_of(key);
                    tg.send_message(chat, &format!("✅ {label}: {}.", describe(level)), None).await?;
                }
                None => {
                    tg.send_message(chat, "Укажите команду: +дк погода (номер или название).", None)
                        .await?;
                }
            }
        }
        "/exc_add" | "/exc_del" => {
            let mut parts = args.splitn(2, char::is_whitespace);
            let token = parts.next().unwrap_or("");
            let rest = parts.next().unwrap_or("").to_string();
            let Some(key) = key_from_token(token) else {
                tg.send_message(chat, "Укажите команду: +Лдк погода @user (или ответом).", None)
                    .await?;
                return Ok(true);
            };
            let Some((target, name, _)) = resolve_target(msg, &rest) else {
                tg.send_message(chat, "Ответьте на сообщение участника или укажите его id.", None)
                    .await?;
                return Ok(true);
            };
            let who = mention(target, name.as_deref());
            let label = label_of(key);
            if command == "/exc_add" {
                sqlx::query("INSERT OR IGNORE INTO group_cmd_exceptions (chat_id, command, user_id) VALUES (?, ?, ?)")
                    .bind(chat)
                    .bind(key)
                    .bind(target)
                    .execute(&state.db)
                    .await?;
                tg.send_rich(chat, &format!("✅ {who} может использовать «{label}» без ограничений.")
                    , None)
                    .await?;
            } else {
                sqlx::query("DELETE FROM group_cmd_exceptions WHERE chat_id = ? AND command = ? AND user_id = ?")
                    .bind(chat)
                    .bind(key)
                    .bind(target)
                    .execute(&state.db)
                    .await?;
                tg.send_rich(chat, &format!("{who}: исключение для «{label}» снято."), None).await?;
            }
        }
        _ => {
            // /acl_reset [команда]: без аргумента — сброс всего, включая исключения.
            if args.is_empty() {
                sqlx::query("DELETE FROM group_cmd_access WHERE chat_id = ?")
                    .bind(chat)
                    .execute(&state.db)
                    .await?;
                sqlx::query("DELETE FROM group_cmd_exceptions WHERE chat_id = ?")
                    .bind(chat)
                    .execute(&state.db)
                    .await?;
                tg.send_message(chat, "✅ Доступ команд сброшен: всем команды доступны.", None).await?;
            } else if let Some(key) = key_from_token(args) {
                set_level(state, chat, key, 0).await?;
                tg.send_message(chat, &format!("✅ {}: доступ сброшен.", label_of(key)), None).await?;
            } else {
                tg.send_message(chat, "Не нашёл такую команду.", None).await?;
            }
        }
    }
    Ok(true)
}

fn label_of(key: &str) -> &'static str {
    CATALOG.iter().find(|(k, _)| *k == key).map(|(_, l)| *l).unwrap_or("команда")
}

async fn show_all(tg: &TgClient, state: &AppState, chat: i64) -> Result<()> {
    let rows: Vec<(String, i64)> =
        sqlx::query_as("SELECT command, min_rank FROM group_cmd_access WHERE chat_id = ?")
            .bind(chat)
            .fetch_all(&state.db)
            .await?;
    let mut lines = vec!["Доступ команд (номер — команда — кто может):".to_string()];
    for (i, (key, label)) in CATALOG.iter().enumerate() {
        let level = rows
            .iter()
            .find(|(k, _)| k.as_str() == *key)
            .map(|(_, l)| *l)
            .unwrap_or(0);
        lines.push(format!("{}. {} — {}", i + 1, label, describe(level)));
    }
    lines.push(String::new());
    lines.push("Изменить: !дк погода 2 (от ранга 2), !дк 3 0 (всем), !дк 5 6 (выключить).".to_string());
    lines.push("Исключение для участника: +Лдк погода (ответом на его сообщение).".to_string());
    tg.send_message(chat, &lines.join("\n"), None).await?;
    Ok(())
}

async fn show_mine(tg: &TgClient, state: &AppState, chat: i64, user: i64) -> Result<()> {
    let rank = ranks::effective_rank(tg, state, chat, user).await?;
    let levels: Vec<(String, i64)> =
        sqlx::query_as("SELECT command, min_rank FROM group_cmd_access WHERE chat_id = ?")
            .bind(chat)
            .fetch_all(&state.db)
            .await?;
    let exc: Vec<(String,)> =
        sqlx::query_as("SELECT command FROM group_cmd_exceptions WHERE chat_id = ? AND user_id = ?")
            .bind(chat)
            .bind(user)
            .fetch_all(&state.db)
            .await?;
    let mut lines = vec![format!("Ваш ранг: {rank}. Доступные команды:")];
    for (key, label) in CATALOG {
        let level = levels
            .iter()
            .find(|(k, _)| k.as_str() == *key)
            .map(|(_, l)| *l)
            .unwrap_or(0);
        let ok = exc.iter().any(|(k,)| k.as_str() == *key)
            || level == 0
            || (level < OFF && rank >= level);
        lines.push(format!("{} {}", if ok { "✅" } else { "⛔" }, label));
    }
    tg.send_message(chat, &lines.join("\n"), None).await?;
    Ok(())
}
