//! Рулетка на шоколадки: /roulette сумма красный|чёрный|зелёный или число 0–36.
//! Европейская рулетка: 0 — зелёный. Цвет платит ×2, зелёный и число — ×36.

use anyhow::Result;
use rand::Rng;

use crate::{
    db, economy,
    telegram::{Message, TgClient},
    AppState,
};

const MAX_BET: i64 = 1000;
const RED: [u8; 18] = [1, 3, 5, 7, 9, 12, 14, 16, 18, 19, 21, 23, 25, 27, 30, 32, 34, 36];

#[derive(Clone, Copy, PartialEq)]
enum Color {
    Red,
    Black,
    Green,
}

enum Bet {
    Color(Color),
    Number(u8),
}

fn color_of(n: u8) -> Color {
    if n == 0 {
        Color::Green
    } else if RED.contains(&n) {
        Color::Red
    } else {
        Color::Black
    }
}

fn color_name(c: Color) -> &'static str {
    match c {
        Color::Red => "красный 🔴",
        Color::Black => "чёрный ⚫",
        Color::Green => "зелёный 🟢",
    }
}

const USAGE: &str = "Формат: /roulette сумма красный|чёрный|зелёный или число 0–36. Например: /roulette 10 красный";

pub async fn handle_command(
    tg: &TgClient,
    state: &AppState,
    msg: &Message,
    command: &str,
    args: &str,
) -> Result<bool> {
    if command != "/roulette" {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else {
        return Ok(true);
    };
    let chat = msg.chat.id;
    let mut parts = args.split_whitespace();
    let amount = parts.next().and_then(|s| s.parse::<i64>().ok());
    let choice = parts.next().unwrap_or("").to_lowercase();

    let (Some(amount), false) = (amount, choice.is_empty()) else {
        tg.send_message(chat, USAGE, None).await?;
        return Ok(true);
    };
    if !(1..=MAX_BET).contains(&amount) {
        tg.send_message(chat, "Ставка от 1 до 1000 🍫.", None).await?;
        return Ok(true);
    }
    let bet = match choice.as_str() {
        "красный" | "красное" => Bet::Color(Color::Red),
        "чёрный" | "черный" => Bet::Color(Color::Black),
        "зелёный" | "зеленый" | "зеро" => Bet::Color(Color::Green),
        other => match other.parse::<u8>() {
            Ok(n) if n <= 36 => Bet::Number(n),
            _ => {
                tg.send_message(chat, USAGE, None).await?;
                return Ok(true);
            }
        },
    };

    db::ensure_user(&state.db, from.id).await?;
    if !economy::place_bet(&state.db, from.id, amount).await? {
        tg.send_message(chat, "Не хватает шоколадок 🍫.", None).await?;
        return Ok(true);
    }

    let n: u8 = rand::thread_rng().gen_range(0..=36);
    let landed = color_of(n);
    let (won, mult) = match bet {
        Bet::Color(Color::Green) => (landed == Color::Green, 36),
        Bet::Color(c) => (landed == c, 2),
        Bet::Number(x) => (x == n, 36),
    };
    if won {
        economy::payout(&state.db, from.id, amount * mult, "roulette").await?;
    }
    let iris = economy::balance(&state.db, from.id).await?;
    let name = from.first_name.clone().unwrap_or_else(|| "участник".to_string());
    let text = if won {
        format!(
            "🎡 {name}: выпало {n}, {}. Выигрыш +{} 🍫\nБаланс: {iris} 🍫",
            color_name(landed),
            amount * (mult - 1)
        )
    } else {
        format!(
            "🎡 {name}: выпало {n}, {}. Ставка {amount} 🍫 сгорела\nБаланс: {iris} 🍫",
            color_name(landed)
        )
    };
    tg.send_message(chat, &text, None).await?;
    Ok(true)
}
