//! Экономика: Шоколадки 🍫, ежедневный бонус, переводы, дома и покупка Шоколадок за Telegram Stars.
//! Все изменения баланса идут в одной транзакции вместе с записью в журнал.

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde_json::json;
use sqlx::SqliteConnection;

use crate::{
    db,
    telegram::{CallbackQuery, Message, PreCheckoutQuery, TgClient},
    AppState,
};

pub const DAILY_REWARD: i64 = 100;
pub const DAILY_COOLDOWN_SECS: i64 = 86_400;

pub struct House {
    pub code: &'static str,
    pub name: &'static str,
    pub price: i64,
}

pub const HOUSES: &[House] = &[
    House { code: "shack", name: "🛖 Шалаш", price: 500 },
    House { code: "cottage", name: "🏡 Коттедж", price: 5_000 },
    House { code: "villa", name: "🏰 Вилла", price: 50_000 },
];

/// Пакет Шоколадок за Stars. Stars — целое число, валюта XTR.
pub struct StarPack {
    pub stars: i64,
    pub iris: i64,
}

pub const STAR_PACKS: &[StarPack] = &[
    StarPack { stars: 10, iris: 100 },
    StarPack { stars: 50, iris: 600 },
    StarPack { stars: 100, iris: 1_400 },
];

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn pack_by_payload(payload: &str) -> Option<&'static StarPack> {
    let stars: i64 = payload.strip_prefix("stars:")?.parse().ok()?;
    STAR_PACKS.iter().find(|p| p.stars == stars)
}

fn human_duration(secs: i64) -> String {
    let h = secs / 3600;
    let m = ((secs % 3600) / 60).max(1);
    if h == 0 {
        format!("{m} мин")
    } else {
        format!("{h} ч {m} мин")
    }
}

/// Склонение: plural(5, ["день", "дня", "дней"]) -> "дней".
fn plural<'a>(n: i64, forms: [&'a str; 3]) -> &'a str {
    let n = n.abs() % 100;
    let last = n % 10;
    if (11..=19).contains(&n) {
        forms[2]
    } else if last == 1 {
        forms[0]
    } else if (2..=4).contains(&last) {
        forms[1]
    } else {
        forms[2]
    }
}

// ------------------------------------------------------------ работа с БД

async fn credit_tx(conn: &mut SqliteConnection, user: i64, amount: i64) -> Result<()> {
    sqlx::query(
        "INSERT INTO balances (user_id, iris, last_daily) VALUES (?, ?, 0)
         ON CONFLICT(user_id) DO UPDATE SET iris = iris + excluded.iris",
    )
    .bind(user)
    .bind(amount)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Списание только при достаточном балансе. false — денег не хватило.
async fn debit_tx(conn: &mut SqliteConnection, user: i64, amount: i64) -> Result<bool> {
    let res = sqlx::query("UPDATE balances SET iris = iris - ? WHERE user_id = ? AND iris >= ?")
        .bind(amount)
        .bind(user)
        .bind(amount)
        .execute(&mut *conn)
        .await?;
    Ok(res.rows_affected() == 1)
}

async fn record_tx(
    conn: &mut SqliteConnection,
    from: Option<i64>,
    to: Option<i64>,
    amount: i64,
    kind: &str,
    now: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO transactions (from_user, to_user, amount, kind, created_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(from)
    .bind(to)
    .bind(amount)
    .bind(kind)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub async fn balance(db: &db::Db, user: i64) -> Result<i64> {
    let value: Option<i64> =
        sqlx::query_scalar("SELECT iris FROM balances WHERE user_id = ?")
            .bind(user)
            .fetch_optional(db)
            .await?;
    Ok(value.unwrap_or(0))
}

pub enum DailyOutcome {
    Claimed { reward: i64, balance: i64 },
    Wait { secs_left: i64 },
}

pub async fn claim_daily(db: &db::Db, user: i64, now: i64) -> Result<DailyOutcome> {
    let mut tx = db.begin().await?;
    let last: Option<i64> =
        sqlx::query_scalar("SELECT last_daily FROM balances WHERE user_id = ?")
            .bind(user)
            .fetch_optional(&mut *tx)
            .await?;
    let last = last.unwrap_or(0);
    if now - last < DAILY_COOLDOWN_SECS {
        return Ok(DailyOutcome::Wait {
            secs_left: DAILY_COOLDOWN_SECS - (now - last),
        });
    }
    let premium_until: Option<i64> =
        sqlx::query_scalar("SELECT until FROM premium WHERE user_id = ?")
            .bind(user)
            .fetch_optional(&mut *tx)
            .await?;
    let reward = if premium_until.unwrap_or(0) > now {
        DAILY_REWARD * 2
    } else {
        DAILY_REWARD
    };
    sqlx::query(
        "INSERT INTO balances (user_id, iris, last_daily) VALUES (?, ?, ?)
         ON CONFLICT(user_id) DO UPDATE SET
            iris = iris + excluded.iris,
            last_daily = excluded.last_daily",
    )
    .bind(user)
    .bind(reward)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    record_tx(&mut tx, None, Some(user), reward, "daily", now).await?;
    tx.commit().await?;
    Ok(DailyOutcome::Claimed {
        reward,
        balance: balance(db, user).await?,
    })
}

/// Перевод. false — у отправителя не хватает Шоколадок.
pub async fn transfer(db: &db::Db, from: i64, to: i64, amount: i64) -> Result<bool> {
    let now = now_secs();
    let mut tx = db.begin().await?;
    if !debit_tx(&mut tx, from, amount).await? {
        return Ok(false);
    }
    credit_tx(&mut tx, to, amount).await?;
    record_tx(&mut tx, Some(from), Some(to), amount, "transfer", now).await?;
    tx.commit().await?;
    Ok(true)
}

pub enum BuyOutcome {
    Bought(&'static str),
    AlreadyOwned,
    NotEnough,
}

pub async fn buy_house(db: &db::Db, user: i64, house: &House) -> Result<BuyOutcome> {
    let now = now_secs();
    let mut tx = db.begin().await?;
    let owned: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM user_houses WHERE user_id = ? AND house_code = ?",
    )
    .bind(user)
    .bind(house.code)
    .fetch_one(&mut *tx)
    .await?;
    if owned > 0 {
        return Ok(BuyOutcome::AlreadyOwned);
    }
    if !debit_tx(&mut tx, user, house.price).await? {
        return Ok(BuyOutcome::NotEnough);
    }
    sqlx::query("INSERT INTO user_houses (user_id, house_code, bought_at) VALUES (?, ?, ?)")
        .bind(user)
        .bind(house.code)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    record_tx(&mut tx, Some(user), None, house.price, "house", now).await?;
    tx.commit().await?;
    Ok(BuyOutcome::Bought(house.name))
}

pub async fn owned_houses(db: &db::Db, user: i64) -> Result<Vec<String>> {
    let codes: Vec<String> =
        sqlx::query_scalar("SELECT house_code FROM user_houses WHERE user_id = ? ORDER BY bought_at")
            .bind(user)
            .fetch_all(db)
            .await?;
    Ok(codes
        .iter()
        .filter_map(|code| HOUSES.iter().find(|h| h.code == code.as_str()).map(|h| h.name.to_string()))
        .collect())
}

/// Зачисление оплаты Stars. false — такой платёж уже был зачислен.
async fn record_star_payment(
    db: &db::Db,
    user: i64,
    charge_id: &str,
    pack: &StarPack,
) -> Result<bool> {
    let now = now_secs();
    let mut tx = db.begin().await?;
    let res = sqlx::query(
        "INSERT INTO star_payments (charge_id, user_id, stars, iris, paid_at)
         VALUES (?, ?, ?, ?, ?) ON CONFLICT(charge_id) DO NOTHING",
    )
    .bind(charge_id)
    .bind(user)
    .bind(pack.stars)
    .bind(pack.iris)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    if res.rows_affected() == 0 {
        return Ok(false);
    }
    credit_tx(&mut tx, user, pack.iris).await?;
    record_tx(&mut tx, None, Some(user), pack.iris, "stars", now).await?;
    tx.commit().await?;
    Ok(true)
}

// ------------------------------------------------------------ Telegram

/// Цель перевода: ответ на сообщение или /pay <id> <сумма>.
fn parse_pay(msg: &Message, args: &str) -> Option<(i64, i64)> {
    if let Some(target) = msg
        .reply_to_message
        .as_ref()
        .and_then(|r| r.from.as_ref())
    {
        let amount: i64 = args.split_whitespace().next()?.parse().ok()?;
        return Some((target.id, amount));
    }
    let mut parts = args.split_whitespace();
    let to: i64 = parts.next()?.parse().ok()?;
    let amount: i64 = parts.next()?.parse().ok()?;
    Some((to, amount))
}

/// Команды экономики. false — команда не из этого набора.
pub async fn handle_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    command: &str,
    args: &str,
) -> Result<bool> {
    let Some(from) = msg.from.as_ref() else {
        return Ok(false);
    };
    let user = from.id;
    let chat_id = msg.chat.id;

    let known = matches!(
        command,
        "/balance" | "/daily" | "/pay" | "/shop" | "/buy" | "/houses" | "/stars" | "/marry" | "/divorce" | "/spouse" | "/premium"
    );
    if !known {
        return Ok(false);
    }
    db::ensure_user(&state.db, user).await?;

    match command {
        "/balance" => {
            let b = balance(&state.db, user).await?;
            let text = format!(
                "{}\n{}",
                crate::ui::card_title("💰", "Баланс"),
                crate::ui::stat_row("Сейчас", &format!("{b} 🍫"))
            );
            tg.send_rich(chat_id, &text, None).await?;
        }

        "/daily" => {
            let text = match claim_daily(&state.db, user, now_secs()).await? {
                DailyOutcome::Claimed { reward, balance } => {
                    format!("Бонус получен: +{reward} 🍫\nБаланс: {balance} 🍫")
                }
                DailyOutcome::Wait { secs_left } => {
                    format!("Бонус уже получен. Следующий будет доступен через {}.", human_duration(secs_left))
                }
            };
            tg.send_message(chat_id, &text, None).await?;
        }

        "/pay" => {
            let Some((to, amount)) = parse_pay(msg, args) else {
                tg.send_rich(
                    chat_id,
                    "Перевод: ответьте на сообщение игрока и напишите <code>/pay 50</code>.\nИли укажите id: <code>/pay &lt;id&gt; 50</code>",
                    None,
                )
                .await?;
                return Ok(true);
            };
            if amount <= 0 {
                tg.send_message(chat_id, "Сумма должна быть больше нуля.", None).await?;
            } else if to == user {
                tg.send_message(chat_id, "Нельзя переводить самому себе.", None).await?;
            } else {
                db::ensure_user(&state.db, to).await?;
                let text = if transfer(&state.db, user, to, amount).await? {
                    format!("Переведено {amount} 🍫")
                } else {
                    "Недостаточно Шоколадок для перевода.".to_string()
                };
                tg.send_message(chat_id, &text, None).await?;
            }
        }

        "/shop" => {
            let mut out = String::from("<b>Дома</b>\nПокупка за Шоколадки.\n\n");
            for h in HOUSES {
                out.push_str(&format!("• {} — {} 🍫, <code>/buy {}</code>\n", h.name, h.price, h.code));
            }
            out.push_str("\nШоколадки за Telegram Stars можно купить в личке: <code>/stars</code>");
            tg.send_rich(chat_id, out.trim_end(), None).await?;
        }

        "/buy" => {
            let code = args.trim();
            let Some(house) = HOUSES.iter().find(|h| h.code == code) else {
                let codes = HOUSES
                    .iter()
                    .map(|h| format!("<code>{}</code>", h.code))
                    .collect::<Vec<_>>()
                    .join(", ");
                tg.send_rich(chat_id, &format!("Такого дома нет. Доступные коды: {codes}"), None)
                    .await?;
                return Ok(true);
            };
            let text = match buy_house(&state.db, user, house).await? {
                BuyOutcome::Bought(name) => format!("Теперь у вас есть {name}."),
                BuyOutcome::AlreadyOwned => format!("У вас уже есть {}.", house.name),
                BuyOutcome::NotEnough => format!("Не хватает Шоколадок: нужно {} 🍫", house.price),
            };
            tg.send_message(chat_id, &text, None).await?;
        }

        "/houses" => {
            let houses = owned_houses(&state.db, user).await?;
            let text = if houses.is_empty() {
                "Домов пока нет. Посмотрите <code>/shop</code>".to_string()
            } else {
                let list = houses.iter().map(|h| format!("• {h}")).collect::<Vec<_>>().join("\n");
                format!("<b>Ваши дома</b>\n{list}")
            };
            tg.send_rich(chat_id, &text, None).await?;
        }

        "/stars" => {
            if msg.chat.kind != "private" {
                tg.send_message(chat_id, "Покупка Шоколадок доступна в личке с ботом.", None).await?;
                return Ok(true);
            }
            for pack in STAR_PACKS {
                tg.send_stars_invoice(
                    chat_id,
                    &format!("{} 🍫 Шоколадок", pack.iris),
                    &format!("Пополнение баланса: {} Шоколадок за {} ⭐", pack.iris, pack.stars),
                    &format!("stars:{}", pack.stars),
                    pack.stars,
                )
                .await?;
            }
        }

        "/premium" => {
            let until = premium_until(&state.db, user).await?;
            let now = now_secs();
            let status = if until > now {
                let days = (until - now + 86_399) / 86_400;
                format!("Активен ещё {days} {}.", plural(days, ["день", "дня", "дней"]))
            } else {
                "Сейчас не активен.".to_string()
            };
            let text = format!(
                "<b>Премиум</b>\n{status}\n\nЕжедневный бонус удваивается.\nЦена: {PREMIUM_PRICE_STARS} ⭐ на {PREMIUM_DAYS} {}.",
                plural(PREMIUM_DAYS, ["день", "дня", "дней"])
            );
            tg.send_rich(chat_id, &text, None).await?;
            if msg.chat.kind == "private" {
                send_premium_invoice(tg, chat_id).await?;
            }
        }

        "/marry" => {
            let target = msg
                .reply_to_message
                .as_ref()
                .and_then(|r| r.from.as_ref())
                .filter(|u| !u.is_bot && u.id != user);
            let Some(target) = target else {
                tg.send_rich(chat_id, "Ответьте на сообщение того, кому делаете предложение: <code>/marry</code>", None)
                    .await?;
                return Ok(true);
            };
            db::ensure_user(&state.db, target.id).await?;
            if spouse_of(&state.db, user).await?.is_some() || spouse_of(&state.db, target.id).await?.is_some() {
                tg.send_message(chat_id, "Кто-то из вас уже в браке.", None).await?;
                return Ok(true);
            }
            if balance(&state.db, user).await? < WEDDING_COST {
                tg.send_message(chat_id, &format!("Не хватает Шоколадок: свадьба стоит {WEDDING_COST} 🍫"), None).await?;
                return Ok(true);
            }
            let text = format!(
                "💍 {} делает предложение {}.\nСвадьба стоит {WEDDING_COST} 🍫, платит предложивший.",
                mention(user, from.first_name.as_deref()),
                mention(target.id, target.first_name.as_deref())
            );
            let markup = json!({ "inline_keyboard": [[
                { "text": "Да", "callback_data": format!("wd:y:{user}:{}", target.id) },
                { "text": "Нет", "callback_data": format!("wd:n:{user}:{}", target.id) }
            ]]});
            tg.send_rich(chat_id, &text, Some(markup)).await?;
        }

        "/divorce" => {
            let text = if divorce(&state.db, user).await? {
                "Брак расторгнут.".to_string()
            } else {
                "Вы не состоите в браке.".to_string()
            };
            tg.send_message(chat_id, &text, None).await?;
        }

        "/spouse" => match spouse_of(&state.db, user).await? {
            Some(spouse) => {
                let text = format!("Ваш супруг: {}", mention(spouse, None));
                tg.send_rich(chat_id, &text, None).await?;
            }
            None => {
                tg.send_message(chat_id, "Вы не состоите в браке.", None).await?;
            }
        },

        _ => {}
    }
    Ok(true)
}

/// Telegram спрашивает перед списанием Stars. Отвечаем в течение 10 секунд.
pub async fn handle_pre_checkout(tg: &TgClient, q: PreCheckoutQuery) -> Result<()> {
    let ok = if q.invoice_payload == PREMIUM_PAYLOAD {
        q.total_amount == PREMIUM_PRICE_STARS && q.currency == "XTR"
    } else {
        pack_by_payload(&q.invoice_payload)
            .map(|p| q.total_amount == p.stars && q.currency == "XTR")
            .unwrap_or(false)
    };
    tg.answer_pre_checkout(&q.id, ok).await
}

/// Оплата прошла: зачисляем Шоколадки по нашей таблице пакетов, а не по данным из payload.
pub async fn handle_successful_payment(tg: &TgClient, state: &AppState, msg: Message) -> Result<()> {
    let (Some(from), Some(payment)) = (msg.from.as_ref(), msg.successful_payment.as_ref()) else {
        return Ok(());
    };
    let chat_id = msg.chat.id;
    if payment.invoice_payload == PREMIUM_PAYLOAD {
        db::ensure_user(&state.db, from.id).await?;
        let text = if extend_premium(&state.db, from.id, &payment.telegram_payment_charge_id, now_secs()).await? {
            format!("Премиум продлён на {PREMIUM_DAYS} дней.")
        } else {
            "Этот платёж уже учтён.".to_string()
        };
        tg.send_message(chat_id, &text, None).await?;
        return Ok(());
    }
    let Some(pack) = pack_by_payload(&payment.invoice_payload) else {
        tg.send_message(
            chat_id,
            "Оплата получена, но товар не распознан. Напишите администратору.",
            None,
        )
        .await?;
        return Ok(());
    };
    db::ensure_user(&state.db, from.id).await?;
    if record_star_payment(&state.db, from.id, &payment.telegram_payment_charge_id, pack).await? {
        tg.send_message(chat_id, &format!("Спасибо! Зачислено {} 🍫", pack.iris), None)
            .await?;
    }
    Ok(())
}

// ------------------------------------------------------------ свадьбы

pub const WEDDING_COST: i64 = 500;

pub enum MarryOutcome {
    Married,
    AlreadyMarried,
    NotEnough,
}

fn esc_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Упоминание через ссылку tg://, работает без username.
fn mention(id: i64, name: Option<&str>) -> String {
    format!("<a href=\"tg://user?id={id}\">{}</a>", esc_html(name.unwrap_or("игрок")))
}

pub async fn spouse_of(db: &db::Db, user: i64) -> Result<Option<i64>> {
    let spouse: Option<i64> =
        sqlx::query_scalar("SELECT spouse_id FROM marriages WHERE user_id = ?")
            .bind(user)
            .fetch_optional(db)
            .await?;
    Ok(spouse)
}

/// Брак и списание стоимости свадьбы в одной транзакции.
pub async fn marry(db: &db::Db, a: i64, b: i64, cost: i64, now: i64) -> Result<MarryOutcome> {
    let mut tx = db.begin().await?;
    let busy: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM marriages WHERE user_id IN (?, ?)")
        .bind(a)
        .bind(b)
        .fetch_one(&mut *tx)
        .await?;
    if busy > 0 {
        return Ok(MarryOutcome::AlreadyMarried);
    }
    if !debit_tx(&mut tx, a, cost).await? {
        return Ok(MarryOutcome::NotEnough);
    }
    sqlx::query("INSERT INTO marriages (user_id, spouse_id, married_at) VALUES (?, ?, ?), (?, ?, ?)")
        .bind(a)
        .bind(b)
        .bind(now)
        .bind(b)
        .bind(a)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    record_tx(&mut tx, Some(a), None, cost, "wedding", now).await?;
    tx.commit().await?;
    Ok(MarryOutcome::Married)
}

/// Развод. false — человек не состоял в браке.
pub async fn divorce(db: &db::Db, user: i64) -> Result<bool> {
    let Some(spouse) = spouse_of(db, user).await? else {
        return Ok(false);
    };
    sqlx::query("DELETE FROM marriages WHERE user_id IN (?, ?)")
        .bind(user)
        .bind(spouse)
        .execute(db)
        .await?;
    Ok(true)
}

/// Кнопки предложения: wd:y:{предложивший}:{адресат} и wd:n:...
/// Состояние не хранится: адресат и предложивший зашиты в callback_data,
/// а проверки делаются в момент нажатия.
pub async fn handle_wedding_callback(tg: &TgClient, state: &AppState, cq: CallbackQuery) -> Result<()> {
    let data = cq.data.clone().unwrap_or_default();
    let parts: Vec<&str> = data.split(':').collect();
    let ids = (
        parts.get(2).and_then(|s| s.parse::<i64>().ok()),
        parts.get(3).and_then(|s| s.parse::<i64>().ok()),
    );
    let (Some(proposer), Some(target)) = ids else {
        return tg.answer_callback(&cq.id, "Некорректная кнопка").await;
    };
    if cq.from.id != target {
        return tg.answer_callback(&cq.id, "Это предложение не для вас").await;
    }
    let Some(msg) = cq.message.as_ref() else {
        return tg.answer_callback(&cq.id, "Сообщение недоступно").await;
    };
    let (chat_id, message_id) = (msg.chat.id, msg.message_id);

    match parts.get(1).copied() {
        Some("y") => match marry(&state.db, proposer, target, WEDDING_COST, now_secs()).await? {
            MarryOutcome::Married => {
                tg.answer_callback(&cq.id, "Поздравляем!").await?;
                let text = format!(
                    "💒 {} и {} теперь в браке.",
                    mention(proposer, None),
                    mention(target, cq.from.first_name.as_deref())
                );
                tg.edit_rich(chat_id, message_id, &text, None).await
            }
            MarryOutcome::AlreadyMarried => {
                tg.answer_callback(&cq.id, "Кто-то из вас уже в браке").await?;
                tg.edit_rich(chat_id, message_id, "Кто-то из вас уже в браке.", None)
                    .await
            }
            MarryOutcome::NotEnough => {
                tg.answer_callback(&cq.id, "У предложившего не хватает Шоколадок").await?;
                tg.edit_rich(
                    chat_id,
                    message_id,
                    &format!("Свадьба не состоялась: не хватает Шоколадок ({WEDDING_COST} 🍫)."),
                    None,
                )
                .await
            }
        },
        Some("n") => {
            tg.answer_callback(&cq.id, "").await?;
            tg.edit_rich(chat_id, message_id, "Предложение отклонено.", None).await
        }
        _ => tg.answer_callback(&cq.id, "Некорректная кнопка").await,
    }
}

// ------------------------------------------------------------ премиум

pub const PREMIUM_PRICE_STARS: i64 = 150;
pub const PREMIUM_DAYS: i64 = 30;
pub const PREMIUM_PAYLOAD: &str = "premium:30";

/// До какого момента действует премиум (0 — не было).
pub async fn premium_until(db: &db::Db, user: i64) -> Result<i64> {
    let until: Option<i64> = sqlx::query_scalar("SELECT until FROM premium WHERE user_id = ?")
        .bind(user)
        .fetch_optional(db)
        .await?;
    Ok(until.unwrap_or(0))
}

/// Продление премиума на PREMIUM_DAYS. false — этот платёж уже был учтён.
async fn extend_premium(db: &db::Db, user: i64, charge_id: &str, now: i64) -> Result<bool> {
    let mut tx = db.begin().await?;
    let res = sqlx::query(
        "INSERT INTO star_payments (charge_id, user_id, stars, iris, paid_at)
         VALUES (?, ?, ?, 0, ?) ON CONFLICT(charge_id) DO NOTHING",
    )
    .bind(charge_id)
    .bind(user)
    .bind(PREMIUM_PRICE_STARS)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    if res.rows_affected() == 0 {
        return Ok(false);
    }
    let current: Option<i64> = sqlx::query_scalar("SELECT until FROM premium WHERE user_id = ?")
        .bind(user)
        .fetch_optional(&mut *tx)
        .await?;
    let until = current.unwrap_or(0).max(now) + PREMIUM_DAYS * 86_400;
    sqlx::query(
        "INSERT INTO premium (user_id, until) VALUES (?, ?)
         ON CONFLICT(user_id) DO UPDATE SET until = excluded.until",
    )
    .bind(user)
    .bind(until)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

pub async fn send_premium_invoice(tg: &TgClient, chat_id: i64) -> Result<()> {
    tg.send_stars_invoice(
        chat_id,
        "👑 Премиум на 30 дней",
        "Ежедневный бонус удваивается 🎁",
        PREMIUM_PAYLOAD,
        PREMIUM_PRICE_STARS,
    )
    .await
}

/// Счета на все пакеты Шоколадок (для /stars и меню).
pub async fn send_star_invoices(tg: &TgClient, chat_id: i64) -> Result<()> {
    for pack in STAR_PACKS {
        tg.send_stars_invoice(
            chat_id,
            &format!("{} 🍫 Шоколадок", pack.iris),
            &format!("Пополнение баланса: {} Шоколадок за {} ⭐", pack.iris, pack.stars),
            &format!("stars:{}", pack.stars),
            pack.stars,
        )
        .await?;
    }
    Ok(())
}

// ------------------------------------------------------------ ставки

/// Списывает ставку. false — Шоколадок не хватает.
pub async fn place_bet(db: &db::Db, user: i64, amount: i64) -> Result<bool> {
    let now = now_secs();
    let mut tx = db.begin().await?;
    if !debit_tx(&mut tx, user, amount).await? {
        return Ok(false);
    }
    record_tx(&mut tx, Some(user), None, amount, "bet", now).await?;
    tx.commit().await?;
    Ok(true)
}

/// Начисляет выигрыш или возвращает ставку (kind: "win" или "refund").
pub async fn payout(db: &db::Db, user: i64, amount: i64, kind: &str) -> Result<()> {
    let now = now_secs();
    let mut tx = db.begin().await?;
    credit_tx(&mut tx, user, amount).await?;
    record_tx(&mut tx, None, Some(user), amount, kind, now).await?;
    tx.commit().await?;
    Ok(())
}
