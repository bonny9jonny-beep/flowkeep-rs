//! Развлечения и личное в группе: РП-действия, анкета, закладки.

use anyhow::Result;

use crate::{
    db, economy, ranks,
    telegram::{Message, TgClient, User},
    AppState,
};

/// Цена подарка по названию (для мешка).
pub fn gift_price(name: &str) -> Option<i64> {
    GIFTS.iter().find(|(g, _, _)| *g == name).map(|(_, _, p)| *p)
}

/// Действия для /rp: команда → глагол в третьем лице.
pub(crate) const ACTIONS: &[(&str, &str)] = &[
    ("обнять", "обнимает"),
    ("поцеловать", "целует"),
    ("ударить", "бьёт"),
    ("пнуть", "пинает"),
    ("погладить", "гладит"),
    ("укусить", "кусает"),
    ("дать пять", "даёт пять"),
    ("пожать руку", "жмёт руку"),
    ("похлопать", "хлопает по плечу"),
    ("подмигнуть", "подмигивает"),
    ("покормить", "кормит"),
    ("напоить", "поит"),
    ("пощекотать", "щекочет"),
    ("обнюхать", "обнюхивает"),
    ("лизнуть", "лижет"),
    ("подарить цветок", "дарит цветок"),
    ("поклониться", "кланяется"),
    ("помахать", "машет"),
    ("поздороваться", "здоровается"),
    ("похвалить", "хвалит"),
    ("пожалеть", "жалеет"),
    ("отругать", "ругает"),
    ("толкнуть", "толкает"),
    ("дать леща", "даёт леща"),
    ("ущипнуть", "щипает"),
    ("потрепать по голове", "треплет по голове"),
    ("обрызгать", "обрызгивает"),
    ("задушить в объятиях", "душит в объятиях"),
    ("взять за руку", "берёт за руку"),
    ("уложить спать", "укладывает спать"),
    ("разбудить", "будит"),
    ("посадить на колени", "сажает на колени"),
    ("угостить", "угощает"),
    ("расцеловать", "расцеловывает"),
    ("поаплодировать", "аплодирует"),
    ("испугать", "пугает"),
    ("рассмешить", "смешит"),
    ("засмущать", "смущает"),
    ("ободрить", "ободряет"),
    ("утешить", "утешает"),
    ("рассердиться", "сердится"),
    ("обидеться", "обижается"),
    ("станцевать", "танцует"),
    ("спеть", "поёт"),
    ("налить чаю", "наливает чай"),
    ("помыть", "моет"),
    ("нахмуриться", "хмурится"),
    ("захихикать", "хихикает"),
    ("закатить глаза", "закатывает глаза"),
    ("устроить сэлфи", "делает сэлфи"),
];

/// Подарки: название, значок, цена в шоколадках 🍫 (от дешёвых к дорогим).
pub(crate) const GIFTS: &[(&str, &str, i64)] = &[
    ("шарик", "🎈", 5),
    ("мороженое", "🍦", 6),
    ("кофе", "☕", 8),
    ("леденец", "🍭", 7),
    ("цветы", "🌹", 10),
    ("книга", "📚", 12),
    ("пицца", "🍕", 15),
    ("круассан", "🥐", 15),
    ("сердце", "💖", 20),
    ("открытка", "💌", 20),
    ("торт", "🎂", 25),
    ("чай", "🍵", 25),
    ("розы", "💐", 30),
    ("мишка", "🧸", 40),
    ("котик", "🐱", 50),
    ("щенок", "🐶", 50),
    ("духи", "🧴", 60),
    ("шампанское", "🍾", 80),
    ("кольцо", "💍", 100),
    ("гитара", "🎸", 120),
    ("часы", "⌚", 150),
    ("фотоаппарат", "📷", 180),
    ("корона", "👑", 300),
    ("алмаз", "💎", 500),
    ("самолёт", "✈️", 800),
    ("ламба", "🏎️", 1000),
    ("яхта", "🛥️", 2000),
    ("замок", "🏰", 3000),
    ("остров", "🏝️", 5000),
    ("ракета", "🚀", 7000),
    ("космос", "🌌", 10000),
];

fn esc_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn mention(id: i64, label: &str) -> String {
    format!("<a href=\"tg://user?id={id}\">{}</a>", esc_html(label))
}

fn display(u: &User) -> String {
    u.first_name.clone().unwrap_or_else(|| "участник".to_string())
}

/// Команды РП, анкеты и закладок. Для остальных возвращает false.
pub async fn handle_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    command: &str,
    args: &str,
) -> Result<bool> {
    if !matches!(command, "/rp" | "/anketa" | "/bmsave" | "/bm" | "/bmlist" | "/bmdel" | "/gift" | "/gifts" | "/giftlog" | "/id") {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(true);
    };
    let chat = msg.chat.id;
    let args = args.trim();
    let reply_user = msg.reply_to_message.as_ref().and_then(|r| r.from.clone());

    match command {
        "/rp" => {
            let key = args.to_lowercase();
            let Some((_, verb)) = ACTIONS.iter().find(|(name, _)| *name == key) else {
                let list: Vec<&str> = ACTIONS.iter().map(|(n, _)| *n).collect();
                tg.send_message(chat, &format!("Действия: {}. Пример: ответом на сообщение /rp обнять", list.join(", ")), None).await?;
                return Ok(true);
            };
            let Some(target) = reply_user else {
                tg.send_message(chat, "Ответьте на сообщение того, с кем хотите действовать.", None).await?;
                return Ok(true);
            };
            tg.send_message(chat, &format!("{} {verb} {}", display(from), display(&target)), None).await?;
        }
        "/anketa" => {
            let who = reply_user.unwrap_or_else(|| from.clone());
            let rank = ranks::effective_rank(tg, state, chat, who.id).await.unwrap_or(0);
            let warns: i64 = sqlx::query_scalar("SELECT count FROM group_warns WHERE chat_id = ? AND user_id = ?")
                .bind(chat)
                .bind(who.id)
                .fetch_optional(&state.db)
                .await?
                .unwrap_or(0);
            let text = format!(
                "👤 {}\nID: {}\nРанг: {rank} из 5\nПредупреждений: {warns} из 3",
                display(&who),
                who.id
            );
            tg.send_message(chat, &text, None).await?;
        }
        "/bmsave" => {
            if args.is_empty() {
                tg.send_message(chat, "Формат: ответом на сообщение /bmsave название", None).await?;
                return Ok(true);
            }
            let body = msg
                .reply_to_message
                .as_ref()
                .and_then(|r| r.text.clone().or_else(|| r.caption.clone()));
            let Some(body) = body else {
                tg.send_message(chat, "Ответьте командой на текстовое сообщение.", None).await?;
                return Ok(true);
            };
            sqlx::query("INSERT OR REPLACE INTO user_bookmarks (chat_id, user_id, name, body) VALUES (?, ?, ?, ?)")
                .bind(chat)
                .bind(from.id)
                .bind(args)
                .bind(body)
                .execute(&state.db)
                .await?;
            tg.send_message(chat, &format!("Закладка «{args}» сохранена."), None).await?;
        }
        "/bm" => {
            let body: Option<String> = sqlx::query_scalar(
                "SELECT body FROM user_bookmarks WHERE chat_id = ? AND user_id = ? AND name = ?",
            )
            .bind(chat)
            .bind(from.id)
            .bind(args)
            .fetch_optional(&state.db)
            .await?;
            let text = body.unwrap_or_else(|| format!("Закладки «{args}» нет. Список: /bmlist"));
            tg.send_message(chat, &text, None).await?;
        }
        "/bmlist" => {
            let names: Vec<(String,)> = sqlx::query_as(
                "SELECT name FROM user_bookmarks WHERE chat_id = ? AND user_id = ? ORDER BY name",
            )
            .bind(chat)
            .bind(from.id)
            .fetch_all(&state.db)
            .await?;
            let text = if names.is_empty() {
                "Закладок нет. Сохранить: ответом /bmsave название".to_string()
            } else {
                format!("Ваши закладки: {}", names.into_iter().map(|(n,)| n).collect::<Vec<_>>().join(", "))
            };
            tg.send_message(chat, &text, None).await?;
        }
        "/gifts" => {
            let lines: Vec<String> = GIFTS
                .iter()
                .map(|(name, icon, price)| format!("{icon} {name} — {price} 🍫"))
                .collect();
            tg.send_message(
                chat,
                &format!("🎁 Подарки:\n{}\nДарить ответом: /gift название", lines.join("\n")),
                None,
            )
            .await?;
        }
        "/id" => {
            // Ответом на сообщение — данные автора; с @ником — если бот его знает; иначе свои.
            let (uid, username, name) = if let Some(t) = reply_user.clone() {
                (t.id, t.username.clone(), display(&t))
            } else if !args.is_empty() {
                match crate::moderation::resolve_target(msg, args) {
                    Some((id, uname, who)) => (id, uname, who),
                    None => {
                        tg.send_message(chat, "Не знаю такого участника. Ответьте на его сообщение или укажите @ник, которого бот уже видел.", None).await?;
                        return Ok(true);
                    }
                }
            } else {
                (from.id, from.username.clone(), display(from))
            };
            let nick = username.map(|u| format!("@{u}")).unwrap_or_else(|| "нет".to_string());
            let text = format!("👤 Имя: {name}\n🔗 Ник: {nick}\n🆔 ID: {uid}\n💬 ID чата: {chat}");
            tg.send_message(chat, &text, None).await?;
        }
        "/giftlog" => {
            let rows: Vec<(String, i64)> = sqlx::query_as(
                "SELECT gift, COUNT(*) FROM gifts_log WHERE to_id = ? GROUP BY gift ORDER BY COUNT(*) DESC",
            )
            .bind(from.id)
            .fetch_all(&state.db)
            .await?;
            let text = if rows.is_empty() {
                "Подарков пока нет.".to_string()
            } else {
                let lines: Vec<String> = rows
                    .iter()
                    .map(|(gift, n)| {
                        let icon = GIFTS.iter().find(|(g, _, _)| g == gift).map(|(_, i, _)| *i).unwrap_or("🎁");
                        format!("{icon} {gift} × {n}")
                    })
                    .collect();
                format!("🎁 Вам подарили:\n{}", lines.join("\n"))
            };
            tg.send_message(chat, &text, None).await?;
        }
        "/gift" => {
            let key = args.to_lowercase();
            let Some((_, icon, price)) = GIFTS.iter().find(|(name, _, _)| *name == key) else {
                tg.send_message(chat, "Такого подарка нет. Список: /gifts", None).await?;
                return Ok(true);
            };
            // Адресат: ответом на сообщение, либо партнёр по отношениям.
            let (target_id, target_label) = match reply_user.filter(|t| t.id != from.id) {
                Some(t) => (t.id, display(&t)),
                None => match match crate::relations::partner_of(&state.db, from.id).await? {
                    Some(p) => Some(p),
                    None => crate::economy::spouse_of(&state.db, from.id).await?,
                } {
                    Some(pid) => (pid, "партнёр".to_string()),
                    None => {
                        tg.send_message(chat, "Ответьте на сообщение того, кому дарите, или подарите партнёру.", None)
                            .await?;
                        return Ok(true);
                    }
                },
            };
            db::ensure_user(&state.db, from.id).await?;
            db::ensure_user(&state.db, target_id).await?;
            if economy::transfer(&state.db, from.id, target_id, *price).await? {
                sqlx::query("INSERT INTO gifts_log (from_id, to_id, gift, created_at) VALUES (?, ?, ?, ?)")
                    .bind(from.id)
                    .bind(target_id)
                    .bind(key.as_str())
                    .bind(std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0))
                    .execute(&state.db)
                    .await?;
                let text = format!(
                    "{} дарит {} {icon} {key}. Потрачено {price} 🍫",
                    esc_html(&display(from)),
                    mention(target_id, &target_label)
                );
                tg.send_rich(chat, &text, None).await?;
            } else {
                tg.send_message(chat, &format!("Не хватает шоколадок: нужно {price} 🍫."), None).await?;
            }
        }
        "/bmdel" => {
            let done = sqlx::query("DELETE FROM user_bookmarks WHERE chat_id = ? AND user_id = ? AND name = ?")
                .bind(chat)
                .bind(from.id)
                .bind(args)
                .execute(&state.db)
                .await?
                .rows_affected()
                > 0;
            let text = if done { "Закладка удалена." } else { "Такой закладки нет." };
            tg.send_message(chat, text, None).await?;
        }
        _ => {}
    }
    Ok(true)
}
