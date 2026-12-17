//! Экономика шоколадок: дуэли, репутация, чеки, розыгрыши.
//! Все деньги — через economy::place_bet и economy::payout, баланс общий с остальными играми.

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use rand::Rng;
use serde_json::{json, Value};

use crate::{
    db, economy,
    ranks,
    telegram::{CallbackQuery, Message, TgClient, User},
    AppState,
};

const MAX_STAKE: i64 = 1000;
const CHEQUE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn mention(id: i64, label: &str) -> String {
    format!("<a href=\"tg://user?id={id}\">{}</a>", esc(label))
}

fn name_of(u: &User) -> String {
    u.first_name.clone().unwrap_or_else(|| "участник".to_string())
}

fn no_markup() -> Value {
    json!({ "inline_keyboard": [] })
}

fn random_code() -> String {
    let mut rng = rand::thread_rng();
    (0..10).map(|_| CHEQUE_ALPHABET[rng.gen_range(0..CHEQUE_ALPHABET.len())] as char).collect()
}

/// Команды дуэлей, репутации, чеков и розыгрышей. Для остальных возвращает false.
pub async fn handle_command(tg: &TgClient, state: &AppState, msg: &Message, command: &str, args: &str) -> Result<bool> {
    if !matches!(command, "/duel" | "/rep" | "/check" | "/cash" | "/giveaway" | "/giveend") {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else { return Ok(true) };
    let chat = msg.chat.id;
    let args = args.trim();
    let reply_user = msg.reply_to_message.as_ref().and_then(|r| r.from.clone());

    match command {
        "/duel" => {
            let Some(target) = reply_user.filter(|t| t.id != from.id && !t.is_bot) else {
                tg.send_message(chat, "Формат: ответом на сообщение соперника /duel сумма", None).await?;
                return Ok(true);
            };
            let stake: i64 = args.parse().unwrap_or(0);
            if !(1..=MAX_STAKE).contains(&stake) {
                tg.send_message(chat, "Ставка от 1 до 1000 🍫.", None).await?;
                return Ok(true);
            }
            db::ensure_user(&state.db, from.id).await?;
            db::ensure_user(&state.db, target.id).await?;
            if economy::balance(&state.db, from.id).await? < stake {
                tg.send_message(chat, "У вас не хватает шоколадок на эту ставку.", None).await?;
                return Ok(true);
            }
            let markup = json!({ "inline_keyboard": [[
                { "text": "⚔️ Принять", "callback_data": format!("du:y:{}:{}:{stake}", from.id, target.id) },
                { "text": "🏳️ Отказ", "callback_data": format!("du:n:{}:{}:{stake}", from.id, target.id) }
            ]]});
            let text = format!(
                "⚔️ {} вызывает {} на дуэль: ставка {stake} 🍫 с каждого. Ответить может только {}.",
                mention(from.id, &name_of(from)),
                mention(target.id, &name_of(&target)),
                mention(target.id, "вызванный")
            );
            tg.send_rich(chat, &text, Some(markup)).await?;
        }
        "/rep" => match reply_user {
            None => {
                let score: i64 = sqlx::query_scalar("SELECT score FROM reputation WHERE chat_id = ? AND user_id = ?")
                    .bind(chat)
                    .bind(from.id)
                    .fetch_optional(&state.db)
                    .await?
                    .unwrap_or(0);
                tg.send_message(chat, &format!("⭐ Ваша репутация: {score}"), None).await?;
            }
            Some(target) => {
                if target.id == from.id || target.is_bot {
                    tg.send_message(chat, "Репутацию можно поднять только другому участнику.", None).await?;
                    return Ok(true);
                }
                let day = now_secs() / 86_400;
                let already = sqlx::query("INSERT OR IGNORE INTO rep_log (chat_id, from_id, to_id, day) VALUES (?, ?, ?, ?)")
                    .bind(chat)
                    .bind(from.id)
                    .bind(target.id)
                    .bind(day)
                    .execute(&state.db)
                    .await?
                    .rows_affected()
                    == 0;
                if already {
                    tg.send_message(chat, "Сегодня вы уже поднимали этому участнику репутацию.", None).await?;
                    return Ok(true);
                }
                sqlx::query(
                    "INSERT INTO reputation (chat_id, user_id, score) VALUES (?, ?, 1)
                     ON CONFLICT(chat_id, user_id) DO UPDATE SET score = score + 1",
                )
                .bind(chat)
                .bind(target.id)
                .execute(&state.db)
                .await?;
                tg.send_rich(chat, &format!("⭐ {} повысил репутацию {}", mention(from.id, &name_of(from)), mention(target.id, &name_of(&target))), None).await?;
            }
        },
        "/check" => {
            let stake: i64 = args.parse().unwrap_or(0);
            if !(1..=MAX_STAKE).contains(&stake) {
                tg.send_message(chat, "Формат: /check сумма (от 1 до 1000 🍫). Код придёт в личку.", None).await?;
                return Ok(true);
            }
            db::ensure_user(&state.db, from.id).await?;
            if !economy::place_bet(&state.db, from.id, stake).await? {
                tg.send_message(chat, "Не хватает шоколадок на чек.", None).await?;
                return Ok(true);
            }
            let code = random_code();
            sqlx::query("INSERT INTO cheques (code, amount, creator_id, used_by, created_at) VALUES (?, ?, ?, NULL, ?)")
                .bind(&code)
                .bind(stake)
                .bind(from.id)
                .bind(now_secs())
                .execute(&state.db)
                .await?;
            tg.send_message(from.id, &format!("🧾 Чек на {stake} 🍫\nКод: {code}\nОбналичить: /cash {code}"), None).await?;
            tg.send_message(chat, "🧾 Чек создан, код отправлен вам в личку.", None).await?;
        }
        "/cash" => {
            let code = args.to_uppercase();
            let row: Option<(i64, Option<i64>)> = sqlx::query_as("SELECT amount, used_by FROM cheques WHERE code = ?")
                .bind(&code)
                .fetch_optional(&state.db)
                .await?;
            let text = match row {
                None => "Такого чека нет.".to_string(),
                Some((_, Some(_))) => "Этот чек уже обналичен.".to_string(),
                Some((amount, None)) => {
                    db::ensure_user(&state.db, from.id).await?;
                    let res = sqlx::query("UPDATE cheques SET used_by = ? WHERE code = ? AND used_by IS NULL")
                        .bind(from.id)
                        .bind(&code)
                        .execute(&state.db)
                        .await?;
                    if res.rows_affected() == 0 {
                        "Этот чек уже обналичен.".to_string()
                    } else {
                        economy::payout(&state.db, from.id, amount, "cheque").await?;
                        format!("🧾 Чек обналичен: +{amount} 🍫")
                    }
                }
            };
            tg.send_message(chat, &text, None).await?;
        }
        "/giveaway" => {
            if ranks::effective_rank(tg, state, chat, from.id).await.unwrap_or(0) < 1 {
                tg.send_message(chat, "Розыгрыш может запустить только модератор.", None).await?;
                return Ok(true);
            }
            let stake: i64 = args.parse().unwrap_or(0);
            if !(1..=MAX_STAKE).contains(&stake) {
                tg.send_message(chat, "Формат: /giveaway сумма (от 1 до 1000 🍫)", None).await?;
                return Ok(true);
            }
            db::ensure_user(&state.db, from.id).await?;
            if !economy::place_bet(&state.db, from.id, stake).await? {
                tg.send_message(chat, "Не хватает шоколадок на розыгрыш.", None).await?;
                return Ok(true);
            }
            let markup = json!({ "inline_keyboard": [[{ "text": "🎉 Участвовать", "callback_data": "gw:join" }]]});
            let sent = tg
                .send_rich(chat, &format!("🎉 Розыгрыш {stake} 🍫! Нажмите кнопку, чтобы участвовать. Завершить: ответом на это сообщение /giveend"), Some(markup))
                .await?;
            sqlx::query("INSERT INTO giveaways (chat_id, message_id, amount, creator_id, open) VALUES (?, ?, ?, ?, 1)")
                .bind(chat)
                .bind(sent.message_id)
                .bind(stake)
                .bind(from.id)
                .execute(&state.db)
                .await?;
        }
        "/giveend" => {
            if ranks::effective_rank(tg, state, chat, from.id).await.unwrap_or(0) < 1 {
                tg.send_message(chat, "Завершить розыгрыш может только модератор.", None).await?;
                return Ok(true);
            }
            let Some(mid) = msg.reply_to_message.as_ref().map(|r| r.message_id) else {
                tg.send_message(chat, "Ответьте командой /giveend на сообщение розыгрыша.", None).await?;
                return Ok(true);
            };
            let row: Option<(i64, i64)> = sqlx::query_as(
                "SELECT amount, creator_id FROM giveaways WHERE chat_id = ? AND message_id = ? AND open = 1",
            )
            .bind(chat)
            .bind(mid)
            .fetch_optional(&state.db)
            .await?;
            let Some((amount, _creator)) = row else {
                tg.send_message(chat, "Открытого розыгрыша здесь нет.", None).await?;
                return Ok(true);
            };
            sqlx::query("UPDATE giveaways SET open = 0 WHERE chat_id = ? AND message_id = ?")
                .bind(chat)
                .bind(mid)
                .execute(&state.db)
                .await?;
            let entries: Vec<(i64,)> = sqlx::query_as("SELECT user_id FROM giveaway_entries WHERE chat_id = ? AND message_id = ?")
                .bind(chat)
                .bind(mid)
                .fetch_all(&state.db)
                .await?;
            let text = match entries.len() {
                0 => {
                    // Никто не участвовал: возвращаем ставку тому, кто запустил.
                    economy::payout(&state.db, _creator, amount, "giveaway_refund").await?;
                    "Розыгрыш завершён без участников. Ставка возвращена.".to_string()
                }
                n => {
                    let idx = rand::thread_rng().gen_range(0..n);
                    let winner = entries[idx].0;
                    economy::payout(&state.db, winner, amount, "giveaway").await?;
                    format!("🏆 Розыгрыш завершён! Победитель: {} — +{amount} 🍫", mention(winner, "участник"))
                }
            };
            tg.send_rich(chat, &text, None).await?;
        }
        _ => {}
    }
    Ok(true)
}

/// Кнопки дуэли («du:») и розыгрыша («gw:»).
pub async fn handle_callback(tg: &TgClient, state: &AppState, cq: CallbackQuery) -> Result<()> {
    let Some(msg) = cq.message.as_ref() else {
        return tg.answer_callback(&cq.id, "Сообщение недоступно").await;
    };
    let (chat, mid) = (msg.chat.id, msg.message_id);
    let data = cq.data.clone().unwrap_or_default();

    if data == "gw:join" {
        let open: Option<i64> = sqlx::query_scalar("SELECT open FROM giveaways WHERE chat_id = ? AND message_id = ?")
            .bind(chat)
            .bind(mid)
            .fetch_optional(&state.db)
            .await?;
        if open != Some(1) {
            return tg.answer_callback(&cq.id, "Розыгрыш уже завершён").await;
        }
        sqlx::query("INSERT OR IGNORE INTO giveaway_entries (chat_id, message_id, user_id) VALUES (?, ?, ?)")
            .bind(chat)
            .bind(mid)
            .bind(cq.from.id)
            .execute(&state.db)
            .await?;
        return tg.answer_callback(&cq.id, "Вы участвуете 🎉").await;
    }

    // du:y|n:вызвавший:вызванный:ставка
    let parts: Vec<&str> = data.split(':').collect();
    if parts.len() != 5 {
        return tg.answer_callback(&cq.id, "Некорректная кнопка").await;
    }
    let accept = parts[1] == "y";
    let challenger: i64 = parts[2].parse().unwrap_or(0);
    let target: i64 = parts[3].parse().unwrap_or(0);
    let stake: i64 = parts[4].parse().unwrap_or(0);
    if cq.from.id != target {
        return tg.answer_callback(&cq.id, "Ответить может только вызванный").await;
    }
    if !accept {
        tg.answer_callback(&cq.id, "Отказ").await?;
        return tg.edit_rich(chat, mid, "🏳️ Дуэль отклонена.", Some(no_markup())).await;
    }
    // Ставки снимаем у обоих только сейчас; если у кого-то не хватает — дуэль не начинается.
    if economy::balance(&state.db, challenger).await? < stake || economy::balance(&state.db, target).await? < stake {
        tg.answer_callback(&cq.id, "Не хватает шоколадок").await?;
        return tg.edit_rich(chat, mid, "Дуэль отменена: у одного из участников не хватает шоколадок.", Some(no_markup())).await;
    }
    if !economy::place_bet(&state.db, challenger, stake).await? || !economy::place_bet(&state.db, target, stake).await? {
        tg.answer_callback(&cq.id, "Не хватает шоколадок").await?;
        return tg.edit_rich(chat, mid, "Дуэль отменена: не хватает шоколадок.", Some(no_markup())).await;
    }
    let winner = if rand::thread_rng().gen_bool(0.5) { challenger } else { target };
    economy::payout(&state.db, winner, stake * 2, "duel").await?;
    tg.answer_callback(&cq.id, "Дуэль!").await?;
    let text = format!(
        "⚔️ Дуэль на {stake} 🍫 с каждого. Победил {} и забрал {} 🍫!",
        mention(winner, "участник"),
        stake * 2
    );
    tg.edit_rich(chat, mid, &text, Some(no_markup())).await
}
