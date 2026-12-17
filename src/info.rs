//! Справочные тексты: установка в группе, команды группы, валюта, игры, свадьба.

use anyhow::Result;

use crate::telegram::TgClient;

const SETUP: &str = "🛠 <b>Как настроить FlowKeep в группе</b>\n\
\n\
1. Добавьте бота в группу.\n\
2. Сделайте его администратором с правами «Удалять сообщения» и «Блокировать пользователей».\n\
3. В @BotFather выполните <code>/setprivacy</code>, выберите бота и нажмите Disable. Тогда бот видит обычные сообщения.\n\
4. В группе напишите <code>/antispam</code> и включите нужные фильтры кнопками.\n\
5. Наказания: ответьте на сообщение нарушителя командой <code>/mute 10м</code>, <code>/ban</code>, <code>/kick</code> или <code>/warn</code>. Работают только у администраторов.\n\
6. Игры на двоих: <code>/ttt</code> (крестики-нолики) и <code>/checkers</code> (шашки).\n\
7. Текстом: «FlowKeep, погода Москва», «FlowKeep баланс».\n\
\n\
Все команды группы: <code>/help</code>";

const GROUP_HELP: &str = "📋 <b>Команды FlowKeep в группе</b>\n\
\n\
<b>Для всех</b>\n\
<code>/menu</code>, <code>/balance</code>, <code>/daily</code>, <code>/pay</code>, <code>/shop</code>, <code>/buy</code>, <code>/houses</code>, <code>/marry</code>, <code>/spouse</code>, <code>/divorce</code>, <code>/time</code>, <code>/weather</code>, <code>/dice</code>, <code>/coin</code>, <code>/8ball</code>, <code>/rate</code>, <code>/love</code>, <code>/ttt</code>, <code>/checkers</code>\n\
<b>Статистика</b>\n\
<code>/stats</code> (ответом — чужая), <code>/top [неделя|месяц|все]</code>. Можно писать <code>!бан</code> или <code>.топ</code>.\n\
\n\
<b>Для администраторов</b>\n\
<code>/antispam</code>, <code>/addword</code>, <code>/delword</code>, <code>/words</code>, <code>/mute</code>, <code>/unmute</code>, <code>/ban</code>, <code>/unban</code>, <code>/kick</code>, <code>/warn</code>\n\
\n\
Время в наказаниях: 10м, 2ч, 3д, 1н или навсегда.\n\
\n\
Текстом: «FlowKeep, погода Москва». Как настроить: <code>/setup</code>";

const CURRENCY: &str = "🍫 <b>Шоколадки золотые</b> — внутренняя валюта FlowKeep.\n\
\n\
<b>Как получить</b>\n\
• <code>/daily</code> каждый день, с премиумом вдвое больше\n\
• переводы от друзей: <code>/pay</code>\n\
• пополнение за Telegram Stars: <code>/stars</code>\n\
\n\
<b>На что потратить</b>\n\
• дома: <code>/shop</code>\n\
• свадьба: <code>/marry</code>\n\
• премиум: <code>/premium</code>";

const WEDDING: &str = "💍 <b>Свадьба</b>\n\
\n\
В группе ответьте на сообщение человека командой <code>/marry</code>.\n\
Свадьба стоит 500 🍫, платит предложивший.\n\
\n\
Супруг: <code>/spouse</code>\n\
Развод: <code>/divorce</code>";

const BETS: &str = "🎰 <b>Ставки на Шоколадки</b>\n\
\n\
🎲 <b>Кубик</b> (анимация Telegram, число определяет сам кубик)\n\
<code>/dice 50 4</code> — ставка 50 на число 4, выигрыш <b>x5</b>\n\
<code>/dice 50 чет</code> или <code>/dice 50 нечет</code> — выигрыш <b>x2</b>\n\
\n\
🪙 <b>Монетка</b>\n\
<code>/coin 100 орёл</code> или <code>/coin 100 решка</code> — выигрыш <b>x2</b>\n\
\n\
Ставка от 1 до 100000 🍫. Без ставки игра бесплатная: <code>/dice</code> и <code>/coin</code>.";

const GAMES: &str = "🎮 <b>Игры на двоих</b>\n\
\n\
В группе:\n\
<code>/ttt</code> — крестики-нолики\n\
<code>/checkers</code> — шашки\n\
\n\
Ответьте на сообщение соперника, чтобы вызвать его. Вызов ждёт ответа 2 минуты.";

/// Справочные команды. false — команда не из этого набора.
pub async fn handle_command(tg: &TgClient, chat_id: i64, command: &str) -> Result<bool> {
    let text = match command {
        "/setup" => SETUP,
        "/help" => GROUP_HELP,
        "/currency" => CURRENCY,
        "/wedding" => WEDDING,
        "/games" => GAMES,
        "/bets" => BETS,
        _ => return Ok(false),
    };
    tg.send_rich(chat_id, text, None).await?;
    Ok(true)
}
