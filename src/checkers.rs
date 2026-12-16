//! Шашки в личке с ботом. Доска — inline-клавиатура 8×8: ходы делаются нажатием на клетки.
//! Русские правила: обязательное взятие, серии взятий, превращение в дамку по ходу серии,
//! летающие дамки. Игрок — белые (w, W — дамка), бот — чёрные (b, B — дамка).

use std::{cmp::Reverse, time::Duration};

use anyhow::{bail, Result};
use serde_json::{json, Value};

use crate::{
    db::Db,
    telegram::{CallbackQuery, TgClient},
};

const MAX_PLY: i64 = 300;
const SEARCH_DEPTH: u32 = 5;
const PIECES_PER_SIDE: usize = 12;
/// Пустая клетка: невидимый символ, Telegram не принимает пустой текст кнопки.
const BLANK: &str = "\u{2800}";
const EMPTY: u8 = b'.';
const MAN_VALUE: i32 = 100;
const KING_VALUE: i32 = 320;
const MATE: i32 = 100_000;
const INF: i32 = 1_000_000;
const LAST_PREFIX: &str = "Последний ход: ";
const INTRO: &str = "<b>Шашки</b>\nВы играете белыми ⚪, бот — чёрными ⚫. Дамки: у вас 👑, у бота 🟣.\n\nНажмите шашку, затем клетку, куда её поставить.";

const DIRS: [(i32, i32); 4] = [(-1, -1), (-1, 1), (1, -1), (1, 1)];

pub type Board = [u8; 64];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Side {
    White,
    Black,
}

/// Ход без аллокаций: путь и список взятых шашек в фиксированных массивах.
#[derive(Clone, Copy)]
pub struct Move {
    path: [u8; 13],
    plen: u8,
    caps: [u8; 12],
    clen: u8,
}

impl Move {
    fn new_quiet(from: usize, to: usize) -> Self {
        let mut path = [0u8; 13];
        path[0] = from as u8;
        path[1] = to as u8;
        Self {
            path,
            plen: 2,
            caps: [0u8; 12],
            clen: 0,
        }
    }

    pub fn from(&self) -> usize {
        self.path[0] as usize
    }

    pub fn to(&self) -> usize {
        self.path[self.plen as usize - 1] as usize
    }

    pub fn is_capture(&self) -> bool {
        self.clen > 0
    }

    fn path(&self) -> &[u8] {
        &self.path[..self.plen as usize]
    }

    fn captured(&self) -> &[u8] {
        &self.caps[..self.clen as usize]
    }

    pub fn notation(&self) -> String {
        let sep = if self.is_capture() { "×" } else { "-" };
        self.path()
            .iter()
            .map(|&s| square_name(s as usize))
            .collect::<Vec<_>>()
            .join(sep)
    }
}

/// Состояние серии взятий при обходе в глубину.
struct Chain {
    path: [u8; 13],
    plen: usize,
    caps: [u8; 12],
    clen: usize,
}

impl Chain {
    fn start(from: usize) -> Self {
        let mut path = [0u8; 13];
        path[0] = from as u8;
        Self {
            path,
            plen: 1,
            caps: [0u8; 12],
            clen: 0,
        }
    }

    fn push(&mut self, to: usize, captured: usize) {
        self.path[self.plen] = to as u8;
        self.plen += 1;
        self.caps[self.clen] = captured as u8;
        self.clen += 1;
    }

    fn pop(&mut self) {
        self.plen -= 1;
        self.clen -= 1;
    }

    fn captured_contains(&self, sq: usize) -> bool {
        self.caps[..self.clen].contains(&(sq as u8))
    }

    fn snapshot(&self) -> Move {
        Move {
            path: self.path,
            plen: self.plen as u8,
            caps: self.caps,
            clen: self.clen as u8,
        }
    }
}

fn owns(c: u8, side: Side) -> bool {
    match side {
        Side::White => c == b'w' || c == b'W',
        Side::Black => c == b'b' || c == b'B',
    }
}

fn is_enemy(c: u8, side: Side) -> bool {
    c != EMPTY && !owns(c, side)
}

fn is_king(c: u8) -> bool {
    c == b'W' || c == b'B'
}

fn forward(side: Side) -> i32 {
    match side {
        Side::White => -1,
        Side::Black => 1,
    }
}

/// Клетка, на которую простая шашка превращается в дамку.
fn is_promo(sq: usize, side: Side) -> bool {
    match side {
        Side::White => sq / 8 == 0,
        Side::Black => sq / 8 == 7,
    }
}

fn offset(sq: usize, dr: i32, dc: i32) -> Option<usize> {
    let r = (sq / 8) as i32 + dr;
    let c = (sq % 8) as i32 + dc;
    if (0..8).contains(&r) && (0..8).contains(&c) {
        Some((r * 8 + c) as usize)
    } else {
        None
    }
}

fn square_name(sq: usize) -> String {
    format!("{}{}", (b'a' + (sq % 8) as u8) as char, 8 - sq / 8)
}

pub fn initial() -> Board {
    let mut b = [EMPTY; 64];
    for (sq, slot) in b.iter_mut().enumerate() {
        let (r, c) = (sq / 8, sq % 8);
        if (r + c) % 2 == 1 {
            if r < 3 {
                *slot = b'b';
            } else if r > 4 {
                *slot = b'w';
            }
        }
    }
    b
}

/// Все законные ходы стороны. Если есть хотя бы одно взятие, возвращаются только взятия.
pub fn gen_moves(board: &Board, side: Side) -> Vec<Move> {
    let mut captures = Vec::new();
    for from in 0..64 {
        let piece = board[from];
        if !owns(piece, side) {
            continue;
        }
        // Двигающаяся шашка убрана с доски, чтобы её клетка считалась пустой.
        let mut work = *board;
        work[from] = EMPTY;
        let mut chain = Chain::start(from);
        capture_dfs(&work, side, is_king(piece), from, &mut chain, &mut captures);
    }
    if !captures.is_empty() {
        return captures;
    }

    let mut quiet = Vec::with_capacity(32);
    for from in 0..64 {
        let piece = board[from];
        if !owns(piece, side) {
            continue;
        }
        let king = is_king(piece);
        for (dr, dc) in DIRS {
            if !king && dr != forward(side) {
                continue;
            }
            let mut cur = from;
            while let Some(to) = offset(cur, dr, dc) {
                if board[to] != EMPTY {
                    break;
                }
                quiet.push(Move::new_quiet(from, to));
                if !king {
                    break;
                }
                cur = to;
            }
        }
    }
    quiet
}

/// Рекурсивный поиск серий взятий. Побитые шашки остаются на доске до конца хода
/// и блокируют путь, поэтому второй раз их взять нельзя.
fn capture_dfs(
    b: &Board,
    side: Side,
    king: bool,
    pos: usize,
    chain: &mut Chain,
    out: &mut Vec<Move>,
) {
    let mut extended = false;
    for (dr, dc) in DIRS {
        // Ищем первую непустую клетку по направлению; дамка может пройти несколько пустых.
        let mut mid = None;
        let mut cur = pos;
        while let Some(n) = offset(cur, dr, dc) {
            if b[n] != EMPTY {
                mid = Some(n);
                break;
            }
            if !king {
                break;
            }
            cur = n;
        }
        let Some(m) = mid else { continue };
        if !is_enemy(b[m], side) || chain.captured_contains(m) || chain.clen >= chain.caps.len() {
            continue;
        }

        // Простая шашка приземляется сразу за жертвой, дамка — на любую свободную клетку за ней.
        let mut land = offset(m, dr, dc);
        while let Some(l) = land {
            if b[l] != EMPTY {
                break;
            }
            extended = true;
            chain.push(l, m);
            // Превращение в дамку действует сразу и продолжает серию уже как дамка.
            let promoted = king || is_promo(l, side);
            capture_dfs(b, side, promoted, l, chain, out);
            chain.pop();
            if !king {
                break;
            }
            land = offset(l, dr, dc);
        }
    }
    if !extended && chain.clen > 0 {
        out.push(chain.snapshot());
    }
}

pub fn apply(b: &mut Board, mv: &Move) {
    let from = mv.from();
    let to = mv.to();
    let mut piece = b[from];
    b[from] = EMPTY;
    for &c in mv.captured() {
        b[c as usize] = EMPTY;
    }
    let promotes = match piece {
        b'w' => mv.path().iter().any(|&s| is_promo(s as usize, Side::White)),
        b'b' => mv.path().iter().any(|&s| is_promo(s as usize, Side::Black)),
        _ => false,
    };
    if promotes {
        piece = piece.to_ascii_uppercase();
    }
    b[to] = piece;
}

/// Оценка с точки зрения бота (чёрных): положительное значение — выгодно боту.
fn evaluate(b: &Board) -> i32 {
    let mut score = 0;
    for (sq, &c) in b.iter().enumerate() {
        if c == EMPTY {
            continue;
        }
        let r = (sq / 8) as i32;
        let col = (sq % 8) as i32;
        let black = c == b'b' || c == b'B';
        let king = is_king(c);

        let mut v = if king { KING_VALUE } else { MAN_VALUE };
        if !king {
            // Продвижение к дамкам.
            let advance = if black { r } else { 7 - r };
            v += advance * 4;
            // Задняя линия защищает от прорыва дамки противника.
            if (black && r == 0) || (!black && r == 7) {
                v += 8;
            }
            // Шашка, которой некуда идти вперёд, стоит хуже.
            let fwd = if black { 1 } else { -1 };
            let blocked = [-1i32, 1].iter().all(|&dc| match offset(sq, fwd, dc) {
                Some(n) => b[n] != EMPTY,
                None => true,
            });
            if blocked {
                v -= 6;
            }
        }
        // Центр доски c3–f6.
        if (2..=5).contains(&r) && (2..=5).contains(&col) {
            v += 6;
        }
        score += if black { v } else { -v };
    }
    score
}

/// Альфа-бета минимакс. Белые минимизируют, чёрные максимизируют.
fn search(b: &Board, side: Side, depth: u32, mut alpha: i32, mut beta: i32, ply: i32) -> i32 {
    let mut moves = gen_moves(b, side);
    if moves.is_empty() {
        // Сторона без ходов проигрывает; ближайший мат весит больше дальнего.
        return match side {
            Side::White => MATE - ply,
            Side::Black => -MATE + ply,
        };
    }
    if depth == 0 {
        return evaluate(b);
    }
    // Сначала серии взятий: улучшает отсечения.
    moves.sort_by_key(|m| Reverse(m.clen));

    match side {
        Side::Black => {
            let mut best = -INF;
            for mv in &moves {
                let mut next = *b;
                apply(&mut next, mv);
                let v = search(&next, Side::White, depth - 1, alpha, beta, ply + 1);
                best = best.max(v);
                alpha = alpha.max(best);
                if alpha >= beta {
                    break;
                }
            }
            best
        }
        Side::White => {
            let mut best = INF;
            for mv in &moves {
                let mut next = *b;
                apply(&mut next, mv);
                let v = search(&next, Side::Black, depth - 1, alpha, beta, ply + 1);
                best = best.min(v);
                beta = beta.min(best);
                if alpha >= beta {
                    break;
                }
            }
            best
        }
    }
}

/// Выбор хода бота. Детерминированный: при равенстве оценок берётся первый ход.
fn choose_bot_move(board: &Board) -> Option<Move> {
    let mut moves = gen_moves(board, Side::Black);
    moves.sort_by_key(|m| Reverse(m.clen));

    let mut best: Option<(i32, Move)> = None;
    let mut alpha = -INF;
    for mv in moves {
        let mut next = *board;
        apply(&mut next, &mv);
        let v = search(&next, Side::White, SEARCH_DEPTH - 1, alpha, INF, 1);
        let better = match best {
            None => true,
            Some((bv, _)) => v > bv,
        };
        if better {
            best = Some((v, mv));
        }
        alpha = alpha.max(v);
    }
    best.map(|(_, m)| m)
}

fn captured_counts(b: &Board) -> (usize, usize) {
    let white = b.iter().filter(|&&c| owns(c, Side::White)).count();
    let black = b.iter().filter(|&&c| owns(c, Side::Black)).count();
    (
        PIECES_PER_SIDE.saturating_sub(black),
        PIECES_PER_SIDE.saturating_sub(white),
    )
}

pub fn piece_icon(c: u8) -> &'static str {
    match c {
        b'w' => "⚪",
        b'W' => "👑",
        b'b' => "⚫",
        b'B' => "🟣",
        _ => "▫️",
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Текст над доской: счёт, последний ход, статус. Сама доска — кнопки.
fn screen(board: &Board, last: Option<&str>, status: &str) -> String {
    let (mine, bots) = captured_counts(board);
    let mut out = format!("⚪ Побито вами: {mine}   ⚫ Побито ботом: {bots}\n");
    if let Some(l) = last {
        out.push_str(&format!("{LAST_PREFIX}{}\n", esc(l)));
    }
    out.push_str(status);
    out
}

/// Последний ход хранится в тексте сообщения, поэтому схема БД не меняется.
fn extract_last(text: Option<&str>) -> Option<String> {
    text?
        .lines()
        .find_map(|l| l.strip_prefix(LAST_PREFIX))
        .map(str::to_string)
}

fn status_idle(moves: &[Move]) -> String {
    if moves.len() == 1 {
        "⚡ Ход только один. Нажмите ⚡ вверху.".to_string()
    } else if moves.iter().any(|m| m.is_capture()) {
        "⚠️ Взятие обязательно. Нажмите шашку, которая может бить.".to_string()
    } else {
        "Ваш ход. Нажмите на свою шашку.".to_string()
    }
}

fn status_sel(moves: &[Move]) -> String {
    let forced = if moves.iter().any(|m| m.is_capture()) {
        " (взятие обязательно)"
    } else {
        ""
    };
    format!("Шашка выбрана{forced}. Нажмите 🟢 — ход или ⚔️ — взятие.")
}

/// Индекс хода среди ходов данной шашки и признак взятия, если шашка может попасть на `to`.
fn dest_of(moves: &[Move], from: usize, to: usize) -> Option<(usize, bool)> {
    moves
        .iter()
        .filter(|m| m.from() == from)
        .enumerate()
        .find(|(_, m)| m.to() == to)
        .map(|(i, m)| (i, m.is_capture()))
}

/// Доска как inline-клавиатура 8×8 плюс нижний ряд управления.
/// Callback-данные: sel:{sq} (выбрать шашку), mv:{from}:{idx} (ход), reset, resign, noop.
fn board_markup(board: &Board, ply: i64, moves: &[Move], selected: Option<usize>) -> Value {
    let mut rows: Vec<Value> = Vec::new();

    if selected.is_none() && moves.len() == 1 {
        let m = &moves[0];
        rows.push(json!([{
            "text": "⚡ Единственный ход",
            "callback_data": format!("ck:{ply}:mv:{}:0", m.from()),
        }]));
    }

    for r in 0..8usize {
        let mut row: Vec<Value> = Vec::with_capacity(8);
        for c in 0..8usize {
            let sq = r * 8 + c;
            let light = (r + c) % 2 == 0;
            let (text, data) = cell_button(board, ply, moves, selected, sq, light);
            row.push(json!({ "text": text, "callback_data": data }));
        }
        rows.push(Value::Array(row));
    }

    let bottom = if selected.is_some() {
        json!([
            { "text": "⬅️ Отменить выбор", "callback_data": format!("ck:{ply}:reset") },
            { "text": "🏳️ Сдаться", "callback_data": format!("ck:{ply}:resign") }
        ])
    } else {
        json!([{ "text": "🏳️ Сдаться", "callback_data": format!("ck:{ply}:resign") }])
    };
    rows.push(bottom);

    json!({ "inline_keyboard": rows })
}

fn cell_button(
    board: &Board,
    ply: i64,
    moves: &[Move],
    selected: Option<usize>,
    sq: usize,
    _light: bool,
) -> (String, String) {
    let piece = board[sq];

    // Выбрана шашка: пустые клетки ходов подсвечиваются и становятся нажимаемыми.
    if let Some(from) = selected {
        if let Some((idx, capture)) = dest_of(moves, from, sq) {
            let icon = if capture { "⚔️" } else { "🟢" };
            return (icon.to_string(), format!("ck:{ply}:mv:{from}:{idx}"));
        }
    }

    // Своя шашка, которой можно ходить: нажатие выбирает её.
    if piece != EMPTY && owns(piece, Side::White) {
        let movable = moves.iter().any(|m| m.from() == sq);
        let data = if movable {
            format!("ck:{ply}:sel:{sq}")
        } else {
            format!("ck:{ply}:noop")
        };
        return (piece_icon(piece).to_string(), data);
    }

    // Остальное (чужие шашки, пустые клетки) — без действия.
    // Пустая клетка — невидимый символ: шашки и зелёные круги остаются, клетки пропадают.
    let text: &str = if piece != EMPTY {
        piece_icon(piece)
    } else {
        BLANK
    };
    (text.to_string(), format!("ck:{ply}:noop"))
}

#[derive(sqlx::FromRow)]
struct GameRow {
    message_id: i64,
    board: String,
    ply: i64,
    finished: i64,
}

enum Action {
    Select(usize),
    Move { from: usize, idx: usize },
    Reset,
    Resign,
    Noop,
}

fn parse_square(s: Option<&str>) -> Option<usize> {
    let n: usize = s?.parse().ok()?;
    (n < 64).then_some(n)
}

/// Формат callback_data:
/// ck:{ply}:sel:{sq} | ck:{ply}:mv:{from}:{idx} | ck:{ply}:reset | ck:{ply}:resign | ck:{ply}:noop
fn parse_action(data: &str) -> Option<(i64, Action)> {
    let mut parts = data.split(':');
    if parts.next()? != "ck" {
        return None;
    }
    let ply: i64 = parts.next()?.parse().ok()?;
    let action = match parts.next()? {
        "sel" => Action::Select(parse_square(parts.next())?),
        "reset" => Action::Reset,
        "resign" => Action::Resign,
        "noop" => Action::Noop,
        "mv" => {
            let from = parse_square(parts.next())?;
            let idx: usize = parts.next()?.parse().ok()?;
            Action::Move { from, idx }
        }
        _ => return None,
    };
    Some((ply, action))
}

fn parse_board(s: &str) -> Result<Board> {
    let bytes = s.as_bytes();
    if bytes.len() != 64 {
        bail!("повреждённое состояние доски");
    }
    let mut b = [EMPTY; 64];
    b.copy_from_slice(bytes);
    Ok(b)
}

async fn load(db: &Db, user_id: i64) -> Result<Option<GameRow>> {
    let row = sqlx::query_as::<_, GameRow>(
        "SELECT message_id, board, ply, finished FROM checkers_games WHERE user_id = ?",
    )
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    Ok(row)
}

#[allow(clippy::too_many_arguments)]
async fn save(
    db: &Db,
    user_id: i64,
    chat_id: i64,
    message_id: i32,
    board: &Board,
    ply: i64,
    finished: bool,
) -> Result<()> {
    let board_str = String::from_utf8_lossy(board).into_owned();
    sqlx::query(
        "INSERT INTO checkers_games (user_id, chat_id, message_id, board, ply, finished, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, datetime('now'))
         ON CONFLICT(user_id) DO UPDATE SET
            chat_id = excluded.chat_id,
            message_id = excluded.message_id,
            board = excluded.board,
            ply = excluded.ply,
            finished = excluded.finished,
            updated_at = excluded.updated_at",
    )
    .bind(user_id)
    .bind(chat_id)
    .bind(i64::from(message_id))
    .bind(board_str)
    .bind(ply)
    .bind(finished as i64)
    .execute(db)
    .await?;
    Ok(())
}

/// Новая партия. Старая (если была) заменяется, её кнопки становятся недействительными.
pub async fn start(tg: &TgClient, db: &Db, user_id: i64, chat_id: i64) -> Result<()> {
    let board = initial();
    let moves = gen_moves(&board, Side::White);
    let text = format!("{INTRO}\n\n{}", screen(&board, None, &status_idle(&moves)));
    let msg = tg
        .send_rich(chat_id, &text, Some(board_markup(&board, 0, &moves, None)))
        .await?;
    save(db, user_id, chat_id, msg.message_id, &board, 0, false).await
}

pub async fn stop(db: &Db, user_id: i64) -> Result<bool> {
    let res = sqlx::query("DELETE FROM checkers_games WHERE user_id = ?")
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(res.rows_affected() > 0)
}

/// Обработка нажатия клетки. Проверки выполняются до ответа на callback,
/// затем вызывается ровно один answer_callback.
pub async fn handle_callback(tg: &TgClient, db: &Db, cq: CallbackQuery) -> Result<()> {
    let user_id = cq.from.id;

    let Some(msg) = cq.message.as_ref() else {
        return tg.answer_callback(&cq.id, "Сообщение недоступно").await;
    };
    let Some(game) = load(db, user_id).await? else {
        return tg.answer_callback(&cq.id, "Партии нет. Начните новую: /checkers").await;
    };
    let Some((ply, action)) = parse_action(cq.data.as_deref().unwrap_or("")) else {
        return tg.answer_callback(&cq.id, "Некорректная кнопка").await;
    };
    if game.finished != 0 || ply != game.ply || game.message_id != i64::from(msg.message_id) {
        return tg.answer_callback(&cq.id, "Эта кнопка устарела. Начните новую партию: /checkers").await;
    }

    let board = parse_board(&game.board)?;
    let chat_id = msg.chat.id;
    let message_id = msg.message_id;
    let prev_last = extract_last(msg.text.as_deref());
    let moves = gen_moves(&board, Side::White);

    match action {
        Action::Select(sq) => {
            if !moves.iter().any(|m| m.from() == sq) {
                return tg.answer_callback(&cq.id, "Этой шашкой сейчас нельзя ходить").await;
            }
            tg.answer_callback(&cq.id, "").await?;
            let text = screen(&board, prev_last.as_deref(), &status_sel(&moves));
            tg.edit_rich(chat_id, message_id, &text, Some(board_markup(&board, ply, &moves, Some(sq))))
                .await
        }

        Action::Reset => {
            tg.answer_callback(&cq.id, "").await?;
            let text = screen(&board, prev_last.as_deref(), &status_idle(&moves));
            tg.edit_rich(chat_id, message_id, &text, Some(board_markup(&board, ply, &moves, None)))
                .await
        }

        Action::Noop => tg.answer_callback(&cq.id, "Сюда нельзя ходить").await,

        Action::Resign => {
            tg.answer_callback(&cq.id, "").await?;
            save(db, user_id, chat_id, message_id, &board, ply, true).await?;
            let text = screen(&board, prev_last.as_deref(), "🏳️ Вы сдались. Победил бот.");
            tg.edit_rich(chat_id, message_id, &text, None).await
        }

        Action::Move { from, idx } => {
            let chosen = moves.iter().filter(|m| m.from() == from).nth(idx).copied();
            let Some(mv) = chosen else {
                return tg.answer_callback(&cq.id, "Недопустимый ход").await;
            };
            tg.answer_callback(&cq.id, "").await?;
            play_turn(tg, db, user_id, chat_id, message_id, board, game.ply, mv).await
        }
    }
}

/// Ход игрока, ответ бота, проверка окончания партии и обновление сообщения.
#[allow(clippy::too_many_arguments)]
async fn play_turn(
    tg: &TgClient,
    db: &Db,
    user_id: i64,
    chat_id: i64,
    message_id: i32,
    mut board: Board,
    ply: i64,
    mv: Move,
) -> Result<()> {
    apply(&mut board, &mv);
    let mut ply = ply + 1;
    let mut last = format!("вы {}", mv.notation());

    let finished: Option<&'static str> = if gen_moves(&board, Side::Black).is_empty() {
        Some("🏁 Вы победили. У бота не осталось ходов.")
    } else {
        // Игрок видит свой ход, секунду ждём, затем бот начинает ходить.
        let waiting = screen(&board, Some(last.as_str()), "⏳ Бот думает…");
        tg.edit_rich(chat_id, message_id, &waiting, None).await?;
        tokio::time::sleep(Duration::from_secs(1)).await;

        // Расчёт минимакса выполняется вне асинхронного потока.
        let snapshot = board;
        let bot_move = tokio::task::spawn_blocking(move || choose_bot_move(&snapshot)).await?;
        if let Some(bm) = bot_move {
            apply(&mut board, &bm);
            ply += 1;
            last.push_str(&format!(", бот {}", bm.notation()));
        }
        if gen_moves(&board, Side::White).is_empty() {
            Some("Бот победил. У вас не осталось ходов.")
        } else if ply >= MAX_PLY {
            Some("Ничья: достигнут лимит ходов.")
        } else {
            None
        }
    };

    save(db, user_id, chat_id, message_id, &board, ply, finished.is_some()).await?;

    let (text, markup) = match finished {
        Some(verdict) => (screen(&board, Some(last.as_str()), verdict), None),
        None => {
            let next = gen_moves(&board, Side::White);
            (
                screen(&board, Some(last.as_str()), &status_idle(&next)),
                Some(board_markup(&board, ply, &next, None)),
            )
        }
    };
    tg.edit_rich(chat_id, message_id, &text, markup).await
}
