//! Дни рождения: сохранение даты, поздравление в чатах с анимацией игрового автомата.

use anyhow::Result;
use chrono::Datelike;

use crate::{
    moderation::{self, mention, resolve_target},
    telegram::{CallbackQuery, Message, TgClient},
    ui, AppState,
};
use serde_json::{json, Value};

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
            _ => format!("{}\nДата не указана.", ui::card_title("🎂", "День рождения")),
        };
        let markup = json!({ "inline_keyboard": [[
            { "text": "✏️ Установить дату", "callback_data": "birthday:set" }
        ]]});
        tg.send_rich(chat, &text, Some(markup)).await?;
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

/// Кнопки дня рождения: установить дату выбором месяца и дня.
pub async fn handle_callback(tg: &TgClient, state: &AppState, q: CallbackQuery) -> Result<()> {
    let Some(data) = q.data.as_deref() else {
        return Ok(());
    };
    let Some(m) = q.message.as_ref() else {
        return Ok(());
    };
    let chat = m.chat.id;
    if data == "birthday:set" {
        let mut rows: Vec<Value> = Vec::new();
        for chunk in (1..=12).collect::<Vec<i64>>().chunks(3) {
            rows.push(
                chunk
                    .iter()
                    .map(|month| {
                        json!({ "text": format!("{month:02}"), "callback_data": format!("birthday:month:{month}") })
                    })
                    .collect(),
            );
        }
        tg.edit_rich(chat, m.message_id, "🎂 Выберите месяц:", Some(json!({ "inline_keyboard": rows })))
            .await?;
    } else if let Some(rest) = data.strip_prefix("birthday:month:") {
        let month: i64 = rest.parse().unwrap_or(0);
        let mut rows: Vec<Value> = Vec::new();
        for chunk in (1..=31).collect::<Vec<i64>>().chunks(5) {
            rows.push(
                chunk
                    .iter()
                    .map(|day| {
                        json!({ "text": format!("{day:02}"), "callback_data": format!("birthday:day:{month}:{day}") })
                    })
                    .collect(),
            );
        }
        tg.edit_rich(
            chat,
            m.message_id,
            &format!("🎂 Месяц {month:02}. Выберите день:"),
            Some(json!({ "inline_keyboard": rows })),
        )
        .await?;
    } else if let Some(rest) = data.strip_prefix("birthday:day:") {
        let mut parts = rest.split(':');
        let month: i64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let day: i64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        if day > 0 && month > 0 {
            sqlx::query("UPDATE users SET birth_day = ?, birth_month = ? WHERE user_id = ?")
                .bind(day)
                .bind(month)
                .bind(q.from.id)
                .execute(&state.db)
                .await?;
            let text = format!(
                "{}\n✅ Сохранено: {:02}.{:02}",
                ui::card_title("🎂", "День рождения"),
                day,
                month
            );
            tg.edit_rich(chat, m.message_id, &text, None).await?;
        }
    } else {
        return Ok(());
    }
    tg.answer_callback(&q.id, "").await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::parse_date;

    #[test]
    fn parses_day_and_month() {
        assert_eq!(parse_date("31.12"), Some((31, 12)));
        assert_eq!(parse_date("1.1"), Some((1, 1)));
        assert_eq!(parse_date("31.12.2009"), None);
        assert_eq!(parse_date("32.13"), None);
        assert_eq!(parse_date("привет"), None);
    }
}
