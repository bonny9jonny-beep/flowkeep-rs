//! Крестики-нолики в личке. Игрок — ❌, бот — ⭕ (мин.макс, играет без ошибок).
//! Партии хранятся в памяти процесса, поэтому после перезапуска бота сбрасываются.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
};

use anyhow::Result;
use serde_json::{json, Value};

use crate::telegram::{CallbackQuery, TgClient};

const INTRO: &str = "<b>Крестики-нолики</b>\nВы — ❌, бот — ⭕. Ваш ход.";

#[derive(Clone, Copy)]
pub struct Game {
    chat_id: i64,
    message_id: i32,
    /// 0 — пусто, 1 — игрок, 2 — бот.
    board: [u8; 9],
}

pub type Games = Arc<Mutex<HashMap<i64, Game>>>;

pub fn new_games() -> Games {
    Arc::new(Mutex::new(HashMap::new()))
}

fn lock(games: &Games) -> MutexGuard<'_, HashMap<i64, Game>> {
    games.lock().unwrap_or_else(|e| e.into_inner())
}

const LINES: [[usize; 3]; 8] = [
    [0, 1, 2],
    [3, 4, 5],
    [6, 7, 8],
    [0, 3, 6],
    [1, 4, 7],
    [2, 5, 8],
    [0, 4, 8],
    [2, 4, 6],
];

pub fn winner(b: &[u8; 9]) -> u8 {
    for l in LINES {
        let v = b[l[0]];
        if v != 0 && v == b[l[1]] && v == b[l[2]] {
            return v;
        }
    }
    0
}

pub fn full(b: &[u8; 9]) -> bool {
    b.iter().all(|&c| c != 0)
}

fn minimax(b: &mut [u8; 9], turn: u8, depth: i32) -> i32 {
    let w = winner(b);
    if w == 2 {
        return 10 - depth;
    }
    if w == 1 {
        return depth - 10;
    }
    if full(b) {
        return 0;
    }
    let mut best = if turn == 2 { i32::MIN } else { i32::MAX };
    for i in 0..9 {
        if b[i] == 0 {
            b[i] = turn;
            let s = minimax(b, 3 - turn, depth + 1);
            b[i] = 0;
            best = if turn == 2 { best.max(s) } else { best.min(s) };
        }
    }
    best
}

pub fn bot_move(b: &[u8; 9]) -> Option<usize> {
    let mut tmp = *b;
    let mut best = None;
    let mut best_score = i32::MIN;
    for i in 0..9 {
        if tmp[i] == 0 {
            tmp[i] = 2;
            let s = minimax(&mut tmp, 1, 1);
            tmp[i] = 0;
            if s > best_score {
                best_score = s;
                best = Some(i);
            }
        }
    }
    best
}

/// Клавиатура 3×3. Финальная доска показывается без нажимаемых клеток.
fn markup(b: &[u8; 9], finished: bool) -> Value {
    let mut rows: Vec<Value> = Vec::new();
    for r in 0..3 {
        let mut row: Vec<Value> = Vec::new();
        for c in 0..3 {
            let i = r * 3 + c;
            let text = match b[i] {
                1 => "❌",
                2 => "⭕",
                _ => "·",
            };
            let data = if finished || b[i] != 0 {
                "ttt:noop".to_string()
            } else {
                format!("ttt:{i}")
            };
            row.push(json!({ "text": text, "callback_data": data }));
        }
        rows.push(Value::Array(row));
    }
    json!({ "inline_keyboard": rows })
}

/// Новая партия. Старая партия этого игрока заменяется.
pub async fn start(tg: &TgClient, games: &Games, user_id: i64, chat_id: i64) -> Result<()> {
    let board = [0u8; 9];
    let msg = tg.send_rich(chat_id, INTRO, Some(markup(&board, false))).await?;
    lock(games).insert(
        user_id,
        Game {
            chat_id,
            message_id: msg.message_id,
            board,
        },
    );
    Ok(())
}

pub async fn handle_callback(tg: &TgClient, games: &Games, cq: CallbackQuery) -> Result<()> {
    let user_id = cq.from.id;
    let data = cq.data.clone().unwrap_or_default();

    if data == "ttt:noop" {
        return tg.answer_callback(&cq.id, "").await;
    }
    let Some(idx) = data
        .strip_prefix("ttt:")
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|&i| i < 9)
    else {
        return tg.answer_callback(&cq.id, "Некорректная кнопка").await;
    };
    let Some(msg) = cq.message.as_ref() else {
        return tg.answer_callback(&cq.id, "Сообщение недоступно").await;
    };

    let found = lock(games).get(&user_id).copied();
    let Some(mut game) = found else {
        return tg.answer_callback(&cq.id, "Партии нет. Начните новую: /ttt").await;
    };
    if game.message_id != msg.message_id {
        return tg.answer_callback(&cq.id, "Кнопка устарела").await;
    }
    if game.board[idx] != 0 {
        return tg.answer_callback(&cq.id, "Клетка занята").await;
    }
    tg.answer_callback(&cq.id, "").await?;

    game.board[idx] = 1;
    if winner(&game.board) == 0 && !full(&game.board) {
        if let Some(b) = bot_move(&game.board) {
            game.board[b] = 2;
        }
    }

    let w = winner(&game.board);
    let over = w != 0 || full(&game.board);
    let status = match w {
        1 => "Вы победили.",
        2 => "Бот победил.",
        _ if over => "Ничья.",
        _ => "Ваш ход.",
    };

    if over {
        lock(games).remove(&user_id);
    } else {
        lock(games).insert(user_id, game);
    }

    let hint = if over { "\nСыграть ещё: <code>/ttt</code>" } else { "" };
    let text = format!("<b>Крестики-нолики</b>\nВы — ❌, бот — ⭕.\n\n{status}{hint}");
    tg.edit_rich(game.chat_id, game.message_id, &text, Some(markup(&game.board, over)))
        .await
}
