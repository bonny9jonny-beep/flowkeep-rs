//! Статистика сообщений группы: /stats (своя или ответом на чужое сообщение) и /top.
//! Дни считаются по московскому времени (UTC+3).

use anyhow::Result;

use crate::{db::Db, telegram::{Message, TgClient}, AppState};

const MSK_OFFSET_SECS: i64 = 3 * 3600;
const TOP_LIMIT: i64 = 10;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn mention(id: i64, name: &str) -> String {
    let name = if name.is_empty() { "игрок" } else { name };
    format!("<a href=\"tg://user?id={id}\">{}</a>", esc(name))
}

/// Номер дня по МСК для UNIX-времени.
pub fn day_of(ts: i64) -> i64 {
    (ts + MSK_OFFSET_SECS).div_euclid(86_400)
}

/// Учитывает одно сообщение. Имя обновляется при каждом сообщении.
pub async fn record(db: &Db, chat: i64, user: i64, name: &str, ts: i64) -> Result<()> {
    sqlx::query(
        "INSERT INTO message_stats (chat_id, user_id, day, messages, name) VALUES (?, ?, ?, 1, ?)
         ON CONFLICT(chat_id, user_id, day) DO UPDATE SET
            messages = messages + 1,
            name = excluded.name",
    )
    .bind(chat)
    .bind(user)
    .bind(day_of(ts))
    .bind(name)
    .execute(db)
    .await?;
    // Реестр чистки: фиксируем последнюю активность; joined_at не затираем.
    sqlx::query(
        "INSERT INTO group_members (chat_id, user_id, name, joined_at, last_msg_at) VALUES (?, ?, ?, 0, ?)
         ON CONFLICT(chat_id, user_id) DO UPDATE SET last_msg_at = excluded.last_msg_at, name = excluded.name",
    )
    .bind(chat)
    .bind(user)
    .bind(name)
    .bind(ts)
    .execute(db)
    .await?;
    Ok(())
}

/// (сегодня, 7 дней, 30 дней, всего)
async fn user_totals(db: &Db, chat: i64, user: i64, today: i64) -> Result<(i64, i64, i64, i64)> {
    let row: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT
            COALESCE(SUM(CASE WHEN day = ? THEN messages END), 0),
            COALESCE(SUM(CASE WHEN day >= ? THEN messages END), 0),
            COALESCE(SUM(CASE WHEN day >= ? THEN messages END), 0),
            COALESCE(SUM(messages), 0)
         FROM message_stats WHERE chat_id = ? AND user_id = ?",
    )
    .bind(today)
    .bind(today - 6)
    .bind(today - 29)
    .bind(chat)
    .bind(user)
    .fetch_one(db)
    .await?;
    Ok(row)
}

/// Лидеры чата начиная с from_day: (user_id, имя, сообщений).
async fn top_rows(db: &Db, chat: i64, from_day: i64) -> Result<Vec<(i64, String, i64)>> {
    let rows: Vec<(i64, String, i64)> = sqlx::query_as(
        "SELECT user_id, COALESCE(MAX(name), ''), SUM(messages) AS total
         FROM message_stats WHERE chat_id = ? AND day >= ?
         GROUP BY user_id ORDER BY total DESC LIMIT ?",
    )
    .bind(chat)
    .bind(from_day)
    .bind(TOP_LIMIT)
    .fetch_all(db)
    .await?;
    Ok(rows)
}

/// Команды статистики группы. false — команда не из этого набора.
pub async fn handle_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    command: &str,
    args: &str,
) -> Result<bool> {
    if command != "/stats" && command != "/top" {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(true);
    };
    let chat = msg.chat.id;
    let today = day_of(msg.date);

    if command == "/stats" {
        // Ответом на чужое сообщение показываем статистику того человека.
        let target = msg
            .reply_to_message
            .as_ref()
            .and_then(|r| r.from.as_ref())
            .unwrap_or(from);
        let (day, week, month, total) = user_totals(&state.db, chat, target.id, today).await?;
        let name = target.first_name.as_deref().unwrap_or("");
        let text = format!(
            "{}{}{}{}{}{}",
            crate::ui::card_title("📊", &format!("Статистика {}", mention(target.id, name))),
            crate::ui::divider(),
            crate::ui::stat_row("Сегодня", &day.to_string()),
            crate::ui::stat_row("За 7 дней", &week.to_string()),
            crate::ui::stat_row("За 30 дней", &month.to_string()),
            crate::ui::stat_row("Всего", &total.to_string()),
        );
        tg.send_rich(chat, &text, None).await?;
        return Ok(true);
    }

    let (title, from_day) = match args.trim().to_lowercase().as_str() {
        "неделя" | "week" => ("за 7 дней", today - 6),
        "месяц" | "month" => ("за 30 дней", today - 29),
        "все" | "всё" | "всего" | "all" => ("за всё время", i64::MIN / 2),
        _ => ("за сегодня", today),
    };
    let rows = top_rows(&state.db, chat, from_day).await?;
    if rows.is_empty() {
        tg.send_message(chat, "Пока данных нет. Статистика считается с того момента, как бот появился в чате.", None)
            .await?;
        return Ok(true);
    }
    let mut out = format!(
        "{}{}",
        crate::ui::card_title("🏆", &format!("Топ чата {title}")),
        crate::ui::divider()
    );
    for (i, (user, name, total)) in rows.iter().enumerate() {
        let place = match i {
            0 => "🥇".to_string(),
            1 => "🥈".to_string(),
            2 => "🥉".to_string(),
            n => format!("{}.", n + 1),
        };
        out.push_str(&format!("{place} {} — {total}\n", mention(*user, name)));
    }
    out.push_str(&crate::ui::card_footer("Периоды: !топ неделя, !топ месяц, !топ все"));
    tg.send_rich(chat, out.trim_end(), None).await?;
    Ok(true)
}
