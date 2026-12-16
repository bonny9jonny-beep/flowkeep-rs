//! Меню с баннерами. /menu — главное меню. «Список команд» — экран со списком команд
//! (трекер, команды с точкой, исчезающие медиа). Выбранный пункт подсвечивается синим,
//! «Назад» красный. Профиль — карточка с кнопками под ней.
//! Экран с баннером — фото с подписью: кнопки меняют подпись, а переход между баннерами
//! присылает новое фото и удаляет старое.

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde_json::{json, Value};

use crate::{
    aliases::KEYBOARD_BUTTONS,
    db, economy::{self, BuyOutcome, DailyOutcome, HOUSES},
    luck,
    telegram::{CallbackQuery, TgClient},
    AppState,
};

const MENU_BANNER: &[u8] = include_bytes!("../assets/banners/menu.png");
const COMMANDS_BANNER: &[u8] = include_bytes!("../assets/banners/commands.png");

/// Кнопки нижней панели: каждая на своей строке.
const KEYBOARD_ROW_SIZES: &[usize] = &[1, 1, 1];

/// Команды с точкой из списка команд. Описания пока заглушки — впишите свои.
const DOT_COMMANDS: &[&str] = &["mute", "spam", "clone", "info", "calc", "online", "type"];

const MAIN_TEXT: &str = "🏠 <b>Главное меню</b>\nВыберите раздел.";
const COMMANDS_TEXT: &str = "📋 <b>Список команд</b>\nВыберите команду:";
const SHOP_TEXT: &str = "🏘 <b>Дома</b>\nНажмите кнопку, чтобы купить.";

const TRACKER_TEXT: &str = "🔍 <b>Трекер сообщений</b>\n\n\
<blockquote>Бот автоматически сохраняет и отправляет вам удалённые и изменённые сообщения. \
Вы можете настроить отслеживание в разделе «Настройки».</blockquote>\n\n\
<b>Бесплатный тариф:</b>\nДо 50 удалённых и изменённых сообщений в день.";

const MEDIA_TEXT: &str = "👁 <b>Сохранение исчезающих медиа</b>\n\n\
Чтобы сохранить исчезающее фото, видео, кружок или голосовое сообщение:\n\n\
• Не открывайте его.\n\
• Смахните сообщение в сторону и ответьте на него любой фразой.\n\
• Отправьте ответ.\n\n\
FlowKeep автоматически сохранит и отправит медиа вам.\n\n\
⚠️ <b>Важно:</b> после открытия фото, видео, кружка или голосового сообщения сохранить его уже не получится.";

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
        [btn("⭐ Ириски за Stars", "mn:stars"), btn("👑 Премиум", "mn:prem")],
        [btn("🎮 Игры", "mn:games"), btn("🎲 Развлечения", "mn:fun")],
        [btn("📋 Список команд", "mn:help")],
    ]})
}

/// Список команд, как на скрине. `active` — пункт, который подсвечивается синим
/// (например "mn:sec:tracker"), пустая строка — ничего. `back_to` — куда ведёт красная кнопка.
fn commands_markup(active: &str, back_to: &str) -> Value {
    let item = |label: &str, data: &str| {
        let mut b = btn(label, data);
        if data == active {
            b["style"] = json!("primary");
        }
        b
    };
    let mut back_btn = btn("⬅️ Назад", back_to);
    back_btn["style"] = json!("danger");

    json!({ "inline_keyboard": [
        [item("трекер сообщений", "mn:sec:tracker")],
        [
            item(".mute", "mn:cmd:mute"),
            item(".spam", "mn:cmd:spam"),
            item(".clone", "mn:cmd:clone"),
            item(".info", "mn:cmd:info"),
        ],
        [
            item(".calc", "mn:cmd:calc"),
            item(".online", "mn:cmd:online"),
            item(".type", "mn:cmd:type"),
        ],
        [item("исчезающие медиа", "mn:sec:media")],
        [back_btn],
    ]})
}

fn planned_card(title: &str, items: &str) -> String {
    format!("{title}\n\n{items}\n\n<b>Статус:</b> в плане. Эта функция ещё не подключена к FlowKeep.")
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

fn shop_rows() -> Vec<Vec<Value>> {
    HOUSES
        .iter()
        .map(|h| vec![btn(&format!("{} — {} 🍬", h.name, h.price), &format!("mn:buy:{}", h.code))])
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

/// Список команд: фото с баннером и списком.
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

/// Карточка профиля: имя, ID, текущий план.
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

const APP_TEXT: &str = "📱 <b>FlowKeep в приложении</b>\nИгры, инструменты и список команд. Откройте кнопкой ниже.";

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
                BuyOutcome::NotEnough => format!("Не хватает Ирисок: нужно {} 🍬", house.price),
            },
            None => "Такого дома нет.".to_string(),
        };
        let text = format!("{note}\n\n{SHOP_TEXT}");
        return show(tg, chat, mid, on_photo, &text, section(shop_rows())).await;
    }

    // Команда с точкой из списка: карточка с подсветкой её кнопки.
    if let Some(name) = action.strip_prefix("cmd:") {
        if let Some(cmd) = DOT_COMMANDS.iter().find(|c| **c == name) {
            let text = format!("<b>.{cmd}</b>\n\nОписание команды пока не добавлено.");
            let markup = commands_markup(&format!("mn:cmd:{cmd}"), "mn:help");
            return show(tg, chat, mid, on_photo, &text, markup).await;
        }
    }

    match action.as_str() {
        "home" => banner_screen(tg, chat, mid, MENU_BANNER, MAIN_TEXT, main_markup()).await,
        "help" => banner_screen(tg, chat, mid, COMMANDS_BANNER, COMMANDS_TEXT, commands_markup("", "mn:home")).await,

        "sec:tracker" => {
            show(tg, chat, mid, on_photo, TRACKER_TEXT, commands_markup("mn:sec:tracker", "mn:help")).await
        }
        "sec:media" => {
            show(tg, chat, mid, on_photo, MEDIA_TEXT, commands_markup("mn:sec:media", "mn:help")).await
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
            let text = format!("💰 <b>Баланс</b>\nВаш баланс: {b} 🍬");
            show(tg, chat, mid, on_photo, &text, section(vec![])).await
        }

        "daily" => {
            let text = match economy::claim_daily(&state.db, user, now()).await? {
                DailyOutcome::Claimed { reward, balance } => {
                    format!("🎁 <b>Бонус получен</b>\n+{reward} 🍬\nБаланс: {balance} 🍬")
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
                    "💍 <b>Свадьба</b>\nЧтобы сделать предложение, ответьте в группе командой <code>/marry</code> на сообщение человека.\nСтоимость: {} 🍬",
                    economy::WEDDING_COST
                )
            };
            show(tg, chat, mid, on_photo, &text, section(vec![])).await
        }

        "stars" => {
            economy::send_star_invoices(tg, chat).await?;
            tg.send_message(chat, "⭐ Выберите пакет Ирисок в счетах выше.", None).await?;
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
