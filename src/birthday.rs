//! Дни рождения: сохранение даты, поздравление в чатах с анимацией игрового автомата.

use anyhow::Result;
use chrono::Datelike;

use crate::{
    moderation::{self, mention, resolve_target},
    telegram::{Message, TgClient},
    ui, AppState,
};

/// Команды дня рождения. false — команда не из этого набора.
pub async fn handle_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    command: &str,
    args: &str,
) -> Result<bool> {
    if command != "/birthday" {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(true);
    };
    let chat = msg.chat.id;
    let args = args.trim();

    if args.is_empty() {
        let row: Option<(i64, i64)> = sqlx::query_as(
            "SELECT birth_day, birth_month FROM users WHERE user_id = ?",
        )
        .bind(from.id)
        .fetch_optional(&state.db)
        .await?;
        let text = match row {
            Some((d, m)) if d > 0 && m > 0 => format!(
                "{}\nВы указали: {:02}.{:02}",
                ui::card_title("🎂", "День рождения"),
                d,
                m
            ),
            _ => "День рождения не указан. Установить: /birthday 31.12".to_string(),
        };
        tg.send_rich(chat, &text, None).await?;
        return Ok(true);
    }

    if let Some((d, m)) = parse_date(args) {
        sqlx::query("UPDATE users SET birth_day = ?, birth_month = ? WHERE user_id = ?")
            .bind(d)
            .bind(m)
            .bind(from.id)
            .execute(&state.db)
            .await?;
        tg.send_rich(
            chat,
            &format!(
                "{}\n✅ Сохранено: {:02}.{:02}",
                ui::card_title("🎂", "День рождения"),
                d,
                m
            ),
            None,
        )
        .await?;
        return Ok(true);
    }

    let Some((target, name, _)) = resolve_target(msg, args) else {
        tg.send_message(
            chat,
            "Формат: /birthday 31.12 (свою дату) или ответом на сообщение участника.",
            None,
        )
        .await?;
        return Ok(true);
    };
    let row: Option<(i64, i64)> = sqlx::query_as(
        "SELECT birth_day, birth_month FROM users WHERE user_id = ?",
    )
    .bind(target)
    .fetch_optional(&state.db)
    .await?;
    let who = mention(target, name.as_deref());
    let text = match row {
        Some((d, m)) if d > 0 && m > 0 => format!(
            "{}\n{}: {:02}.{:02}",
            ui::card_title("🎂", "День рождения"),
            who,
            d,
            m
        ),
        _ => format!("🎂 У {who} дата рождения не указана."),
    };
    tg.send_rich(chat, &text, None).await?;
    Ok(true)
}

fn parse_date(args: &str) -> Option<(i64, i64)> {
    let (d, m) = args.split_once('.')?;
    let d: i64 = d.trim().parse().ok()?;
    let m: i64 = m.trim().parse().ok()?;
    if (1..=31).contains(&d) && (1..=12).contains(&m) {
        Some((d, m))
    } else {
        None
    }
}

/// Поздравления с днём рождения в чатах, где участник состоит в реестре.
pub async fn notify_birthdays(tg: &TgClient, state: &AppState) -> Result<()> {
    let now = chrono::Utc::now();
    let (day, month, year) = (now.day() as i64, now.month() as i64, now.year() as i64);
    let rows: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT gm.chat_id, gm.user_id, gm.name FROM group_members gm
         JOIN users u ON u.user_id = gm.user_id
         WHERE u.birth_day = ? AND u.birth_month = ?",
    )
    .bind(day)
    .bind(month)
    .fetch_all(&state.db)
    .await?;
    for (chat, user, name) in rows {
        let already: Option<i64> = sqlx::query_scalar(
            "SELECT user_id FROM birthday_notified WHERE chat_id = ? AND user_id = ? AND year = ?",
        )
        .bind(chat)
        .bind(user)
        .bind(year)
        .fetch_optional(&state.db)
        .await?;
        if already.is_some() {
            continue;
        }
        let who = if name.is_empty() {
            "именинник".to_string()
        } else {
            moderation::esc(&name)
        };
        let text = format!(
            "{}\n<b>{who}</b>\n<i>Пусть год будет ярким, а чат — гостеприимным!</i>",
            ui::card_title("🎂", "С днём рождения!")
        );
        // Эффект: ролик игрового автомата, затем поздравительная карточка.
        let _ = tg.send_dice(chat, "🎰").await;
        tg.send_rich(chat, &text, None).await?;
        sqlx::query("INSERT OR IGNORE INTO birthday_notified (chat_id, user_id, year) VALUES (?, ?, ?)")
            .bind(chat)
            .bind(user)
            .bind(year)
            .execute(&state.db)
            .await?;
    }
    Ok(())
}
