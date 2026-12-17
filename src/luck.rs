//! Кубик и монетка с анимацией и ставками на Шоколадки.
//!
//! Кубик: настоящая анимация Telegram (sendDice). Число определяет сама анимация,
//! бот только читает его из ответа и объявляет итог после того, как кубик остановился.
//! Монетка: эмодзи 🪙 с анимацией Telegram. Сторону анимация не показывает: итог
//! бот объявляет после неё. Итог определяется заранее, как и у кубика.
//!
//! Ставки: /dice 50 4 (на число, выплата x5), /dice 50 чет (x2), /coin 100 орёл (x2).

use std::{
    sync::{Mutex, MutexGuard},
    time::Duration,
};

use anyhow::Result;
use rand::Rng;

use crate::{
    db, economy,
    telegram::{Message, TgClient},
    AppState,
};

const HEADS_MP4: &[u8] = include_bytes!("../assets/coin_heads.mp4");
const TAILS_MP4: &[u8] = include_bytes!("../assets/coin_tails.mp4");

/// Анимация кубика в Telegram идёт 3–4 секунды, итог показываем после неё.
const DICE_WAIT: Duration = Duration::from_millis(3_800);
/// Ролик монетки длится 3,4 секунды.
const COIN_WAIT: Duration = Duration::from_millis(3_600);

const MIN_BET: i64 = 1;
const MAX_BET: i64 = 100_000;
pub const COIN_MULT: i64 = 2;
pub const DICE_NUMBER_MULT: i64 = 5;
pub const DICE_PARITY_MULT: i64 = 2;

const DICE_HINT: &str = "🎲 <b>Ставка на кубик</b>\n\
<code>/dice 50 4</code> — на число от 1 до 6, выплата x5\n\
<code>/dice 50 чет</code> или <code>/dice 50 нечет</code> — выплата x2\n\
Без ставки: <code>/dice</code>";

const COIN_HINT: &str = "🪙 <b>Ставка на монетку</b>\n\
<code>/coin 100 орёл</code> или <code>/coin 100 решка</code> — выплата x2\n\
Без ставки: <code>/coin</code>";

type Parsed<T> = std::result::Result<T, String>;

/// file_id уже загруженных роликов монетки: [орёл, решка]. Так ролик грузится в Telegram один раз.
#[derive(Default)]
pub struct Cache {
    coin: Mutex<[Option<String>; 2]>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

enum DiceChoice {
    Number(i64),
    Even,
    Odd,
}

fn parse_amount(token: &str) -> Parsed<i64> {
    let amount: i64 = token
        .parse()
        .map_err(|_| "Ставка должна быть числом, например <code>50</code>.".to_string())?;
    if !(MIN_BET..=MAX_BET).contains(&amount) {
        return Err(format!("Ставка от {MIN_BET} до {MAX_BET} 🍫."));
    }
    Ok(amount)
}

/// Без аргументов — игра без ставки.
fn parse_dice(args: &str) -> Parsed<Option<(i64, DiceChoice)>> {
    let mut parts = args.split_whitespace();
    let Some(first) = parts.next() else {
        return Ok(None);
    };
    let amount = parse_amount(first)?;
    let Some(choice) = parts.next() else {
        return Err(DICE_HINT.to_string());
    };
    let choice = match choice.to_lowercase().as_str() {
        "чет" | "чёт" | "четное" | "чётное" | "even" => DiceChoice::Even,
        "нечет" | "нечёт" | "нечетное" | "нечётное" | "odd" => DiceChoice::Odd,
        other => match other.parse::<i64>() {
            Ok(n) if (1..=6).contains(&n) => DiceChoice::Number(n),
            _ => return Err(DICE_HINT.to_string()),
        },
    };
    Ok(Some((amount, choice)))
}

/// Возвращает ставку и выбранную сторону: true — орёл.
fn parse_coin(args: &str) -> Parsed<Option<(i64, bool)>> {
    let mut parts = args.split_whitespace();
    let Some(first) = parts.next() else {
        return Ok(None);
    };
    let amount = parse_amount(first)?;
    let Some(side) = parts.next() else {
        return Err(COIN_HINT.to_string());
    };
    let heads = match side.to_lowercase().as_str() {
        "орёл" | "орел" | "о" | "heads" | "h" => true,
        "решка" | "р" | "tails" | "t" => false,
        _ => return Err(COIN_HINT.to_string()),
    };
    Ok(Some((amount, heads)))
}

/// (выиграл, множитель выплаты)
fn dice_result(choice: &DiceChoice, value: i64) -> (bool, i64) {
    match choice {
        DiceChoice::Number(n) => (*n == value, DICE_NUMBER_MULT),
        DiceChoice::Even => (value % 2 == 0, DICE_PARITY_MULT),
        DiceChoice::Odd => (value % 2 == 1, DICE_PARITY_MULT),
    }
}

/// Принимает ставку. false — Шоколадок не хватило, ответ игроку уже отправлен.
async fn take_bet(tg: &TgClient, state: &AppState, chat_id: i64, user_id: i64, amount: i64) -> Result<bool> {
    db::ensure_user(&state.db, user_id).await?;
    if economy::place_bet(&state.db, user_id, amount).await? {
        return Ok(true);
    }
    tg.send_rich(
        chat_id,
        "⚠️ Не хватает Шоколадок для такой ставки. Баланс: <code>/balance</code>",
        None,
    )
    .await?;
    Ok(false)
}

/// Возврат ставки, если анимацию отправить не удалось.
async fn refund(state: &AppState, user_id: i64, amount: i64) {
    let _ = economy::payout(&state.db, user_id, amount, "refund").await;
}

/// Выплата выигрыша или сообщение о проигрыше.
async fn settle(
    tg: &TgClient,
    state: &AppState,
    chat_id: i64,
    user_id: i64,
    headline: &str,
    amount: i64,
    won: bool,
    mult: i64,
) -> Result<()> {
    let text = if won {
        let prize = amount * mult;
        economy::payout(&state.db, user_id, prize, "win").await?;
        let bal = economy::balance(&state.db, user_id).await?;
        format!("{headline}\n🎉 <b>Выигрыш: {prize} 🍫</b> (ставка {amount} × {mult})\n💰 Баланс: {bal} 🍫")
    } else {
        let bal = economy::balance(&state.db, user_id).await?;
        format!("{headline}\n😔 <b>Проигрыш: −{amount} 🍫</b>\n💰 Баланс: {bal} 🍫")
    };
    tg.send_rich(chat_id, &text, None).await?;
    Ok(())
}

pub async fn dice(tg: &TgClient, state: &AppState, chat_id: i64, user_id: i64, args: &str) -> Result<()> {
    let bet = match parse_dice(args) {
        Ok(bet) => bet,
        Err(hint) => {
            tg.send_rich(chat_id, &hint, None).await?;
            return Ok(());
        }
    };
    if let Some((amount, _)) = &bet {
        if !take_bet(tg, state, chat_id, user_id, *amount).await? {
            return Ok(());
        }
    }

    let value = match tg.send_dice(chat_id, "🎲").await {
        Ok(value) => value,
        Err(e) => {
            if let Some((amount, _)) = &bet {
                refund(state, user_id, *amount).await;
            }
            return Err(e);
        }
    };
    tokio::time::sleep(DICE_WAIT).await;

    let headline = format!("🎲 Выпало: <b>{value}</b>");
    match bet {
        None => {
            tg.send_rich(chat_id, &headline, None).await?;
        }
        Some((amount, choice)) => {
            let (won, mult) = dice_result(&choice, value);
            settle(tg, state, chat_id, user_id, &headline, amount, won, mult).await?;
        }
    }
    Ok(())
}

pub async fn coin(tg: &TgClient, state: &AppState, chat_id: i64, user_id: i64, args: &str) -> Result<()> {
    let bet = match parse_coin(args) {
        Ok(bet) => bet,
        Err(hint) => {
            tg.send_rich(chat_id, &hint, None).await?;
            return Ok(());
        }
    };
    if let Some((amount, _)) = &bet {
        if !take_bet(tg, state, chat_id, user_id, *amount).await? {
            return Ok(());
        }
    }

    // Итог определяется до анимации, ролик выбирается под него.
    let heads = rand::thread_rng().gen_bool(0.5);
    if let Err(e) = send_coin_animation(tg, state, chat_id, heads).await {
        if let Some((amount, _)) = &bet {
            refund(state, user_id, *amount).await;
        }
        return Err(e);
    }
    tokio::time::sleep(COIN_WAIT).await;

    let headline = format!("🪙 <b>{}</b>", if heads { "Орёл" } else { "Решка" });
    match bet {
        None => {
            tg.send_rich(chat_id, &headline, None).await?;
        }
        Some((amount, chosen_heads)) => {
            settle(tg, state, chat_id, user_id, &headline, amount, chosen_heads == heads, COIN_MULT).await?;
        }
    }
    Ok(())
}

async fn send_coin_animation(tg: &TgClient, state: &AppState, chat_id: i64, heads: bool) -> Result<()> {
    // Обычный эмодзи 🪙: Telegram сам проигрывает его анимацию. Если отправка не удалась — падаем на mp4.
    if tg.send_message(chat_id, "🪙", None).await.is_ok() {
        return Ok(());
    }

    let idx = if heads { 0 } else { 1 };
    let cached = lock(&state.luck.coin)[idx].clone();
    if let Some(file_id) = cached {
        if tg.send_animation_id(chat_id, &file_id).await.is_ok() {
            return Ok(());
        }
    }
    let (bytes, name) = if heads {
        (HEADS_MP4, "coin_heads.mp4")
    } else {
        (TAILS_MP4, "coin_tails.mp4")
    };
    let file_id = tg.upload_animation(chat_id, bytes, name).await?;
    lock(&state.luck.coin)[idx] = Some(file_id);
    Ok(())
}

/// /dice и /coin. false — команда не из этого набора.
pub async fn handle_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    command: &str,
    args: &str,
) -> Result<bool> {
    if command != "/dice" && command != "/coin" {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(true);
    };
    let chat_id = msg.chat.id;
    if command == "/dice" {
        dice(tg, state, chat_id, from.id, args).await?;
    } else {
        coin(tg, state, chat_id, from.id, args).await?;
    }
    Ok(true)
}
