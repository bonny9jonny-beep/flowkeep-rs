//! Чистка чата по активности: кики молчунов, неактивных, активных, новичков,
//! малоболтливых и ранее исключённых. Нужен реестр group_members: Telegram не
//! отдаёт список участников группы боту, поэтому участники запоминаются при
//! вступлении и при своих сообщениях. Участники без данных пропускаются.

use anyhow::Result;

use crate::{
    antispam, moderation, stats,
    telegram::{Message, TgClient},
    AppState,
};

/// По умолчанию молчунами считаем тех, кто не писал 30 дней.
const DEFAULT_SILENT_PERIOD: i64 = 30 * 86_400;

/// Период из аргументов: «7д», «2н» или просто число дней. None — не распознано.
fn parse_period(args: &str, default: Option<i64>) -> Option<i64> {
    let token = args.split_whitespace().next().unwrap_or("").trim();
    if token.is_empty() {
        return default;
    }
    if let Some(secs) = moderation::parse_duration(token) {
        return Some(secs);
    }
    token
        .parse::<i64>()
        .ok()
        .filter(|d| *d > 0)
        .map(|d| d * 86_400)
}

/// Кик через бан и разбан; участник уходит из реестра.
async fn kick(tg: &TgClient, state: &AppState, chat: i64, user: i64) -> Result<()> {
    tg.ban_member(chat, user, 0).await?;
    tg.unban_member(chat, user).await?;
    sqlx::query("DELETE FROM group_members WHERE chat_id = ? AND user_id = ?")
        .bind(chat)
        .bind(user)
        .execute(&state.db)
        .await?;
    Ok(())
}

/// Команды чистки. false — команда не из этого набора.
pub async fn handle_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    command: &str,
    args: &str,
) -> Result<bool> {
    if !matches!(
        command,
        "/kicksilentusers" | "/kickinactive" | "/kickactive" | "/kicknew" | "/kicklowmsg"
            | "/kickbanned" | "/wholeft"
    ) {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(true);
    };
    let chat = msg.chat.id;
    if !antispam::is_admin(tg, &state.antispam, chat, from.id).await.unwrap_or(false) {
        tg.send_message(chat, "Эта команда только для администраторов группы.", None)
            .await?;
        return Ok(true);
    }
    let args = args.trim();

    if command == "/wholeft" {
        return who_left(tg, state, chat).await;
    }

    let members: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT user_id, joined_at, last_msg_at FROM group_members WHERE chat_id = ?",
    )
    .bind(chat)
    .fetch_all(&state.db)
    .await?;
    if members.is_empty() {
        tg.send_message(
            chat,
            "Реестр участников пуст: участники начнут запоминаться с этого момента.",
            None,
        )
        .await?;
        return Ok(true);
    }
    let now = moderation::now_secs();
    let mut kicked = 0;
    let mut skipped = 0;
    match command {
        "/kicksilentusers" | "/kickinactive" => {
            if command == "/kickinactive" && args.is_empty() {
                tg.send_message(chat, "Формат: !кик неактив 30д (или число дней).", None)
                    .await?;
                return Ok(true);
            }
            let default = if command == "/kicksilentusers" {
                Some(DEFAULT_SILENT_PERIOD)
            } else {
                None
            };
            let Some(period) = parse_period(args, default) else {
                tg.send_message(
                    chat,
                    "Не удалось распознать период: используйте 30д, 2н или число дней.",
                    None,
                )
                .await?;
                return Ok(true);
            };
            for (user, joined_at, last_msg_at) in &members {
                let base = (*last_msg_at).max(*joined_at);
                if base == 0 {
                    skipped += 1;
                    continue;
                }
                if now - base > period && kick(tg, state, chat, *user).await.is_ok() {
                    kicked += 1;
                }
            }
        }
        "/kickactive" => {
            let Some(period) = parse_period(args, None) else {
                tg.send_message(chat, "Формат: !кик актив 7д.", None).await?;
                return Ok(true);
            };
            for (user, joined_at, last_msg_at) in &members {
                let base = (*last_msg_at).max(*joined_at);
                if base == 0 {
                    skipped += 1;
                    continue;
                }
                if now - base <= period && kick(tg, state, chat, *user).await.is_ok() {
                    kicked += 1;
                }
            }
        }
        "/kicknew" => {
            let Some(period) = parse_period(args, None) else {
                tg.send_message(chat, "Формат: !кик новичков 7д.", None).await?;
                return Ok(true);
            };
            for (user, joined_at, _) in &members {
                if *joined_at == 0 {
                    skipped += 1;
                    continue;
                }
                if now - *joined_at <= period && kick(tg, state, chat, *user).await.is_ok() {
                    kicked += 1;
                }
            }
        }
        "/kicklowmsg" => {
            // «Кик по смс N {период}»: меньше N сообщений за период.
            let mut parts = args.splitn(2, char::is_whitespace);
            let first = parts.next().unwrap_or("");
            let rest = parts.next().unwrap_or("").to_string();
            let Ok(n) = first.parse::<i64>() else {
                tg.send_message(
                    chat,
                    "Формат: !кик по смс 5 7д (меньше 5 сообщений за неделю).",
                    None,
                )
                .await?;
                return Ok(true);
            };
            let Some(period) = parse_period(&rest, None) else {
                tg.send_message(chat, "Формат: !кик по смс 5 7д.", None).await?;
                return Ok(true);
            };
            let period_days = (period / 86_400).max(1);
            let from_day = stats::day_of(now) - period_days + 1;
            for (user, _, _) in &members {
                let msgs: i64 = sqlx::query_scalar(
                    "SELECT COALESCE(SUM(messages), 0) FROM message_stats
                     WHERE chat_id = ? AND user_id = ? AND day >= ?",
                )
                .bind(chat)
                .bind(user)
                .bind(from_day)
                .fetch_one(&state.db)
                .await?;
                if msgs < n && kick(tg, state, chat, *user).await.is_ok() {
                    kicked += 1;
                }
            }
        }
        "/kickbanned" => {
            // Ранее исключённые, вернувшиеся в группу.
            for (user, _, _) in &members {
                let banned: Option<i64> = sqlx::query_scalar(
                    "SELECT user_id FROM group_bans WHERE chat_id = ? AND user_id = ?",
                )
                .bind(chat)
                .bind(user)
                .fetch_optional(&state.db)
                .await?;
                if banned.is_some() && kick(tg, state, chat, *user).await.is_ok() {
                    kicked += 1;
                }
            }
        }
        _ => return Ok(false),
    }
    tg.send_message(
        chat,
        &format!(
            "✅ Исключено участников: {kicked}. Пропущено из-за отсутствия данных: {skipped}."
        ),
        None,
    )
    .await?;
    Ok(true)
}

/// /wholeft: последние вышедшие и исключённые участники.
async fn who_left(tg: &TgClient, state: &AppState, chat: i64) -> Result<bool> {
    let rows: Vec<(i64, String, String, i64)> = sqlx::query_as(
        "SELECT user_id, name, kind, at FROM group_departures
         WHERE chat_id = ? ORDER BY id DESC LIMIT 30",
    )
    .bind(chat)
    .fetch_all(&state.db)
    .await?;
    let text = if rows.is_empty() {
        "Журнал выходов пуст.".to_string()
    } else {
        let mut lines = vec!["👋 <b>Недавно ушли или исключены</b>".to_string()];
        for (user, name, kind, at) in rows {
            let kind = if kind == "kicked" { "исключён" } else { "вышел" };
            let when = chrono::DateTime::from_timestamp(at, 0)
                .map(|d| d.format("%d.%m %H:%M").to_string())
                .unwrap_or_default();
            let name = if name.is_empty() {
                "участник".to_string()
            } else {
                moderation::esc(&name)
            };
            lines.push(format!(
                "• {when} — <a href=\"tg://user?id={user}\">{name}</a> ({kind})"
            ));
        }
        lines.join("\n")
    };
    tg.send_rich(chat, &text, None).await?;
    Ok(true)
}
