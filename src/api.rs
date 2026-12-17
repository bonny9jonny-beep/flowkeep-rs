//! HTTP API для мини-приложения: баланс, кубик, монетка и крестики-нолики на настоящих Шоколадках.
//! Каждый запрос подписан initData от Telegram. Без правильной подписи доступа нет.
//! Исход игры считает сервер: приложение только показывает результат.

use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::Result;
use axum::{
    extract::{Request, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use hmac::{Hmac, Mac};
use rand::Rng;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::Sha256;
use tracing::{info, warn};

use crate::{db, economy, luck, ttt, AppState};

/// Максимальная ставка за один раунд.
const MAX_BET: i64 = 10_000;
/// Выплата крестиков-ноликов: ставка ×2 при победе.
const TTT_WIN_MULT: i64 = 2;
/// Доля ходов бота, которые он делает случайно. Без этого выиграть у бота невозможно.
const BOT_RANDOM_CHANCE: f64 = 0.3;
/// initData старше суток не принимаем.
const INIT_DATA_MAX_AGE: i64 = 86_400;

struct TttSession {
    /// 0 — пусто, 1 — игрок, 2 — бот.
    board: [u8; 9],
    bet: i64,
}

pub struct ApiState {
    app: Arc<AppState>,
    bot_token: String,
    games: Mutex<HashMap<i64, TttSession>>,
}

#[derive(Debug)]
pub struct ApiErr(StatusCode, String);

impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

fn bad(msg: &str) -> ApiErr {
    ApiErr(StatusCode::BAD_REQUEST, msg.to_string())
}

fn internal<E: std::fmt::Display>(e: E) -> ApiErr {
    warn!(error = %e, "ошибка API");
    ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "внутренняя ошибка, попробуйте позже".into())
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn lock(m: &Mutex<HashMap<i64, TttSession>>) -> MutexGuard<'_, HashMap<i64, TttSession>> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Сравнение без утечки по времени.
fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Проверяет подпись initData по правилам Telegram и возвращает id пользователя.
pub fn verify_init_data(init: &str, bot_token: &str) -> Option<i64> {
    let mut pairs: Vec<(String, String)> = url::form_urlencoded::parse(init.as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let pos = pairs.iter().position(|(k, _)| k == "hash")?;
    let (_, given) = pairs.remove(pos);
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    let check = pairs
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n");

    let mut secret = Hmac::<Sha256>::new_from_slice(b"WebAppData").ok()?;
    secret.update(bot_token.as_bytes());
    let key = secret.finalize().into_bytes();
    let mut mac = Hmac::<Sha256>::new_from_slice(&key).ok()?;
    mac.update(check.as_bytes());
    let expected = hex::encode(mac.finalize().into_bytes());
    if !constant_eq(expected.as_bytes(), given.as_bytes()) {
        return None;
    }

    let auth_date: i64 = pairs.iter().find(|(k, _)| k == "auth_date")?.1.parse().ok()?;
    if now_secs() - auth_date > INIT_DATA_MAX_AGE {
        return None;
    }
    let user: Value = serde_json::from_str(&pairs.iter().find(|(k, _)| k == "user")?.1).ok()?;
    user.get("id")?.as_i64()
}

fn auth(st: &ApiState, headers: &HeaderMap) -> Result<i64, ApiErr> {
    let raw = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let init = raw
        .strip_prefix("tma ")
        .ok_or_else(|| ApiErr(StatusCode::UNAUTHORIZED, "нет подписи Telegram".into()))?;
    verify_init_data(init, &st.bot_token)
        .ok_or_else(|| ApiErr(StatusCode::UNAUTHORIZED, "подпись Telegram не сошлась".into()))
}

fn check_bet(bet: i64) -> Result<(), ApiErr> {
    if !(1..=MAX_BET).contains(&bet) {
        return Err(bad("ставка от 1 до 10000"));
    }
    Ok(())
}

#[derive(Deserialize)]
struct BetReq {
    bet: i64,
}

#[derive(Deserialize)]
struct DiceReq {
    bet: i64,
    /// "number" — точное число, "even" — чёт, "odd" — нечет.
    kind: String,
    number: Option<i64>,
}

#[derive(Deserialize)]
struct CoinReq {
    bet: i64,
    /// "orel" или "reshka".
    side: String,
}

#[derive(Deserialize)]
struct MoveReq {
    cell: usize,
}

async fn me(State(st): State<Arc<ApiState>>, headers: HeaderMap) -> Result<Json<Value>, ApiErr> {
    let uid = auth(&st, &headers)?;
    db::ensure_user(&st.app.db, uid).await.map_err(internal)?;
    let iris = economy::balance(&st.app.db, uid).await.map_err(internal)?;
    Ok(Json(json!({ "user_id": uid, "iris": iris })))
}

async fn dice(
    State(st): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(req): Json<DiceReq>,
) -> Result<Json<Value>, ApiErr> {
    let uid = auth(&st, &headers)?;
    check_bet(req.bet)?;
    let mult = match req.kind.as_str() {
        "number" => {
            let n = req.number.filter(|n| (1..=6).contains(n));
            if n.is_none() {
                return Err(bad("выберите число от 1 до 6"));
            }
            luck::DICE_NUMBER_MULT
        }
        "even" | "odd" => luck::DICE_PARITY_MULT,
        _ => return Err(bad("неизвестный тип ставки")),
    };

    db::ensure_user(&st.app.db, uid).await.map_err(internal)?;
    if !economy::place_bet(&st.app.db, uid, req.bet).await.map_err(internal)? {
        return Err(bad("не хватает Шоколадок"));
    }
    let roll: i64 = rand::thread_rng().gen_range(1..=6);
    let won = match req.kind.as_str() {
        "number" => req.number == Some(roll),
        "even" => roll % 2 == 0,
        _ => roll % 2 == 1,
    };
    let delta = if won { req.bet * mult } else { -req.bet };
    if won {
        economy::payout(&st.app.db, uid, req.bet * mult, "win")
            .await
            .map_err(internal)?;
    }
    let iris = economy::balance(&st.app.db, uid).await.map_err(internal)?;
    Ok(Json(json!({ "roll": roll, "won": won, "delta": delta, "iris": iris })))
}

async fn coin(
    State(st): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(req): Json<CoinReq>,
) -> Result<Json<Value>, ApiErr> {
    let uid = auth(&st, &headers)?;
    check_bet(req.bet)?;
    let want_heads = match req.side.as_str() {
        "orel" => true,
        "reshka" => false,
        _ => return Err(bad("сторона: orel или reshka")),
    };

    db::ensure_user(&st.app.db, uid).await.map_err(internal)?;
    if !economy::place_bet(&st.app.db, uid, req.bet).await.map_err(internal)? {
        return Err(bad("не хватает Шоколадок"));
    }
    let heads: bool = rand::thread_rng().gen_bool(0.5);
    let won = heads == want_heads;
    let delta = if won { req.bet * luck::COIN_MULT } else { -req.bet };
    if won {
        economy::payout(&st.app.db, uid, req.bet * luck::COIN_MULT, "win")
            .await
            .map_err(internal)?;
    }
    let iris = economy::balance(&st.app.db, uid).await.map_err(internal)?;
    let result = if heads { "orel" } else { "reshka" };
    Ok(Json(json!({ "result": result, "won": won, "delta": delta, "iris": iris })))
}

/// Ход бота: иногда случайный, иначе лучший по минимаксу из модуля ttt.
fn bot_turn(board: &[u8; 9]) -> Option<usize> {
    let free: Vec<usize> = (0..9).filter(|&i| board[i] == 0).collect();
    if free.is_empty() {
        return None;
    }
    if rand::thread_rng().gen_bool(BOT_RANDOM_CHANCE) {
        let k = rand::thread_rng().gen_range(0..free.len());
        return Some(free[k]);
    }
    ttt::bot_move(board)
}

/// Статус партии с точки зрения игрока: win, lose, draw или playing.
fn status_of(board: &[u8; 9]) -> &'static str {
    match ttt::winner(board) {
        1 => "win",
        2 => "lose",
        _ if ttt::full(board) => "draw",
        _ => "playing",
    }
}

async fn ttt_start(
    State(st): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(req): Json<BetReq>,
) -> Result<Json<Value>, ApiErr> {
    let uid = auth(&st, &headers)?;
    check_bet(req.bet)?;
    db::ensure_user(&st.app.db, uid).await.map_err(internal)?;

    // Незаконченная партия: её ставка возвращается, Шоколадки не теряются.
    let unfinished = lock(&st.games).remove(&uid);
    if let Some(prev) = unfinished {
        economy::payout(&st.app.db, uid, prev.bet, "refund")
            .await
            .map_err(internal)?;
    }
    if !economy::place_bet(&st.app.db, uid, req.bet).await.map_err(internal)? {
        return Err(bad("не хватает Шоколадок"));
    }
    lock(&st.games).insert(uid, TttSession { board: [0; 9], bet: req.bet });
    let iris = economy::balance(&st.app.db, uid).await.map_err(internal)?;
    let empty = [0u8; 9];
    Ok(Json(json!({ "board": empty, "status": "playing", "iris": iris })))
}

async fn ttt_move(
    State(st): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(req): Json<MoveReq>,
) -> Result<Json<Value>, ApiErr> {
    let uid = auth(&st, &headers)?;
    if req.cell > 8 {
        return Err(bad("клетка от 0 до 8"));
    }

    // Ход игрока и ответ бота делаем под замком, без await.
    let (board, status, bet) = {
        let mut games = lock(&st.games);
        let session = games
            .get_mut(&uid)
            .ok_or_else(|| bad("сначала начните партию"))?;
        if session.board[req.cell] != 0 {
            return Err(bad("клетка занята"));
        }
        session.board[req.cell] = 1;
        let mut status = status_of(&session.board);
        if status == "playing" {
            if let Some(i) = bot_turn(&session.board) {
                session.board[i] = 2;
            }
            status = status_of(&session.board);
        }
        let (board, bet) = (session.board, session.bet);
        if status != "playing" {
            games.remove(&uid);
        }
        (board, status, bet)
    };

    let delta: i64 = match status {
        "win" => {
            economy::payout(&st.app.db, uid, bet * TTT_WIN_MULT, "win")
                .await
                .map_err(internal)?;
            bet
        }
        "draw" => {
            economy::payout(&st.app.db, uid, bet, "refund")
                .await
                .map_err(internal)?;
            0
        }
        "lose" => -bet,
        _ => 0,
    };
    let iris = economy::balance(&st.app.db, uid).await.map_err(internal)?;
    Ok(Json(json!({ "board": board, "status": status, "delta": delta, "iris": iris })))
}

/// Разрешает запросы с любого сайта: мини-приложение живёт на другом домене.
async fn cors(req: Request, next: Next) -> Response {
    let mut res = if req.method() == Method::OPTIONS {
        StatusCode::NO_CONTENT.into_response()
    } else {
        next.run(req).await
    };
    let h = res.headers_mut();
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    h.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("authorization, content-type"),
    );
    h.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, OPTIONS"),
    );
    res
}

fn router(st: Arc<ApiState>) -> Router {
    Router::new()
        .route("/api/me", get(me))
        .route("/api/dice", post(dice))
        .route("/api/coin", post(coin))
        .route("/api/ttt/start", post(ttt_start))
        .route("/api/ttt/move", post(ttt_move))
        .layer(middleware::from_fn(cors))
        .with_state(st)
}

/// Запускает API на 127.0.0.1: наружу его выставляет туннель (см. README).
pub async fn serve(app: Arc<AppState>, bot_token: String, port: u16) -> Result<()> {
    let st = Arc::new(ApiState {
        app,
        bot_token,
        games: Mutex::new(HashMap::new()),
    });
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    info!("API мини-приложения: http://{addr}");
    axum::serve(listener, router(st)).await?;
    Ok(())
}
