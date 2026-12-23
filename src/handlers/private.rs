use std::time::Duration;

use anyhow::Result;
use zeroize::Zeroizing;

use crate::{
    aliases, calc, checkers, crypto, db, economy, extras, info, luck, menu, play,
    error::AppError,
    telegram::{Message, TgClient},
    ttt, AppState,
};

#[allow(dead_code)]
const HELP: &str = "❓ <b>Команды</b>\n\
\n\
<b>Ключ и настройки</b>\n\
<code>/set_key &lt;KEY&gt;</code> — ключ Gemini, <code>/delete_key</code> — удалить\n\
<code>/settings</code> — настройки\n\
<code>/profile</code> — профиль\n\
<code>/toggle_analysis</code>, <code>/toggle_autoreply</code> — режимы\n\
\n\
<b>Инструменты</b>\n\
<code>/menu</code> — меню с кнопками\n\
<code>/app</code> — приложение внутри Telegram\n\
<code>/calc &lt;выражение&gt;</code> — калькулятор\n\
<code>/count [N]</code> — обратный отсчёт (до 10)\n\
<code>/time [город]</code> — время в России\n\
<code>/weather &lt;город&gt;</code> — погода\n\
<code>/stats</code> — ваша статистика\n\
<code>/test_repeat &lt;N&gt; &lt;текст&gt;</code> — тест доставки (до 5 в вашу личку)\n\
\n\
<b>Игры и развлечения</b>\n\
<code>/ttt</code> — крестики-нолики с ботом\n\
<code>/checkers</code>, <code>/checkers_stop</code> — шашки\n\
<code>/dice</code>, <code>/coin</code> — кубик и монетка со ставками (<code>/dice 50 4</code>, <code>/coin 100 орёл</code>)\n\
<code>/8ball</code>, <code>/rate</code>, <code>/love</code> — развлечения\n\
\n\
<b>Экономика</b>\n\
<code>/balance</code>, <code>/daily</code> — баланс и бонус\n\
<code>/pay &lt;сумма&gt;</code> (ответом) — перевод\n\
<code>/shop</code>, <code>/buy &lt;код&gt;</code>, <code>/houses</code> — дома\n\
<code>/stars</code> — Шоколадки за Telegram Stars\n\
<code>/marry</code> (ответом), <code>/divorce</code>, <code>/spouse</code> — свадьба\n\
<code>/premium</code> — премиум, удвоенный бонус\n\
\n\
Текстом: «погода Москва», «баланс». В группе: «Крабик, погода Москва».\n\
В группе: <code>/ttt</code>, <code>/checkers</code> — игры на двоих, ответьте на сообщение, чтобы вызвать игрока.";

const WELCOME: &str = "🤖 <b>Привет, я Крабик.</b>\n\
\n\
Пишите мне текстом: «погода Москва», «баланс». Или нажимайте кнопки внизу.\n\
Кнопка «🛠 Установка» покажет, как настроить бота в группе.\n\
\n\
<b>Чаты и ключ Gemini</b>\n\
Подключение: Telegram Business → Чат-боты.\n\
Ключ Gemini: <code>/set_key &lt;KEY&gt;</code>";

pub async fn handle(tg: &TgClient, state: &AppState, msg: Message) -> Result<()> {
    let (Some(from), Some(text)) = (msg.from.as_ref(), msg.text.as_deref()) else {
        return Ok(());
    };
    let user_id = from.id;
    let chat_id = msg.chat.id;

    // Текст вида «погода Москва» или кнопка клавиатуры превращается в команду.
    let aliased = aliases::to_command(text, false);
    let text = aliased.as_deref().unwrap_or(text);

    let (head, args) = match text.split_once(char::is_whitespace) {
        Some((h, a)) => (h, a.trim()),
        None => (text, ""),
    };
    let command = head.split('@').next().unwrap_or(head);

    db::ensure_user(&state.db, user_id).await?;

    if crate::utils::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }
    if crate::birthday::handle_command(tg, state, &msg, command, args).await? {
        return Ok(());
    }

    match command {
        "/help" => menu::send_commands(tg, chat_id).await?,
        "/app" => menu::send_app(tg, state, chat_id).await?,
        "/start" => {
            tg.send_rich(chat_id, WELCOME, Some(menu::reply_keyboard())).await?;
            menu::send_commands(tg, chat_id).await?;
        }

        "/settings" => {
            let has_key = db::get_encrypted_key(&state.db, user_id).await?.is_some();
            let flags = db::get_flags(&state.db, user_id).await?;
            let (analysis, autoreply) = flags
                .map(|f| (f.analysis_mode != 0, f.autoreply != 0))
                .unwrap_or((false, false));
            let info = format!(
                "⚙️ <b>Настройки</b>\nКлюч Gemini: {}\nРежим анализа: {}\nАвтоответчик: {}",
                if has_key { "задан" } else { "не задан" },
                on_off(analysis),
                on_off(autoreply),
            );
            tg.send_rich(chat_id, &info, None).await?;
        }

        "/profile" => {
            let name = from.first_name.as_deref().unwrap_or("игрок");
            menu::send_profile(tg, state, chat_id, user_id, name).await?;
        }

        "/set_key" => {
            if args.is_empty() {
                tg.send_rich(chat_id, "Формат: <code>/set_key &lt;GEMINI_API_KEY&gt;</code>", None).await?;
            } else {
                let key = Zeroizing::new(args.to_string());
                let blob = crypto::encrypt(&state.master_key, key.as_str())?;
                db::set_encrypted_key(&state.db, user_id, &blob).await?;
                if let Err(e) = tg.delete_message(chat_id, msg.message_id).await {
                    tracing::debug!(error = %e, "не удалось удалить сообщение с ключом");
                }
                tg.send_message(chat_id, "Ключ сохранён в зашифрованном виде.", None).await?;
            }
        }

        "/delete_key" => {
            db::delete_key(&state.db, user_id).await?;
            tg.send_message(chat_id, "Ключ удалён.", None).await?;
        }

        "/toggle_analysis" => {
            let current = db::get_flags(&state.db, user_id)
                .await?
                .map(|f| f.analysis_mode != 0)
                .unwrap_or(false);
            db::set_flag(&state.db, user_id, db::Flag::AnalysisMode, !current).await?;
            tg.send_message(chat_id, &format!("Режим анализа: {}", on_off(!current)), None).await?;
        }

        "/toggle_autoreply" => {
            let current = db::get_flags(&state.db, user_id)
                .await?
                .map(|f| f.autoreply != 0)
                .unwrap_or(false);
            db::set_flag(&state.db, user_id, db::Flag::Autoreply, !current).await?;
            tg.send_message(chat_id, &format!("Автоответчик: {}", on_off(!current)), None).await?;
        }

        "/calc" => {
            if args.is_empty() {
                tg.send_message(chat_id, "Формат: /calc 2+3*4", None).await?;
            } else {
                let out = match calc::evaluate(args) {
                    Ok(v) => format!("{args} = {}", calc::format_number(v)),
                    Err(e) => format!("Не получилось посчитать: {e}"),
                };
                tg.send_message(chat_id, &out, None).await?;
            }
        }

        // Обратный отсчёт: сообщение редактируется каждую секунду.
        "/count" => {
            let n = args.parse::<u32>().unwrap_or(5).clamp(1, 10);
            let sent = tg.send_rich(chat_id, &n.to_string(), None).await?;
            for k in (0..n).rev() {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let label = if k == 0 { "Пуск!".to_string() } else { k.to_string() };
                tg.edit_rich(chat_id, sent.message_id, &label, None).await?;
            }
        }

        "/ttt" => {
            ttt::start(tg, &state.ttt, user_id, chat_id).await?;
        }

        "/checkers" => {
            checkers::start(tg, &state.db, user_id, chat_id).await?;
        }

        "/checkers_stop" => {
            let stopped = checkers::stop(&state.db, user_id).await?;
            let text = if stopped { "Партия остановлена." } else { "Активной партии нет." };
            tg.send_message(chat_id, text, None).await?;
        }

        "/stats" => {
            let chats = sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM business_connections WHERE user_id = ?",
            )
            .bind(user_id)
            .fetch_one(&state.db)
            .await?;
            let msgs = sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM message_history mh
                 JOIN business_connections bc
                   ON bc.business_connection_id = mh.business_connection_id
                 WHERE bc.user_id = ?",
            )
            .bind(user_id)
            .fetch_one(&state.db)
            .await?;
            let out = format!(
                "📊 <b>Ваша статистика</b>\nПодключений Business: {chats}\nСохранено сообщений: {msgs}"
            );
            tg.send_rich(chat_id, &out, None).await?;
        }

        // Тест доставки: только в вашу личку, не больше 5 сообщений.
        "/test_repeat" => {
            let mut parts = args.splitn(2, char::is_whitespace);
            let n: u32 = parts.next().unwrap_or("").parse().unwrap_or(0);
            let body = parts.next().unwrap_or("").trim();
            if n == 0 || body.is_empty() {
                tg.send_rich(chat_id, "Формат: <code>/test_repeat 3 текст</code>, не больше 5 сообщений.", None).await?;
            } else {
                let n = n.min(5);
                for i in 0..n {
                    tg.send_message(chat_id, body, None).await?;
                    if i + 1 < n {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                }
            }
        }

        _ => {
            if info::handle_command(tg, chat_id, command).await? {
                // Справка показана.
            } else if menu::handle_command(tg, chat_id, command).await? {
                // Меню уже показано.
            } else if economy::handle_command(tg, state, &msg, command, args).await? {
                // Команда экономики уже обработана.
            } else if luck::handle_command(tg, state, &msg, command, args).await? {
                // Кубик или монетка (с анимацией и ставками) отработали.
            } else if let Some(reply) = play::command(chat_id, command, args) {
                tg.send_message(chat_id, &reply, None).await?;
            } else if let Some(reply) = extras::fun_command(&state.http, command, args).await {
                tg.send_message(chat_id, &reply, None).await?;
            } else {
                tg.send_rich(chat_id, HELP, None).await?;
            }
        }
    }

    Ok(())
}

fn on_off(v: bool) -> &'static str {
    if v { "вкл" } else { "выкл" }
}

pub async fn load_user_key(
    state: &AppState,
    user_id: i64,
) -> Result<Zeroizing<String>, AppError> {
    let blob = db::get_encrypted_key(&state.db, user_id)
        .await?
        .ok_or(AppError::MissingApiKey)?;
    crypto::decrypt(&state.master_key, &blob)
}
