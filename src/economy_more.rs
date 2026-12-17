//! Экономика шоколадок: мешок, кубышка, ферма, клан, биржа, глобальный бан.
//! Деньги только через economy::place_bet и economy::payout — баланс общий.

use std::time::{SystemTime, UNIX_EPOCH};

use std::sync::{Mutex, OnceLock};

use anyhow::Result;
use rand::Rng;
use serde_json::Value;

use crate::{
    db, economy,
    telegram::{ChatMemberUpdated, Message, TgClient},
    AppState,
};

const FARM_PER_LEVEL_HOUR: i64 = 5;
const FARM_MAX_HOURS: i64 = 24;
const CLAN_JOIN_COST: i64 = 200;
const STOCK_START: i64 = 100;

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn owner_id() -> Option<i64> {
    std::env::var("OWNER_ID").ok().and_then(|v| v.trim().parse().ok())
}

/// Команды этого модуля. Для остальных возвращает false.
pub async fn handle_command(tg: &TgClient, state: &AppState, msg: &Message, command: &str, args: &str) -> Result<bool> {
    if !matches!(command, "/bag" | "/sell" | "/kopilka" | "/farm" | "/farmchannel" | "/clan" | "/stock" | "/crypto" | "/gban" | "/gunban") {
        return Ok(false);
    }
    let Some(from) = msg.from.as_ref() else { return Ok(true) };
    let chat = msg.chat.id;
    let args = args.trim();
    let mut words = args.splitn(2, ' ');
    let first = words.next().unwrap_or("").to_lowercase();
    let rest = words.next().unwrap_or("").trim().to_string();
    let uid = from.id;
    db::ensure_user(&state.db, uid).await?;

    let text: String = match command {
        "/bag" => bag_claim(state, uid).await?,
        "/sell" => sell(state, uid, args).await?,
        "/kopilka" => kopilka(state, uid, first.as_str(), rest.as_str()).await?,
        "/farm" => match farm_gate(tg, state, chat, uid).await? {
            Some(msg_text) => msg_text,
            None => farm(state, uid, first.as_str()).await?,
        },
        "/farmchannel" => {
            if crate::ranks::effective_rank(tg, state, chat, uid).await.unwrap_or(0) < 1 {
                "Канал фермы задаёт модератор группы.".to_string()
            } else if args.is_empty() {
                sqlx::query("DELETE FROM group_texts WHERE chat_id = ? AND key = 'farm_channel'")
                    .bind(chat)
                    .execute(&state.db)
                    .await?;
                "Подписка для фермы отключена.".to_string()
            } else {
                sqlx::query("INSERT OR REPLACE INTO group_texts (chat_id, key, body) VALUES (?, 'farm_channel', ?)")
                    .bind(chat)
                    .bind(args)
                    .execute(&state.db)
                    .await?;
                format!("Ферма открыта для подписчиков {args}. Бот должен быть админом этого канала.")
            }
        }
        "/clan" => clan(state, uid, first.as_str(), rest.as_str()).await?,
        "/stock" => stock(state, uid, first.as_str(), rest.as_str()).await?,
        "/crypto" => crypto(state).await?,
        "/gban" | "/gunban" => {
            if owner_id() != Some(uid) {
                "Глобальные баны может выставлять только владелец бота.".to_string()
            } else {
                match msg.reply_to_message.as_ref().and_then(|r| r.from.clone()) {
                    None => "Ответьте командой на сообщение нарушителя.".to_string(),
                    Some(target) if command == "/gban" => {
                        sqlx::query("INSERT OR REPLACE INTO global_bans (user_id, reason) VALUES (?, ?)")
                            .bind(target.id)
                            .bind(&rest)
                            .execute(&state.db)
                            .await?;
                        let chats: Vec<(i64,)> = sqlx::query_as("SELECT chat_id FROM known_chats").fetch_all(&state.db).await?;
                        for (c,) in &chats {
                            tg.ban_member(*c, target.id, 0).await.ok();
                        }
                        format!("🌍 Глобальный бан: участник забанен в {} группах.", chats.len())
                    }
                    Some(target) => {
                        sqlx::query("DELETE FROM global_bans WHERE user_id = ?").bind(target.id).execute(&state.db).await?;
                        let chats: Vec<(i64,)> = sqlx::query_as("SELECT chat_id FROM known_chats").fetch_all(&state.db).await?;
                        for (c,) in &chats {
                            tg.unban_member(*c, target.id).await.ok();
                        }
                        "Глобальный бан снят.".to_string()
                    }
                }
            }
        }
        _ => String::new(),
    };
    tg.send_message(chat, &text, None).await?;
    Ok(true)
}

/// Вход участника, забаненного глобально, сразу отправляется в бан.
pub async fn check_global_ban(tg: &TgClient, state: &AppState, cm: &ChatMemberUpdated) -> Result<()> {
    if cm.new_chat_member.status != "member" || cm.chat.kind == "private" {
        return Ok(());
    }
    let banned: Option<i64> = sqlx::query_scalar("SELECT user_id FROM global_bans WHERE user_id = ?")
        .bind(cm.new_chat_member.user.id)
        .fetch_optional(&state.db)
        .await?;
    if banned.is_some() {
        tg.ban_member(cm.chat.id, cm.new_chat_member.user.id, 0).await.ok();
    }
    Ok(())
}

/// Случайный подарок для мешочка: дешёвые выпадают чаще, дорогие реже.
fn roll_gift() -> (&'static str, &'static str) {
    let n = crate::social::GIFTS.len();
    let r = rand::thread_rng().gen_range(0..100);
    let (from, to) = match r {
        0..=39 => (0, n / 4),
        40..=69 => (n / 4, n / 2),
        70..=89 => (n / 2, 3 * n / 4),
        _ => (3 * n / 4, n),
    };
    let idx = rand::thread_rng().gen_range(from..to);
    let (name, icon, _) = crate::social::GIFTS[idx];
    (name, icon)
}

/// /bag: раз в 24 часа бесплатный подарок в мешочек, потом показывает мешок.
async fn bag_claim(state: &AppState, uid: i64) -> Result<String> {
    let now = now_secs();
    let last: Option<i64> = sqlx::query_scalar("SELECT last_claim FROM bag_claims WHERE user_id = ?")
        .bind(uid)
        .fetch_optional(&state.db)
        .await?;
    let head = match last {
        Some(t) if now - t < 86_400 => {
            let hours = (86_400 - (now - t)) / 3600 + 1;
            format!("🎒 Мешочек уже получен сегодня. Следующий через {hours} ч.")
        }
        _ => {
            let (name, icon) = roll_gift();
            sqlx::query("INSERT INTO gifts_log (from_id, to_id, gift, created_at) VALUES (0, ?, ?, ?)")
                .bind(uid)
                .bind(name)
                .bind(now)
                .execute(&state.db)
                .await?;
            sqlx::query("INSERT OR REPLACE INTO bag_claims (user_id, last_claim) VALUES (?, ?)")
                .bind(uid)
                .bind(now)
                .execute(&state.db)
                .await?;
            format!("🎒 Мешочек: {icon} {name}! Следующий через 24 ч. Продать: /sell {name}")
        }
    };
    let inventory = bag(state, uid).await?;
    Ok(format!("{head}\n\n{inventory}"))
}

async fn bag(state: &AppState, uid: i64) -> Result<String> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT gift, COUNT(*) FROM gifts_log WHERE to_id = ? GROUP BY gift ORDER BY COUNT(*) DESC",
    )
    .bind(uid)
    .fetch_all(&state.db)
    .await?;
    if rows.is_empty() {
        return Ok("🎒 Мешок пуст. Каждые 24 часа — новый подарок: /bag".to_string());
    }
    let lines: Vec<String> = rows.iter().map(|(g, n)| format!("• {g} × {n}")).collect();
    Ok(format!("🎒 Мешок:\n{}\nПродать один: /sell название (половина цены)", lines.join("\n")))
}

async fn sell(state: &AppState, uid: i64, gift: &str) -> Result<String> {
    let gift = gift.trim().to_lowercase();
    let Some(price) = crate::social::gift_price(&gift) else {
        return Ok("Такого подарка нет. Список: /gifts".to_string());
    };
    let row: Option<i64> = sqlx::query_scalar("SELECT id FROM gifts_log WHERE to_id = ? AND gift = ? LIMIT 1")
        .bind(uid)
        .bind(&gift)
        .fetch_optional(&state.db)
        .await?;
    let Some(id) = row else {
        return Ok(format!("У вас нет подарка «{gift}» в мешке."));
    };
    sqlx::query("DELETE FROM gifts_log WHERE id = ?").bind(id).execute(&state.db).await?;
    let refund = price / 2;
    economy::payout(&state.db, uid, refund, "gift_sell").await?;
    Ok(format!("Продано: {gift} за {refund} 🍫"))
}

/// Начисленный процент за время с момента последнего изменения вклада.
fn accrued(principal: i64, since: i64, now: i64) -> i64 {
    let days = (now - since).max(0) / 86_400;
    principal * days / 100
}

async fn kopilka(state: &AppState, uid: i64, action: &str, amount_str: &str) -> Result<String> {
    let now = now_secs();
    let row: Option<(i64, i64)> = sqlx::query_as("SELECT principal, since FROM savings WHERE user_id = ?")
        .bind(uid)
        .fetch_optional(&state.db)
        .await?;
    let (principal, since) = row.unwrap_or((0, now));
    let total = principal + accrued(principal, since, now);

    match action {
        "" => Ok(format!("🐷 Копилка: {total} 🍫 (+1% в день). Положить: /kopilka положить 50, снять: /kopilka снять 20")),
        "положить" => {
            let n: i64 = amount_str.parse().unwrap_or(0);
            if n < 1 {
                return Ok("Формат: /kubyshka положить сумма".to_string());
            }
            if !economy::place_bet(&state.db, uid, n).await? {
                return Ok("Не хватает шоколадок.".to_string());
            }
            save(state, uid, total + n, now).await?;
            Ok(format!("🐷 Положено {n} 🍫. В копилке: {} 🍫", total + n))
        }
        "снять" => {
            let n: i64 = amount_str.parse().unwrap_or(0);
            if n < 1 || n > total {
                return Ok(format!("Снять можно от 1 до {total} 🍫."));
            }
            save(state, uid, total - n, now).await?;
            economy::payout(&state.db, uid, n, "savings_out").await?;
            Ok(format!("🐷 Снято {n} 🍫. В копилке осталось {}", total - n))
        }
        _ => Ok("Формат: /kopilka, /kopilka положить сумма, /kopilka снять сумма".to_string()),
    }
}

async fn save(state: &AppState, uid: i64, principal: i64, now: i64) -> Result<()> {
    sqlx::query("INSERT OR REPLACE INTO savings (user_id, principal, since) VALUES (?, ?, ?)")
        .bind(uid)
        .bind(principal)
        .bind(now)
        .execute(&state.db)
        .await?;
    Ok(())
}

/// Если модератор задал канал фермы, открывать её можно только подписчикам.
async fn farm_gate(tg: &TgClient, state: &AppState, chat: i64, uid: i64) -> Result<Option<String>> {
    let channel: Option<String> = sqlx::query_scalar("SELECT body FROM group_texts WHERE chat_id = ? AND key = 'farm_channel'")
        .bind(chat)
        .fetch_optional(&state.db)
        .await?;
    let Some(channel) = channel else {
        return Ok(None);
    };
    let subscribed = matches!(
        tg.get_chat_member_status(&channel, uid).await.as_deref(),
        Ok("member") | Ok("administrator") | Ok("creator")
    );
    if subscribed {
        Ok(None)
    } else {
        Ok(Some(format!(
            "🌾 Ферма открывается после подписки на {channel}. Подпишитесь и напишите /farm снова."
        )))
    }
}

async fn farm(state: &AppState, uid: i64, action: &str) -> Result<String> {
    let now = now_secs();
    let row: Option<(i64, i64)> = sqlx::query_as("SELECT level, last_collect FROM farms WHERE user_id = ?")
        .bind(uid)
        .fetch_optional(&state.db)
        .await?;
    match action {
        "" => Ok(match row {
            None => "🌾 Фермы нет. Купить: /farm купить (50 🍫)".to_string(),
            Some((level, last)) => {
                let hours = ((now - last) / 3600).clamp(0, FARM_MAX_HOURS);
                format!(
                    "🌾 Ферма: уровень {level}, доход {} 🍫/час. Накоплено: {} 🍫. Собрать: /farm собрать",
                    level * FARM_PER_LEVEL_HOUR,
                    hours * level * FARM_PER_LEVEL_HOUR
                )
            }
        }),
        "купить" => {
            let (level, cost) = match row {
                None => (1, 50),
                Some((l, _)) => (l + 1, 100 * l),
            };
            if !economy::place_bet(&state.db, uid, cost).await? {
                return Ok(format!("Не хватает шоколадок: нужно {cost} 🍫."));
            }
            let last = row.map(|(_, last)| last).unwrap_or(now);
            sqlx::query("INSERT OR REPLACE INTO farms (user_id, level, last_collect) VALUES (?, ?, ?)")
                .bind(uid)
                .bind(level)
                .bind(last)
                .execute(&state.db)
                .await?;
            Ok(format!("🌾 Ферма улучшена до уровня {level}. Доход {} 🍫/час.", level * FARM_PER_LEVEL_HOUR))
        }
        "собрать" => {
            let Some((level, last)) = row else {
                return Ok("Фермы нет. Купить: /farm купить".to_string());
            };
            let hours = ((now - last) / 3600).clamp(0, FARM_MAX_HOURS);
            let income = hours * level * FARM_PER_LEVEL_HOUR;
            if income == 0 {
                return Ok("Пока нечего собирать: приходите через час.".to_string());
            }
            sqlx::query("UPDATE farms SET last_collect = ? WHERE user_id = ?")
                .bind(now)
                .bind(uid)
                .execute(&state.db)
                .await?;
            economy::payout(&state.db, uid, income, "farm").await?;
            Ok(format!("🌾 Собрано {income} 🍫"))
        }
        _ => Ok("Формат: /farm, /farm купить, /farm собрать".to_string()),
    }
}

async fn clan(state: &AppState, uid: i64, action: &str, arg: &str) -> Result<String> {
    let mine: Option<String> = sqlx::query_scalar("SELECT clan FROM clan_members WHERE user_id = ?")
        .bind(uid)
        .fetch_optional(&state.db)
        .await?;
    match action {
        "" | "инфо" => Ok(match mine {
            None => "🏰 Вы не в клане. Создать: /clan создать имя (200 🍫), вступить: /clan вступить имя".to_string(),
            Some(name) => {
                let (owner, treasury): (i64, i64) = sqlx::query_as("SELECT owner_id, treasury FROM clans WHERE name = ?")
                    .bind(&name)
                    .fetch_one(&state.db)
                    .await?;
                let members: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM clan_members WHERE clan = ?")
                    .bind(&name)
                    .fetch_one(&state.db)
                    .await?;
                let role = if owner == uid { "владелец" } else { "участник" };
                format!("🏰 Клан «{name}»: {members} участн., казна {treasury} 🍫. Вы — {role}. Взнос: /clan взнос сумма")
            }
        }),
        "создать" => {
            if mine.is_some() {
                return Ok("Вы уже в клане. Сначала /clan выйти.".to_string());
            }
            if arg.is_empty() {
                return Ok("Формат: /clan создать название".to_string());
            }
            let exists: Option<String> = sqlx::query_scalar("SELECT name FROM clans WHERE name = ?").bind(arg).fetch_optional(&state.db).await?;
            if exists.is_some() {
                return Ok("Клан с таким названием уже есть.".to_string());
            }
            sqlx::query("INSERT INTO clans (name, owner_id, treasury) VALUES (?, ?, 0)").bind(arg).bind(uid).execute(&state.db).await?;
            sqlx::query("INSERT INTO clan_members (user_id, clan) VALUES (?, ?)").bind(uid).bind(arg).execute(&state.db).await?;
            Ok(format!("🏰 Клан «{arg}» создан. Вступление стоит {CLAN_JOIN_COST} 🍫 и уходит вам."))
        }
        "вступить" => {
            if mine.is_some() {
                return Ok("Вы уже в клане. Сначала /clan выйти.".to_string());
            }
            let row: Option<(String, i64)> = sqlx::query_as("SELECT name, owner_id FROM clans WHERE name = ?")
                .bind(arg)
                .fetch_optional(&state.db)
                .await?;
            let Some((name, owner)) = row else {
                return Ok("Такого клана нет.".to_string());
            };
            if !economy::place_bet(&state.db, uid, CLAN_JOIN_COST).await? {
                return Ok(format!("Не хватает шоколадок: вступление стоит {CLAN_JOIN_COST} 🍫."));
            }
            economy::payout(&state.db, owner, CLAN_JOIN_COST, "clan_join").await?;
            sqlx::query("INSERT INTO clan_members (user_id, clan) VALUES (?, ?)").bind(uid).bind(&name).execute(&state.db).await?;
            Ok(format!("🏰 Вы вступили в клан «{name}». {CLAN_JOIN_COST} 🍫 ушли создателю."))
        }
        "выйти" => match mine {
            None => Ok("Вы не в клане.".to_string()),
            Some(name) => {
                sqlx::query("DELETE FROM clan_members WHERE user_id = ?").bind(uid).execute(&state.db).await?;
                Ok(format!("Вы вышли из клана «{name}»."))
            }
        },
        "взнос" => {
            let Some(name) = mine else { return Ok("Вы не в клане.".to_string()) };
            let n: i64 = arg.parse().unwrap_or(0);
            if n < 1 {
                return Ok("Формат: /clan взнос сумма".to_string());
            }
            if !economy::place_bet(&state.db, uid, n).await? {
                return Ok("Не хватает шоколадок.".to_string());
            }
            sqlx::query("UPDATE clans SET treasury = treasury + ? WHERE name = ?").bind(n).bind(&name).execute(&state.db).await?;
            Ok(format!("🏰 Взнос {n} 🍫 в казну клана «{name}»."))
        }
        _ => Ok("Формат: /clan создать название, вступить название, выйти, инфо, взнос сумма".to_string()),
    }
}

/// Курс меняется не чаще раза в час: случайный шаг ±10%.
async fn market_price(state: &AppState) -> Result<i64> {
    let now = now_secs();
    let row: Option<(i64, i64)> = sqlx::query_as("SELECT price, updated_at FROM market WHERE id = 1").fetch_optional(&state.db).await?;
    match row {
        None => {
            sqlx::query("INSERT INTO market (id, price, updated_at) VALUES (1, ?, ?)").bind(STOCK_START).bind(now).execute(&state.db).await?;
            sqlx::query("INSERT OR REPLACE INTO market_history (ts, price) VALUES (?, ?)").bind(now).bind(STOCK_START).execute(&state.db).await?;
            Ok(STOCK_START)
        }
        Some((price, updated)) if now - updated >= 3600 => {
            let factor: f64 = rand::thread_rng().gen_range(0.9..1.1);
            let new = ((price as f64 * factor).round() as i64).max(10);
            sqlx::query("UPDATE market SET price = ?, updated_at = ? WHERE id = 1").bind(new).bind(now).execute(&state.db).await?;
            sqlx::query("INSERT OR REPLACE INTO market_history (ts, price) VALUES (?, ?)").bind(now).bind(new).execute(&state.db).await?;
            Ok(new)
        }
        Some((price, _)) => Ok(price),
    }
}

async fn stock(state: &AppState, uid: i64, action: &str, arg: &str) -> Result<String> {
    let price = market_price(state).await?;
    let qty: i64 = sqlx::query_scalar("SELECT qty FROM stocks WHERE user_id = ?").bind(uid).fetch_optional(&state.db).await?.unwrap_or(0);
    match action {
        "" => stock_overview(state, price, qty).await,
        "купить" | "продать" => {
            let n: i64 = arg.parse().unwrap_or(0);
            if n < 1 {
                return Ok("Формат: /stock купить N или /stock продать N".to_string());
            }
            if action == "купить" {
                if !economy::place_bet(&state.db, uid, n * price).await? {
                    return Ok(format!("Не хватает шоколадок: нужно {} 🍫.", n * price));
                }
                set_qty(state, uid, qty + n).await?;
                Ok(format!("📈 Куплено {n} акций по {price} 🍫. Всего акций: {}", qty + n))
            } else {
                if n > qty {
                    return Ok(format!("У вас только {qty} акций."));
                }
                set_qty(state, uid, qty - n).await?;
                economy::payout(&state.db, uid, n * price, "stock_sell").await?;
                Ok(format!("📉 Продано {n} акций по {price} 🍫."))
            }
        }
        _ => Ok("Формат: /stock, /stock купить N, /stock продать N".to_string()),
    }
}

async fn set_qty(state: &AppState, uid: i64, qty: i64) -> Result<()> {
    sqlx::query("INSERT OR REPLACE INTO stocks (user_id, qty) VALUES (?, ?)").bind(uid).bind(qty).execute(&state.db).await?;
    Ok(())
}

/// Биржа шоколада: курс, изменение за сутки и последние значения.
async fn stock_overview(state: &AppState, price: i64, qty: i64) -> Result<String> {
    let now = now_secs();
    let base: Option<i64> = sqlx::query_scalar("SELECT price FROM market_history WHERE ts <= ? ORDER BY ts DESC LIMIT 1")
        .bind(now - 86_400)
        .fetch_optional(&state.db)
        .await?;
    let base = match base {
        Some(b) => Some(b),
        None => sqlx::query_scalar("SELECT price FROM market_history ORDER BY ts ASC LIMIT 1").fetch_optional(&state.db).await?,
    };
    let change = match base {
        Some(b) if b > 0 => {
            let pct = (price - b) as f64 * 100.0 / b as f64;
            let arrow = if pct >= 0.0 { "📈" } else { "📉" };
            format!("{arrow} за сутки: {pct:+.1}%")
        }
        _ => "за сутки данных пока нет".to_string(),
    };
    let recent: Vec<(i64,)> = sqlx::query_as("SELECT price FROM market_history ORDER BY ts DESC LIMIT 8")
        .fetch_all(&state.db)
        .await?;
    let trail: Vec<String> = recent.iter().rev().map(|(p,)| p.to_string()).collect();
    Ok(format!(
        "🍫 Биржа шоколада\nКурс: {price} 🍫 ({change})\nПоследние значения: {}\nУ вас акций: {qty}. Купить: /stock купить N, продать: /stock продать N",
        if trail.is_empty() { "нет".to_string() } else { trail.join(" → ") }
    ))
}

/// Курс реальных монет с CoinGecko. Кэш на минуту, чтобы не упираться в лимиты.
async fn crypto(state: &AppState) -> Result<String> {
    static CACHE: OnceLock<Mutex<Option<(i64, String)>>> = OnceLock::new();
    let now = now_secs();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Some((at, text)) = cache.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        if now - at < 60 {
            return Ok(text);
        }
    }
    let unavailable = "Курс сейчас недоступен, попробуйте через минуту.".to_string();
    let resp = state
        .http
        .get("https://api.coingecko.com/api/v3/simple/price")
        .query(&[
            ("ids", "bitcoin,ethereum,the-open-network,solana"),
            ("vs_currencies", "usd,rub"),
            ("include_24hr_change", "true"),
        ])
        .send()
        .await;
    let json: Value = match resp {
        Ok(r) => match r.json().await {
            Ok(v) => v,
            Err(_) => return Ok(unavailable),
        },
        Err(_) => return Ok(unavailable),
    };
    let coins = [
        ("bitcoin", "₿ Bitcoin"),
        ("ethereum", "Ξ Ethereum"),
        ("the-open-network", "💠 Toncoin"),
        ("solana", "◎ Solana"),
    ];
    let mut lines = Vec::new();
    for (id, label) in coins {
        let usd = json[id]["usd"].as_f64();
        let rub = json[id]["rub"].as_f64();
        let change = json[id]["usd_24h_change"].as_f64();
        match (usd, rub, change) {
            (Some(usd), Some(rub), Some(ch)) => {
                let fmt = |v: f64| if v >= 10.0 { format!("{v:.0}") } else { format!("{v:.2}") };
                lines.push(format!("{label}: ${} (≈ {} ₽), за 24ч {ch:+.1}%", fmt(usd), fmt(rub)));
            }
            _ => lines.push(format!("{label}: нет данных")),
        }
    }
    let text = format!("📊 Курс криптовалют (CoinGecko, не для торговли):\n{}", lines.join("\n"));
    *cache.lock().unwrap_or_else(|e| e.into_inner()) = Some((now, text.clone()));
    Ok(text)
}
