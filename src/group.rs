//! Игры в группах на двоих: крестики-нолики и шашки.
//! /ttt или /checkers в группе — вызов с кнопками «Принять» / «Отказаться».
//! Ответ на сообщение игрока вызывает именно его, без ответа вызов открыт для всех.
//! Если никто не ответил за 2 минуты, вызов гаснет. Бот в партиях не участвует.

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard},
    time::Duration,
};

use anyhow::Result;
use serde_json::{json, Value};

use crate::{
    checkers::{self, Board, Move, Side},
    aliases, economy, extras, info, luck, menu, moderation, stats, ttt,
    telegram::{CallbackQuery, Message, TgClient, User},
    AppState,
};

const INVITE_TTL: Duration = Duration::from_secs(120);
/// Лимит полуходов, после которого партия объявляется ничьей.
const CHECKERS_PLY_LIMIT: u32 = 300;
const EMPTY: u8 = b'.';
/// Пустая клетка: невидимый символ, Telegram не принимает пустой текст кнопки.
const BLANK: &str = "\u{2800}";

/// Ключ: (chat_id, message_id) сообщения бота с вызовом или партией.
type Key = (i64, i32);
/// Игрок: (user_id, отображаемое имя).
type Player = (i64, String);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Ttt,
    Checkers,
}

#[derive(Clone)]
struct Invite {
    kind: Kind,
    /// Тот, кто вызвал. Он играет первым (крестики / белые).
    creator: Player,
    target: Option<Player>,
}

#[derive(Clone)]
struct PvpGame {
    /// 0 — ❌ (вызвавший), 1 — ⭕ (принявший).
    players: [Player; 2],
    board: [u8; 9],
    turn: usize,
}

#[derive(Clone)]
struct CkGame {
    /// 0 — белые ⚪ (вызвавший), 1 — чёрные ⚫ (принявший).
    players: [Player; 2],
    board: Board,
    turn: Side,
    ply: u32,
    selected: Option<usize>,
    last: Option<String>,
}

#[derive(Default)]
pub struct Store {
    invites: Mutex<HashMap<Key, Invite>>,
    games: Mutex<HashMap<Key, PvpGame>>,
    checkers: Mutex<HashMap<Key, CkGame>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn display_name(u: &User) -> String {
    if let Some(name) = &u.username {
        format!("@{name}")
    } else if let Some(first) = &u.first_name {
        first.clone()
    } else {
        format!("игрок {}", u.id)
    }
}

/// Сообщения из группы: /ttt, /checkers и развлекательные команды.
pub async fn handle_message(tg: &TgClient, state: &AppState, msg: Message) -> Result<()> {
    let (Some(from), Some(text)) = (msg.from.as_ref(), msg.text.as_deref()) else {
        return Ok(());
    };
    // Пользовательские RP-команды исполняются текстом в ответ на сообщение.
    if crate::awards::try_custom_rp(tg, state, &msg).await? {
        return Ok(());
    }
    // В группе команда работает только с именем бота: «Крабик, погода Москва».
    let aliased = aliases::to_command(text, true);
    let text = aliased.as_deref().unwrap_or(text);

    let (head, args) = match text.split_once(char::is_whitespace) {
        Some((h, a)) => (h, a.trim()),
        None => (text, ""),
    };
    let command = head.split('@').next().unwrap_or(head);
    let chat_id = msg.chat.id;

    // Доступ команд (ДК): команду из каталога молча не выполняем, если уровень не позволяет.
    if crate::access::blocked(tg, state, &msg, command).await? {
        return Ok(());
    }
    if crate::access::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if info::handle_command(tg, chat_id, command).await? {
        return Ok(());
    }
    if menu::handle_command(tg, chat_id, command).await? {
        return Ok(());
    }
    if economy::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if crate::ranks::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if crate::economy_more::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if crate::extra_econ::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if crate::casino::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if crate::relations::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if crate::social::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if crate::content::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if crate::warns::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if crate::cleanup::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if crate::grid::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if crate::utils::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if crate::awards::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if crate::creator::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if crate::birthday::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if crate::votes::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if moderation::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if stats::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if luck::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }

    let game_kind = match command {
        "/ttt" => Some(Kind::Ttt),
        "/checkers" => Some(Kind::Checkers),
        _ => None,
    };
    if let Some(kind) = game_kind {
        // Ответ на сообщение игрока делает вызов персональным.
        let target = msg
            .reply_to_message
            .as_ref()
            .and_then(|r| r.from.as_ref())
            .filter(|u| !u.is_bot && u.id != from.id)
            .map(|u| (u.id, display_name(u)));
        return invite(
            tg,
            &state.group,
            chat_id,
            kind,
            (from.id, display_name(from)),
            target,
        )
        .await;
    }

    if let Some(reply) = crate::play::command(chat_id, command, args) {
        tg.send_message(chat_id, &reply, None).await?;
        return Ok(());
    }
    if let Some(reply) = extras::fun_command(&state.http, command, args).await {
        tg.send_message(chat_id, &reply, None).await?;
    }
    Ok(())
}

fn invite_markup() -> Value {
    json!({ "inline_keyboard": [[
        { "text": "✅ Принять", "callback_data": "ch:yes" },
        { "text": "❌ Отказаться", "callback_data": "ch:no" }
    ]]})
}

async fn invite(
    tg: &TgClient,
    store: &Store,
    chat_id: i64,
    kind: Kind,
    creator: Player,
    target: Option<Player>,
) -> Result<()> {
    let game_name = match kind {
        Kind::Ttt => "крестики-нолики",
        Kind::Checkers => "шашки",
    };
    let text = match &target {
        Some((_, name)) => format!(
            "<b>🎮 {} вызывает {} на {game_name}</b>\n\n{}, примете вызов? Если не ответите за 2 минуты, вызов отменится.",
            esc(&creator.1),
            esc(name),
            esc(name)
        ),
        None => format!(
            "<b>🎮 {} ищет соперника в {game_name}</b>\n\nКто примет вызов? Если за 2 минуты никто не ответит, вызов отменится.",
            esc(&creator.1)
        ),
    };
    let sent = tg.send_rich(chat_id, &text, Some(invite_markup())).await?;
    let key: Key = (chat_id, sent.message_id);
    lock(&store.invites).insert(key, Invite { kind, creator, target });

    // Если за 2 минуты никто не ответил, вызов гаснет. Принятый вызов уже удалён из хранилища.
    tokio::time::sleep(INVITE_TTL).await;
    let expired = lock(&store.invites).remove(&key).is_some();
    if expired {
        tg.edit_rich(chat_id, sent.message_id, "⌛ Вызов никто не принял.", None)
            .await?;
    }
    Ok(())
}

pub async fn handle_callback(tg: &TgClient, store: &Store, cq: CallbackQuery) -> Result<()> {
    let Some(msg) = cq.message.as_ref() else {
        return tg.answer_callback(&cq.id, "Сообщение недоступно").await;
    };
    let key: Key = (msg.chat.id, msg.message_id);
    let clicker: Player = (cq.from.id, display_name(&cq.from));
    let data = cq.data.clone().unwrap_or_default();

    match data.as_str() {
        "ch:yes" => accept(tg, store, &cq.id, key, clicker).await,
        "ch:no" => decline(tg, store, &cq.id, key, clicker).await,
        "tp:noop" | "cp:noop" => tg.answer_callback(&cq.id, "Сюда нельзя ходить").await,
        _ if data.starts_with("tp:") => {
            match data[3..].parse::<usize>() {
                Ok(idx) if idx < 9 => play(tg, store, &cq.id, key, idx, clicker).await,
                _ => tg.answer_callback(&cq.id, "Некорректная кнопка").await,
            }
        }
        _ if data.starts_with("cp:") => ck_action(tg, store, &cq.id, key, clicker, &data).await,
        _ => tg.answer_callback(&cq.id, "Некорректная кнопка").await,
    }
}

async fn accept(tg: &TgClient, store: &Store, cb: &str, key: Key, clicker: Player) -> Result<()> {
    let invite = lock(&store.invites).get(&key).cloned();
    let Some(invite) = invite else {
        return tg.answer_callback(cb, "Вызов уже закрыт").await;
    };
    if clicker.0 == invite.creator.0 {
        return tg.answer_callback(cb, "Нельзя принять свой вызов").await;
    }
    if let Some(target) = &invite.target {
        if target.0 != clicker.0 {
            return tg.answer_callback(cb, "Этот вызов для другого игрока").await;
        }
    }
    lock(&store.invites).remove(&key);
    tg.answer_callback(cb, "").await?;

    match invite.kind {
        Kind::Ttt => {
            let game = PvpGame {
                players: [invite.creator, clicker],
                board: [0; 9],
                turn: 0,
            };
            let text = pvp_text(&game, &pvp_turn_status(&game));
            let markup = pvp_markup(&game.board, false);
            lock(&store.games).insert(key, game);
            tg.edit_rich(key.0, key.1, &text, Some(markup)).await
        }
        Kind::Checkers => {
            let game = CkGame {
                players: [invite.creator, clicker],
                board: checkers::initial(),
                turn: Side::White,
                ply: 0,
                selected: None,
                last: None,
            };
            ck_show(tg, store, key, game).await
        }
    }
}

async fn decline(tg: &TgClient, store: &Store, cb: &str, key: Key, clicker: Player) -> Result<()> {
    let invite = lock(&store.invites).get(&key).cloned();
    let Some(invite) = invite else {
        return tg.answer_callback(cb, "Вызов уже закрыт").await;
    };
    // Отменить вызов может создатель, отклонить — приглашённый игрок.
    let is_creator = clicker.0 == invite.creator.0;
    let is_target = invite.target.as_ref().is_some_and(|t| t.0 == clicker.0);
    if !is_creator && !is_target {
        return tg.answer_callback(cb, "Этот вызов не для вас").await;
    }
    lock(&store.invites).remove(&key);
    tg.answer_callback(cb, "").await?;
    let text = if is_creator {
        "❌ Вызов отменён."
    } else {
        "❌ Вызов отклонён."
    };
    tg.edit_rich(key.0, key.1, text, None).await
}

// ---------------------------------------------------------------- крестики-нолики

async fn play(tg: &TgClient, store: &Store, cb: &str, key: Key, idx: usize, clicker: Player) -> Result<()> {
    let game = lock(&store.games).get(&key).cloned();
    let Some(mut game) = game else {
        return tg.answer_callback(cb, "Партия не найдена").await;
    };
    if game.players[game.turn].0 != clicker.0 {
        return tg.answer_callback(cb, "Сейчас ходит не вы").await;
    }
    if game.board[idx] != 0 {
        return tg.answer_callback(cb, "Клетка занята").await;
    }
    tg.answer_callback(cb, "").await?;

    game.board[idx] = (game.turn + 1) as u8;
    let winner = ttt::winner(&game.board);
    let over = winner != 0 || ttt::full(&game.board);
    let status = if winner != 0 {
        format!("🏁 Победил {}.", esc(&game.players[(winner - 1) as usize].1))
    } else if over {
        "Ничья.".to_string()
    } else {
        game.turn = 1 - game.turn;
        pvp_turn_status(&game)
    };

    let text = pvp_text(&game, &status);
    let markup = pvp_markup(&game.board, over);
    if over {
        lock(&store.games).remove(&key);
    } else {
        lock(&store.games).insert(key, game);
    }
    tg.edit_rich(key.0, key.1, &text, Some(markup)).await
}

fn pvp_turn_status(game: &PvpGame) -> String {
    let symbol = if game.turn == 0 { "❌" } else { "⭕" };
    format!("Ходит {symbol} {}", esc(&game.players[game.turn].1))
}

fn pvp_text(game: &PvpGame, status: &str) -> String {
    format!(
        "❌ {}\n⭕ {}\n\n{status}",
        esc(&game.players[0].1),
        esc(&game.players[1].1)
    )
}

/// Поле 3×3. Занятые клетки и финальная доска не нажимаются.
fn pvp_markup(board: &[u8; 9], finished: bool) -> Value {
    let rows: Vec<Value> = (0usize..3)
        .map(|r| {
            Value::Array(
                (0usize..3)
                    .map(|c| {
                        let i = r * 3 + c;
                        let text = match board[i] {
                            1 => "❌",
                            2 => "⭕",
                            _ => "·",
                        };
                        let data = if finished || board[i] != 0 {
                            "tp:noop".to_string()
                        } else {
                            format!("tp:{i}")
                        };
                        json!({ "text": text, "callback_data": data })
                    })
                    .collect(),
            )
        })
        .collect();
    json!({ "inline_keyboard": rows })
}

// ---------------------------------------------------------------- шашки

enum CkAction {
    Select(usize),
    Move { from: usize, idx: usize },
    Reset,
    Resign,
}

/// Формат callback_data: cp:sel:{sq} | cp:mv:{from}:{idx} | cp:reset | cp:resign
fn parse_ck(data: &str) -> Option<CkAction> {
    let mut parts = data.strip_prefix("cp:")?.split(':');
    match parts.next()? {
        "sel" => Some(CkAction::Select(parts.next()?.parse().ok()?)),
        "mv" => {
            let from = parts.next()?.parse().ok()?;
            let idx = parts.next()?.parse().ok()?;
            Some(CkAction::Move { from, idx })
        }
        "reset" => Some(CkAction::Reset),
        "resign" => Some(CkAction::Resign),
        _ => None,
    }
}

fn side_index(side: Side) -> usize {
    match side {
        Side::White => 0,
        Side::Black => 1,
    }
}

fn other(side: Side) -> Side {
    match side {
        Side::White => Side::Black,
        Side::Black => Side::White,
    }
}

fn side_icon(side: Side) -> &'static str {
    match side {
        Side::White => "⚪",
        Side::Black => "⚫",
    }
}

fn mine(c: u8, side: Side) -> bool {
    match side {
        Side::White => matches!(c, b'w' | b'W'),
        Side::Black => matches!(c, b'b' | b'B'),
    }
}

async fn ck_action(
    tg: &TgClient,
    store: &Store,
    cb: &str,
    key: Key,
    clicker: Player,
    data: &str,
) -> Result<()> {
    let Some(action) = parse_ck(data) else {
        return tg.answer_callback(cb, "Некорректная кнопка").await;
    };
    let game = lock(&store.checkers).get(&key).cloned();
    let Some(mut game) = game else {
        return tg.answer_callback(cb, "Партия не найдена").await;
    };
    let is_player = game.players.iter().any(|p| p.0 == clicker.0);
    let is_turn = game.players[side_index(game.turn)].0 == clicker.0;

    match action {
        CkAction::Resign => {
            if !is_player {
                return tg.answer_callback(cb, "Вы не участвуете в партии").await;
            }
            tg.answer_callback(cb, "").await?;
            let loser = game.players.iter().position(|p| p.0 == clicker.0).unwrap_or(0);
            let winner = 1 - loser;
            lock(&store.checkers).remove(&key);
            let status = format!(
                "🏳️ {} сдался. Победил {}.",
                esc(&game.players[loser].1),
                esc(&game.players[winner].1)
            );
            let text = ck_text(&game, game.last.as_deref(), &status);
            tg.edit_rich(key.0, key.1, &text, None).await
        }
        _ if !is_turn => tg.answer_callback(cb, "Сейчас ходит не вы").await,
        CkAction::Select(sq) => {
            let moves = checkers::gen_moves(&game.board, game.turn);
            if !moves.iter().any(|m| m.from() == sq) {
                return tg.answer_callback(cb, "Этой шашкой сейчас нельзя ходить").await;
            }
            tg.answer_callback(cb, "").await?;
            game.selected = Some(sq);
            ck_show(tg, store, key, game).await
        }
        CkAction::Reset => {
            tg.answer_callback(cb, "").await?;
            game.selected = None;
            ck_show(tg, store, key, game).await
        }
        CkAction::Move { from, idx } => {
            let moves = checkers::gen_moves(&game.board, game.turn);
            let mv = moves.iter().filter(|m| m.from() == from).nth(idx).copied();
            let Some(mv) = mv else {
                return tg.answer_callback(cb, "Недопустимый ход").await;
            };
            tg.answer_callback(cb, "").await?;
            ck_apply(tg, store, key, game, mv).await
        }
    }
}

/// Применяет ход игрока, переключает очередь и проверяет окончание партии.
async fn ck_apply(tg: &TgClient, store: &Store, key: Key, mut game: CkGame, mv: Move) -> Result<()> {
    let mover = game.turn;
    let mover_name = esc(&game.players[side_index(mover)].1);
    checkers::apply(&mut game.board, &mv);
    game.last = Some(format!("{} {}", side_icon(mover), mv.notation()));
    game.selected = None;
    game.ply += 1;
    game.turn = other(mover);

    let next = checkers::gen_moves(&game.board, game.turn);
    if next.is_empty() {
        lock(&store.checkers).remove(&key);
        let status = format!("🏁 Победил {mover_name}. У соперника не осталось ходов.");
        let text = ck_text(&game, game.last.as_deref(), &status);
        return tg.edit_rich(key.0, key.1, &text, None).await;
    }
    if game.ply >= CHECKERS_PLY_LIMIT {
        lock(&store.checkers).remove(&key);
        let text = ck_text(&game, game.last.as_deref(), "Ничья: достигнут лимит ходов.");
        return tg.edit_rich(key.0, key.1, &text, None).await;
    }
    ck_show(tg, store, key, game).await
}

/// Сохраняет партию и перерисовывает сообщение с доской.
async fn ck_show(tg: &TgClient, store: &Store, key: Key, game: CkGame) -> Result<()> {
    let moves = checkers::gen_moves(&game.board, game.turn);
    let status = if game.selected.is_some() {
        "Шашка выбрана. Нажмите 🟢 — ход или ⚔️ — взятие.".to_string()
    } else {
        ck_turn_status(&game, &moves)
    };
    let text = ck_text(&game, game.last.as_deref(), &status);
    let markup = ck_markup(&game, &moves);
    lock(&store.checkers).insert(key, game);
    tg.edit_rich(key.0, key.1, &text, Some(markup)).await
}

fn ck_turn_status(game: &CkGame, moves: &[Move]) -> String {
    let forced = if moves.iter().any(|m| m.is_capture()) {
        " Взятие обязательно."
    } else {
        ""
    };
    format!(
        "Ходит {} {}.{forced}",
        side_icon(game.turn),
        esc(&game.players[side_index(game.turn)].1)
    )
}

fn ck_text(game: &CkGame, last: Option<&str>, status: &str) -> String {
    let mut out = format!(
        "⚪ {}\n⚫ {}\n",
        esc(&game.players[0].1),
        esc(&game.players[1].1)
    );
    if let Some(last) = last {
        out.push_str(&format!("Последний ход: {}\n", esc(last)));
    }
    out.push('\n');
    out.push_str(status);
    out
}

/// Доска как inline-клавиатура 8×8 и нижний ряд управления.
fn ck_markup(game: &CkGame, moves: &[Move]) -> Value {
    let mut rows: Vec<Value> = Vec::new();
    for r in 0usize..8 {
        let mut row: Vec<Value> = Vec::with_capacity(8);
        for c in 0usize..8 {
            let sq = r * 8 + c;
            let light = (r + c) % 2 == 0;
            let (text, data) = ck_cell(game, moves, sq, light);
            row.push(json!({ "text": text, "callback_data": data }));
        }
        rows.push(Value::Array(row));
    }
    let bottom = if game.selected.is_some() {
        json!([
            { "text": "⬅️ Отменить выбор", "callback_data": "cp:reset" },
            { "text": "🏳️ Сдаться", "callback_data": "cp:resign" }
        ])
    } else {
        json!([{ "text": "🏳️ Сдаться", "callback_data": "cp:resign" }])
    };
    rows.push(bottom);
    json!({ "inline_keyboard": rows })
}

fn ck_cell(game: &CkGame, moves: &[Move], sq: usize, _light: bool) -> (String, String) {
    let piece = game.board[sq];

    // Выбрана шашка: пустые клетки её ходов становятся нажимаемыми.
    if let Some(from) = game.selected {
        let dest = moves
            .iter()
            .filter(|m| m.from() == from)
            .enumerate()
            .find(|(_, m)| m.to() == sq)
            .map(|(idx, m)| (idx, m.is_capture()));
        if let Some((idx, capture)) = dest {
            let icon = if capture { "⚔️" } else { "🟢" };
            return (icon.to_string(), format!("cp:mv:{from}:{idx}"));
        }
    }

    // Своя шашка: нажатие выбирает её, если ей можно ходить.
    if piece != EMPTY && mine(piece, game.turn) {
        let movable = moves.iter().any(|m| m.from() == sq);
        let data = if movable {
            format!("cp:sel:{sq}")
        } else {
            "cp:noop".to_string()
        };
        return (checkers::piece_icon(piece).to_string(), data);
    }

    // Пустая клетка — невидимый символ: шашки и зелёные круги остаются, клетки пропадают.
    let text = if piece != EMPTY {
        checkers::piece_icon(piece)
    } else {
        BLANK
    };
    (text.to_string(), "cp:noop".to_string())
}
