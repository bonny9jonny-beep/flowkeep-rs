//! Меню с баннерами. /menu — главное меню. «Список команд» — экран с разделами команд:
//! кнопки разделов в два столбца, выбранный раздел подсвечивается синим, «Назад» красный.
//! Разделы и их команды берутся из menu_catalog.rs.
//! Экран с баннером — фото с подписью: кнопки меняют подпись, а переход между баннерами
//! присылает новое фото и удаляет старое.

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde_json::{json, Value};

use crate::{
    aliases::KEYBOARD_BUTTONS,
    db, economy::{self, BuyOutcome, DailyOutcome, HOUSES},
    luck,
    menu_catalog::{Section, BOT_COMMANDS, SECTIONS},
    telegram::{CallbackQuery, TgClient},
    AppState,
};

const MENU_BANNER: &[u8] = include_bytes!("../assets/banners/menu.png");
const COMMANDS_BANNER: &[u8] = include_bytes!("../assets/banners/commands.png");

/// Кнопки нижней панели: каждая на своей строке.
const KEYBOARD_ROW_SIZES: &[usize] = &[1, 1, 1];

/// Порог, после которого подпись фото не влезает (лимит Telegram — 1024 символа).
const CAPTION_SAFE_LEN: usize = 1000;

const MAIN_TEXT: &str = "🏠 <b>Главное меню</b>\nВыберите раздел.";
const COMMANDS_TEXT: &str = "📋 <b>Список команд</b>\nВыберите раздел:";
const SHOP_TEXT: &str = "🏘 <b>Дома</b>\nНажмите кнопку, чтобы купить.";
const APP_TEXT: &str = "📱 <b>FlowKeep в приложении</b>\nИгры, инструменты и список команд. Откройте кнопкой ниже.";
const AUTO_TEXT: &str = "💤 <b>Автоответчик</b>\n\n\
Включить или выключить: <code>/toggle_autoreply</code>.\n\n\
С Premium доступен лимит спама до 60 сообщений.";
const AI_TEXT: &str = "🧠 <b>AI-ассистент</b>\n\n\
Отвечает на сообщения с помощью Gemini.\n\
Ключ: <code>/set_key &lt;KEY&gt;</code>\n\
Режимы: <code>/settings</code>";
const SEC_GAMES: &str = "🎮 <b>Игры на двоих</b>\n\
<code>/ttt</code> — крестики-нолики\n\
<code>/checkers</code>, <code>/checkers_stop</code> — шашки\n\n\
Ответьте на сообщение соперника, чтобы вызвать его. Вызов ждёт ответа 2 минуты.";

/// Экранирование динамического текста в HTML-сообщениях.
fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn btn(text: &str, data: &str) -> Value {
    json!({ "text": text, "callback_data": data })
}

/// Строки кнопок и кнопка «⬅️ Назад», ведущая на экран `to`.
fn back(mut rows: Vec<Vec<Value>>, to: &str) -> Value {
    rows.push(vec![btn("⬅️ Назад", to)]);
    json!({ "inline_keyboard": rows })
}

/// Раздел главного меню: «Назад» ведёт в главное меню.
fn section(rows: Vec<Vec<Value>>) -> Value {
    back(rows, "mn:home")
}

fn main_markup() -> Value {
    json!({ "inline_keyboard": [
        [btn("💰 Баланс", "mn:bal"), btn("🎁 Бонус", "mn:daily")],
        [btn("🏘 Дома", "mn:shop"), btn("💍 Свадьба", "mn:wed")],
        [btn("⭐ Шоколадки за Stars", "mn:stars"), btn("👑 Премиум", "mn:prem")],
        [btn("🎮 Игры", "mn:games"), btn("🎲 Развлечения", "mn:fun")],
        [btn("📋 Список команд", "mn:help")],
    ]})
}

/// Список команд: кнопки разделов в два столбца. `active` — подсвеченный раздел
/// (например "mn:sec:eco"), пустая строка — ничего. `back_to` — куда ведёт красная кнопка.
fn commands_markup(active: &str, back_to: &str) -> Value {
    let mut rows: Vec<Vec<Value>> = SECTIONS
        .chunks(2)
        .map(|pair| {
            pair.iter()
                .map(|s| {
                    let data = format!("mn:sec:{}", s.key);
                    let mut b = btn(&format!("{} {}", s.icon, s.short), &data);
                    if data == active {
                        b["style"] = json!("primary");
                    }
                    b
                })
                .collect()
        })
        .collect();
    let mut back_btn = btn("⬅️ Назад", back_to);
    back_btn["style"] = json!("danger");
    rows.push(vec![back_btn]);
    json!({ "inline_keyboard": rows })
}

/// Текст раздела: заголовок и все его команды с описаниями.
fn section_text(s: &Section) -> String {
    let mut out = format!("{} <b>{}</b>\n", s.icon, esc(s.title));
    for (cmd, desc) in s.items {
        out.push_str(&format!("\n<code>{}</code> — {}", esc(cmd), esc(desc)));
    }
    out
}

fn profile_markup() -> Value {
    json!({ "inline_keyboard": [
        [btn("🔥 Приобрести премиум", "mn:prem")],
        [btn("💤 Автоответчик", "mn:prof:auto")],
        [btn("🕐 Часы в имени", "mn:prof:clock")],
        [btn("🧠 AI-ассистент", "mn:prof:ai")],
        [btn("🎁 Пригласить друга", "mn:prof:invite")],
    ]})
}

fn planned_card(title: &str, items: &str) -> String {
    format!("{title}\n\n{items}\n\n<b>Статус:</b> в плане. Эта функция ещё не подключена к FlowKeep.")
}

fn shop_rows() -> Vec<Vec<Value>> {
    HOUSES
        .iter()
        .map(|h| vec![btn(&format!("{} — {} 🍫", h.name, h.price), &format!("mn:buy:{}", h.code))])
        .collect()
}

/// Постоянная панель внизу экрана (личка). Нажатие присылает подпись кнопки как текст.
pub fn reply_keyboard() -> Value {
    let mut rows: Vec<Value> = Vec::new();
    let mut buttons = KEYBOARD_BUTTONS.iter();
    for &size in KEYBOARD_ROW_SIZES {
        let row: Vec<Value> = buttons
            .by_ref()
            .take(size)
            .map(|(label, _)| json!({ "text": label }))
            .collect();
        if !row.is_empty() {
            rows.push(Value::Array(row));
        }
    }
    json!({ "keyboard": rows, "resize_keyboard": true })
}

/// Главное меню: фото с баннером и кнопками.
pub async fn send_main(tg: &TgClient, chat_id: i64) -> Result<()> {
    tg.send_photo(chat_id, MENU_BANNER, MAIN_TEXT, Some(main_markup())).await?;
    Ok(())
}

/// Список команд: фото с баннером и разделами. Также открывается при /start.
pub async fn send_commands(tg: &TgClient, chat_id: i64) -> Result<()> {
    tg.send_photo(chat_id, COMMANDS_BANNER, COMMANDS_TEXT, Some(commands_markup("", "mn:home")))
        .await?;
    Ok(())
}

/// Текст карточки профиля: имя, ID, текущий план.
async fn profile_text(state: &AppState, user_id: i64, name: &str) -> Result<String> {
    let until = economy::premium_until(&state.db, user_id).await?;
    let plan = if until > now() {
        let days = (until - now() + 86_399) / 86_400;
        format!("Премиум, осталось {days} дн.")
    } else {
        "Бесплатный".to_string()
    };
    Ok(format!(
        "👤 <b>Профиль</b>\n\n<blockquote>Имя: {}\nID: {user_id}\nТекущий план: {plan}</blockquote>\n\n\
         🔥 С Premium доступны автоответчик, лимит спама до 60 сообщений и другие полезные функции.",
        esc(name)
    ))
}

/// Карточка профиля.
pub async fn send_profile(
    tg: &TgClient,
    state: &AppState,
    chat_id: i64,
    user_id: i64,
    name: &str,
) -> Result<()> {
    let text = profile_text(state, user_id, name).await?;
    tg.send_rich(chat_id, &text, Some(profile_markup())).await?;
    Ok(())
}

/// Регистрирует команды в Telegram, чтобы по «/» в личке и группах появлялась подсказка.
/// Нажатие на команду вставляет её в поле ввода.
pub async fn register_commands(tg: &TgClient) -> Result<()> {
    let commands: Vec<Value> = BOT_COMMANDS
        .iter()
        .map(|(name, desc)| json!({ "command": name, "description": desc }))
        .collect();
    for scope in [json!({ "type": "all_private_chats" }), json!({ "type": "all_group_chats" })] {
        tg.set_my_commands(&commands, scope).await?;
    }
    Ok(())
}

/// /app: кнопка, которая открывает Mini App внутри Telegram.
pub async fn send_app(tg: &TgClient, state: &AppState, chat_id: i64) -> Result<()> {
    match state.webapp_url.as_deref() {
        Some(url) => {
            let markup = json!({ "inline_keyboard": [[
                { "text": "📱 Открыть приложение", "web_app": { "url": url } }
            ]]});
            tg.send_rich(chat_id, APP_TEXT, Some(markup)).await?;
        }
        None => {
            tg.send_rich(
                chat_id,
                "Приложение пока не подключено. Владельцу бота: задайте WEBAPP_URL (адрес https).",
                None,
            )
            .await?;
        }
    }
    Ok(())
}

/// /menu открывает главное меню. false — команда не из меню.
pub async fn handle_command(tg: &TgClient, chat_id: i64, command: &str) -> Result<bool> {
    if command != "/menu" {
        return Ok(false);
    }
    send_main(tg, chat_id).await?;
    Ok(true)
}

/// Обновляет экран: фото — подпись, текст — текст.
async fn show(tg: &TgClient, chat: i64, mid: i32, on_photo: bool, text: &str, markup: Value) -> Result<()> {
    if on_photo {
        tg.edit_caption(chat, mid, text, Some(markup)).await
    } else {
        tg.edit_rich(chat, mid, text, Some(markup)).await
    }
}

/// Как show, но если текст не влезает в подпись фото, шлёт текстовое сообщение вместо фото.
async fn show_long(tg: &TgClient, chat: i64, mid: i32, on_photo: bool, text: &str, markup: Value) -> Result<()> {
    if on_photo && text.chars().count() > CAPTION_SAFE_LEN {
        tg.send_rich(chat, text, Some(markup)).await?;
        let _ = tg.delete_message(chat, mid).await;
        return Ok(());
    }
    show(tg, chat, mid, on_photo, text, markup).await
}

/// Переход на другой баннер: новое фото вместо старого сообщения.
async fn banner_screen(
    tg: &TgClient,
    chat: i64,
    mid: i32,
    banner: &'static [u8],
    text: &str,
    markup: Value,
) -> Result<()> {
    tg.send_photo(chat, banner, text, Some(markup)).await?;
    let _ = tg.delete_message(chat, mid).await;
    Ok(())
}

pub async fn handle_callback(tg: &TgClient, state: &AppState, cq: CallbackQuery) -> Result<()> {
    let Some(msg) = cq.message.as_ref() else {
        return tg.answer_callback(&cq.id, "Сообщение недоступно").await;
    };
    let (chat, mid) = (msg.chat.id, msg.message_id);
    let on_photo = msg.photo.is_some();
    let user = cq.from.id;
    let name = cq.from.first_name.clone().unwrap_or_else(|| "игрок".to_string());
    tg.answer_callback(&cq.id, "").await?;
    db::ensure_user(&state.db, user).await?;

    let data = cq.data.clone().unwrap_or_default();
    let action = data.strip_prefix("mn:").unwrap_or("").to_string();

    if let Some(code) = action.strip_prefix("buy:") {
        let note = match HOUSES.iter().find(|h| h.code == code) {
            Some(house) => match economy::buy_house(&state.db, user, house).await? {
                BuyOutcome::Bought(name) => format!("Куплен {}.", esc(&name)),
                BuyOutcome::AlreadyOwned => format!("У вас уже есть {}.", esc(house.name)),
                BuyOutcome::NotEnough => format!("Не хватает Шоколадок: нужно {} 🍫", house.price),
            },
            None => "Такого дома нет.".to_string(),
        };
        let text = format!("{note}\n\n{SHOP_TEXT}");
        return show(tg, chat, mid, on_photo, &text, section(shop_rows())).await;
    }

    // Раздел списка команд: все команды раздела, подсвечен выбранный.
    if let Some(key) = action.strip_prefix("sec:") {
        if let Some(s) = SECTIONS.iter().find(|s| s.key == key) {
            let markup = commands_markup(&format!("mn:sec:{}", s.key), "mn:help");
            return show_long(tg, chat, mid, on_photo, &section_text(s), markup).await;
        }
    }

    match action.as_str() {
        "home" => banner_screen(tg, chat, mid, MENU_BANNER, MAIN_TEXT, main_markup()).await,
        "help" => {
            banner_screen(tg, chat, mid, COMMANDS_BANNER, COMMANDS_TEXT, commands_markup("", "mn:home")).await
        }

        "prof:home" => {
            let text = profile_text(state, user, &name).await?;
            show(tg, chat, mid, on_photo, &text, profile_markup()).await
        }
        "prof:auto" => show(tg, chat, mid, on_photo, AUTO_TEXT, back(vec![], "mn:prof:home")).await,
        "prof:ai" => show(tg, chat, mid, on_photo, AI_TEXT, back(vec![], "mn:prof:home")).await,
        "prof:clock" => {
            let text = planned_card("🕐 <b>Часы в имени</b>", "Время в имени профиля.");
            show(tg, chat, mid, on_photo, &text, back(vec![], "mn:prof:home")).await
        }
        "prof:invite" => {
            let text = planned_card("🎁 <b>Пригласить друга</b>", "Ссылка для приглашения друзей.");
            show(tg, chat, mid, on_photo, &text, back(vec![], "mn:prof:home")).await
        }

        "bal" => {
            let b = economy::balance(&state.db, user).await?;
            let text = format!("💰 <b>Баланс</b>\nВаш баланс: {b} 🍫");
            show(tg, chat, mid, on_photo, &text, section(vec![])).await
        }

        "daily" => {
            let text = match economy::claim_daily(&state.db, user, now()).await? {
                DailyOutcome::Claimed { reward, balance } => {
                    format!("🎁 <b>Бонус получен</b>\n+{reward} 🍫\nБаланс: {balance} 🍫")
                }
                DailyOutcome::Wait { secs_left } => {
                    format!("⏳ Бонус уже получен. Следующий будет примерно через {} ч.", secs_left / 3600 + 1)
                }
            };
            show(tg, chat, mid, on_photo, &text, section(vec![])).await
        }

        "shop" => show(tg, chat, mid, on_photo, SHOP_TEXT, section(shop_rows())).await,

        "wed" => {
            let text = if economy::spouse_of(&state.db, user).await?.is_some() {
                "💞 <b>Вы в браке</b>\n<code>/spouse</code> — супруг\n<code>/divorce</code> — развод".to_string()
            } else {
                format!(
                    "💍 <b>Свадьба</b>\nЧтобы сделать предложение, ответьте в группе командой <code>/marry</code> на сообщение человека.\nСтоимость: {} 🍫",
                    economy::WEDDING_COST
                )
            };
            show(tg, chat, mid, on_photo, &text, section(vec![])).await
        }

        "stars" => {
            economy::send_star_invoices(tg, chat).await?;
            tg.send_message(chat, "⭐ Выберите пакет Шоколадок в счетах выше.", None).await?;
            Ok(())
        }

        "prem" => {
            let until = economy::premium_until(&state.db, user).await?;
            let (text, rows) = if until > now() {
                let days = (until - now() + 86_399) / 86_400;
                (
                    format!("👑 <b>Премиум активен</b>\nОсталось {days} дн. Ежедневный бонус удвоен."),
                    vec![vec![btn("🔄 Продлить", "mn:prembuy")]],
                )
            } else {
                (
                    format!(
                        "👑 <b>Премиум</b>\nЕжедневный бонус удвоен.\nЦена: {} ⭐ на {} дн.",
                        economy::PREMIUM_PRICE_STARS,
                        economy::PREMIUM_DAYS
                    ),
                    vec![vec![btn("👑 Купить", "mn:prembuy")]],
                )
            };
            show(tg, chat, mid, on_photo, &text, section(rows)).await
        }

        "prembuy" => {
            economy::send_premium_invoice(tg, chat).await?;
            Ok(())
        }

        "games" => show(tg, chat, mid, on_photo, SEC_GAMES, section(vec![])).await,

        "fun" => {
            let rows = vec![vec![btn("🎲 Кубик", "mn:dice"), btn("🪙 Монетка", "mn:coin")]];
            show(tg, chat, mid, on_photo, "🎲 <b>Развлечения</b>", section(rows)).await
        }

        "dice" => luck::dice(tg, state, chat, user, "").await,
        "coin" => luck::coin(tg, state, chat, user, "").await,

        _ => tg.answer_callback(&cq.id, "Неизвестная кнопка").await,
    }
}
