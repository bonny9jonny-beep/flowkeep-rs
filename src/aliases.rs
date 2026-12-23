//! Вызов бота текстом: «погода Москва», «баланс», а в группе — «Крабик, погода Москва».
//! Также кнопки постоянной клавиатуры (подпись кнопки → команда).

/// Имя бота в тексте. В группе текст без имени игнорируется.
pub const BOT_NAME: &str = "крабик";

/// Кнопки постоянной клавиатуры в личке: подпись → команда.
pub const KEYBOARD_BUTTONS: &[(&str, &str)] = &[
    ("• Список команд", "/help"),
    ("• Настройки", "/settings"),
    ("• Профиль", "/profile"),
];

/// Фразы → команды. Более длинные фразы идут первыми, чтобы «мои дома» не спутался с «дома».
const PHRASES: &[(&str, &str)] = &[
    ("мои дома", "/houses"),
    ("что такое шоколадки", "/currency"),
    ("что такое ириски", "/currency"),
    ("установка", "/setup"),
    ("команды", "/help"),
    ("бонусы", "/daily"),
    ("игры", "/games"),
    ("ставки", "/bets"),
    ("свадьба", "/wedding"),
    ("антиспам", "/antispam"),
    ("чат-ссылка", "/chatlink"),
    ("чаты", "/chats"),
    ("таймер", "/timer"),
    ("таймеры", "/timers"),
    ("когда зашел", "/joined"),
    ("когда зашёл", "/joined"),
    ("репорт", "/report"),
    ("репорты", "/reports"),
    ("дежурный", "/duty"),
    ("наградить", "/award"),
    ("награды", "/awards"),
    ("снять награды", "/awarddel"),
    ("моё завещание", "/will_mine"),
    ("вступить в наследство", "/inherit"),
    ("восстановить создателя", "/restore_creator"),
    ("передать создателя", "/transfer_creator"),
    ("день рождения", "/birthday"),
    ("днюха", "/birthday"),
    ("сетка модеры", "/grid_mods"),
    ("сетка баны", "/grid_bans"),
    ("сетка кик", "/grid_kick"),
    ("разбан", "/unban"),
    ("размут", "/unmute"),
    ("бан", "/ban"),
    ("мут", "/mute"),
    ("кик молчунов", "/kicksilentusers"),
    ("кик неактив", "/kickinactive"),
    ("кик актив", "/kickactive"),
    ("кик новичков", "/kicknew"),
    ("кик по смс", "/kicklowmsg"),
    ("кик удалённых", "/kickbanned"),
    ("кто удалён", "/wholeft"),
    ("кик тихо", "/kicksilent"),
    ("кик", "/kick"),
    ("пург", "/purge"),
    ("варн", "/warn"),
    ("варны", "/warns"),
    ("правила", "/rules"),
    ("заметки", "/notes"),
    ("анкета", "/anketa"),
    ("рп", "/rp"),
    ("мой брак", "/spouse"),
    ("отношения", "/spouse"),
    ("женится", "/marry"),
    ("развод", "/divorce"),
    ("подарки", "/gifts"),
    ("подарить", "/gift"),
    ("голос", "/vote"),
    ("отн", "/rel"),
    ("развотн", "/unrel"),
    ("рулетка", "/roulette"),
    ("дуэль", "/duel"),
    ("мешок", "/bag"),
    ("продать", "/sell"),
    ("копилка", "/kopilka"),
    ("кубышка", "/kopilka"),
    ("мешочек", "/bag"),
    ("айди", "/id"),
    ("id", "/id"),
    ("фермаканал", "/farmchannel"),
    ("ферма", "/farm"),
    ("клан", "/clan"),
    ("биржа шоколада", "/stock"),
    ("биржа", "/crypto"),
    ("биткоин", "/crypto"),
    ("репутация", "/rep"),
    ("чек", "/check"),
    ("обналичить", "/cash"),
    ("розыгрыш", "/giveaway"),
    ("мои подарки", "/giftlog"),
    ("рп", "/rp"),
    ("закладки", "/bmlist"),
    ("варнлист", "/warnlist"),
    ("мои варны", "/mywarns"),
    ("банлист", "/banlist"),
    ("амнистия", "/amnesty"),
    ("крестики нолики", "/ttt"),
    ("крестики", "/ttt"),
    ("шашки стоп", "/checkers_stop"),
    ("шашки", "/checkers"),
    ("баланс", "/balance"),
    ("бонус", "/daily"),
    ("дома", "/shop"),
    ("премиум", "/premium"),
    ("меню", "/menu"),
    ("погода", "/weather"),
    ("время", "/time"),
    ("кубик", "/dice"),
    ("монетка", "/coin"),
    ("шар", "/8ball"),
    ("инфа", "/pct"),
    ("выбери", "/choose"),
    ("пинг", "/ping"),
    ("развод", "/divorce"),
    ("супруг", "/spouse"),
    ("стата", "/stats"),
    ("топ", "/top"),
    ("помощь", "/help"),
];

/// Убирает имя бота с начала текста. None — текст не начинается с имени.
fn strip_name(text: &str) -> Option<&str> {
    let n = BOT_NAME.chars().count();
    let head: String = text.chars().take(n).collect();
    if head.to_lowercase() != BOT_NAME {
        return None;
    }
    let rest = &text[head.len()..];
    if rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace() || ",:!?.".contains(c)) {
        Some(rest)
    } else {
        None
    }
}

/// Превращает текст в команду вида «/weather Москва». None — оставить текст как есть.
/// in_group: в группе работает только вызов по имени.
pub fn to_command(text: &str, in_group: bool) -> Option<String> {
    let t = text.trim();
    if t.starts_with('/') {
        return None;
    }
    // Префиксы «!» и «.» работают без имени бота: «!бан 10м», «.топ неделя».
    if let Some(after) = t.strip_prefix('!').or_else(|| t.strip_prefix('.')) {
        let after = after.trim();
        if after.chars().next().is_some_and(|c| c.is_alphabetic()) {
            return match_in(BANG_PHRASES, after)
                .or_else(|| match_phrase(after))
                .or_else(|| Some(format!("/{after}")));
        }
        return None;
    }
    // «+Модер 2 @user», «-смс 10»: префиксы «+» и «-» только для перечисленных фраз.
    if let Some(sign) = t.chars().next().filter(|c| *c == '+' || *c == '-') {
        let after = t[1..].trim();
        let lower = after.to_lowercase();
        for (s, word, cmd) in SIGNED_PHRASES {
            if *s == sign && (lower == *word || lower.starts_with(&format!("{word} "))) {
                let args: String = after.chars().skip(word.chars().count()).collect();
                let args = args.trim();
                return Some(if args.is_empty() {
                    cmd.to_string()
                } else {
                    format!("{cmd} {args}")
                });
            }
        }
        return None;
    }
    if let Some((_, cmd)) = KEYBOARD_BUTTONS.iter().find(|(label, _)| *label == t) {
        return Some(cmd.to_string());
    }

    let rest = match strip_name(t) {
        Some(r) => r.trim_start_matches(|c: char| c.is_whitespace() || ",:!?.".contains(c)),
        None if in_group => return None,
        None => t,
    };
    if rest.is_empty() {
        // Только имя бота — открываем меню.
        return Some("/menu".to_string());
    }

    match_phrase(rest)
}

/// Ищет в начале текста известную фразу и собирает команду с аргументами.
/// Фразы, которые срабатывают только с «!» (слова вроде «снять» без префикса не трогаем).
const BANG_PHRASES: &[(&str, &str)] = &[
    ("модеры", "/mods"),
    ("модер лог", "/modlog"),
    ("модер теги", "/modtags"),
    ("модер", "/modset"),
    ("повысить", "/modup"),
    ("понизить", "/moddown"),
    ("снять вышедших", "/modclearleft"),
    ("снять всех", "/modclear"),
    ("снимаю полномочия", "/modresign"),
    ("снять все варны", "/warnclearall"),
    ("снять варны", "/warnclear"),
    ("снять", "/modunset"),
    ("кто назначил", "/modassigned"),
    ("варны лимит", "/warnlimit"),
    ("варны период", "/warnperiod"),
    ("муты", "/mutes"),
    ("проверить мут", "/muticheck"),
    ("мут период", "/muteperiod"),
    ("бан период", "/ban"),
    ("причина", "/reason"),
    ("разрешить ссылку", "/allow"),
    ("удалить ссылку", "/unallow"),
    ("доступ команд", "/acl"),
    ("дк", "/acl"),
    ("мой доступ команд", "/myacl"),
    ("мдк", "/myacl"),
    ("сброс команд", "/acl_reset"),
    ("сброс дк", "/acl_reset"),
];

/// Фразы с префиксом «+» или «-»: (префикс, фраза, команда).
const SIGNED_PHRASES: &[(char, &str, &str)] = &[
    ('+', "модер", "/modset"),
    ('-', "смс", "/delmsg"),
    ('+', "дк", "/acl_on"),
    ('-', "дк", "/acl_off"),
    ('+', "лдк", "/exc_add"),
    ('-', "лдк", "/exc_del"),
    ('+', "сайты", "/blkadd"),
    ('-', "сайты", "/blkdel"),
    ('+', "чат ссылка по заявкам", "/joinlink"),
    ('-', "чат ссылка", "/unjoinlink"),
    ('+', "чаты", "/fchats_on"),
    ('-', "чаты", "/fchats_off"),
    ('+', "теги", "/ftags_on"),
    ('-', "теги", "/ftags_off"),
    ('+', "боты", "/fbots_on"),
    ('-', "боты", "/fbots_off"),
    ('+', "глмодер", "/glmod_add"),
    ('-', "глмодер", "/glmod_del"),
    ('+', "гладмин", "/gladmin_add"),
    ('-', "гладмин", "/gladmin_del"),
    ('+', "рп", "/rpadd"),
    ('+', "завещание", "/will_add"),
    ('-', "завещание", "/will_del"),
];

fn match_phrase(rest: &str) -> Option<String> {
    match_in(PHRASES, rest)
}

fn match_in(table: &[(&str, &str)], rest: &str) -> Option<String> {
    let rest_l = rest.to_lowercase();
    for (phrase, cmd) in table {
        if rest_l == *phrase || rest_l.starts_with(&format!("{phrase} ")) {
            let args: String = rest.chars().skip(phrase.chars().count()).collect();
            let args = args.trim();
            return Some(if args.is_empty() {
                cmd.to_string()
            } else {
                format!("{cmd} {args}")
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::to_command;

    #[test]
    fn bang_phrases_resolve_to_roster_commands() {
        assert_eq!(to_command("!модер лог", false).as_deref(), Some("/modlog"));
        assert_eq!(to_command(".модер лог", false).as_deref(), Some("/modlog"));
        assert_eq!(to_command("!снять всех", false).as_deref(), Some("/modclear"));
        assert_eq!(
            to_command("!снять вышедших", false).as_deref(),
            Some("/modclearleft")
        );
        assert_eq!(
            to_command("!снимаю полномочия", false).as_deref(),
            Some("/modresign")
        );
        assert_eq!(
            to_command("!кто назначил 42", false).as_deref(),
            Some("/modassigned 42")
        );
    }

    #[test]
    fn bang_phrases_resolve_to_punishment_commands() {
        assert_eq!(
            to_command("!снять варны 2 42", false).as_deref(),
            Some("/warnclear 2 42")
        );
        assert_eq!(
            to_command("!снять все варны 42", false).as_deref(),
            Some("/warnclearall 42")
        );
        assert_eq!(
            to_command("!варны лимит 5", false).as_deref(),
            Some("/warnlimit 5")
        );
        assert_eq!(
            to_command("!варны период 7д", false).as_deref(),
            Some("/warnperiod 7д")
        );
        assert_eq!(to_command("!муты", false).as_deref(), Some("/mutes"));
        assert_eq!(
            to_command("!проверить мут 42", false).as_deref(),
            Some("/muticheck 42")
        );
        assert_eq!(
            to_command("!мут период 2ч", false).as_deref(),
            Some("/muteperiod 2ч")
        );
        assert_eq!(
            to_command("!бан период 2д 42", false).as_deref(),
            Some("/ban 2д 42")
        );
        assert_eq!(
            to_command("!причина 42", false).as_deref(),
            Some("/reason 42")
        );
        assert_eq!(
            to_command("!модер теги +", false).as_deref(),
            Some("/modtags +")
        );
    }

    #[test]
    fn phrases_resolve_to_cleanup_commands() {
        assert_eq!(
            to_command("кик молчунов 30д", false).as_deref(),
            Some("/kicksilentusers 30д")
        );
        assert_eq!(
            to_command("!кик неактив 14д", false).as_deref(),
            Some("/kickinactive 14д")
        );
        assert_eq!(
            to_command("кик актив 7д", false).as_deref(),
            Some("/kickactive 7д")
        );
        assert_eq!(
            to_command("кик новичков 3д", false).as_deref(),
            Some("/kicknew 3д")
        );
        assert_eq!(
            to_command("!кик по смс 5 7д", false).as_deref(),
            Some("/kicklowmsg 5 7д")
        );
        assert_eq!(
            to_command("кик удалённых", false).as_deref(),
            Some("/kickbanned")
        );
        assert_eq!(to_command("кто удалён", false).as_deref(), Some("/wholeft"));
        assert_eq!(to_command("кик 42", false).as_deref(), Some("/kick 42"));
        assert_eq!(
            to_command("кик тихо 42", false).as_deref(),
            Some("/kicksilent 42")
        );
    }

    #[test]
    fn longer_phrases_win_over_shorter_ones() {
        assert_eq!(to_command("!снять 42", false).as_deref(), Some("/modunset 42"));
        assert_eq!(
            to_command("!модер 2 42", false).as_deref(),
            Some("/modset 2 42")
        );
        assert_eq!(to_command("!модеры", false).as_deref(), Some("/mods"));
        assert_eq!(to_command("!дк погода 2", false).as_deref(), Some("/acl погода 2"));
        assert_eq!(
            to_command("!снять все варны 42", false).as_deref(),
            Some("/warnclearall 42")
        );
        assert_eq!(
            to_command("!модер теги +", false).as_deref(),
            Some("/modtags +")
        );
    }

    #[test]
    fn signed_and_bang_phrases_resolve_to_chat_settings() {
        assert_eq!(
            to_command("+Сайты example.com", false).as_deref(),
            Some("/blkadd example.com")
        );
        assert_eq!(
            to_command("-Сайты example.com", false).as_deref(),
            Some("/blkdel example.com")
        );
        assert_eq!(
            to_command("+Чат ссылка по заявкам", false).as_deref(),
            Some("/joinlink")
        );
        assert_eq!(
            to_command("-Чат ссылка", false).as_deref(),
            Some("/unjoinlink")
        );
        assert_eq!(
            to_command("!Разрешить ссылку https://example.com/page", false).as_deref(),
            Some("/allow https://example.com/page")
        );
        assert_eq!(to_command("чат-ссылка", false).as_deref(), Some("/chatlink"));
        assert_eq!(to_command("+Чаты", false).as_deref(), Some("/fchats_on"));
        assert_eq!(to_command("-Чаты", false).as_deref(), Some("/fchats_off"));
        assert_eq!(to_command("+Теги", false).as_deref(), Some("/ftags_on"));
        assert_eq!(to_command("-Теги", false).as_deref(), Some("/ftags_off"));
        assert_eq!(to_command("+Боты", false).as_deref(), Some("/fbots_on"));
        assert_eq!(to_command("-Боты", false).as_deref(), Some("/fbots_off"));
        assert_eq!(
            to_command("+Модер 2 42", false).as_deref(),
            Some("/modset 2 42")
        );
        assert_eq!(to_command("-Смс 10", false).as_deref(), Some("/delmsg 10"));
    }

    #[test]
    fn phrases_resolve_to_chat_grid_commands() {
        assert_eq!(to_command("чаты", false).as_deref(), Some("/chats"));
        assert_eq!(
            to_command("+Глмодер 42", false).as_deref(),
            Some("/glmod_add 42")
        );
        assert_eq!(
            to_command("-Глмодер 42", false).as_deref(),
            Some("/glmod_del 42")
        );
        assert_eq!(
            to_command("+Гладмин 42", false).as_deref(),
            Some("/gladmin_add 42")
        );
        assert_eq!(
            to_command("-Гладмин 42", false).as_deref(),
            Some("/gladmin_del 42")
        );
        assert_eq!(
            to_command("сетка модеры", false).as_deref(),
            Some("/grid_mods")
        );
        assert_eq!(
            to_command("сетка баны", false).as_deref(),
            Some("/grid_bans")
        );
        assert_eq!(
            to_command("сетка кик 42", false).as_deref(),
            Some("/grid_kick 42")
        );
        assert_eq!(
            to_command("+Модер 2 42", false).as_deref(),
            Some("/modset 2 42")
        );
        assert_eq!(to_command("-Смс 10", false).as_deref(), Some("/delmsg 10"));
    }

    #[test]
    fn phrases_resolve_to_utils_commands() {
        assert_eq!(
            to_command("таймер 10м созвон", false).as_deref(),
            Some("/timer 10м созвон")
        );
        assert_eq!(to_command("таймеры", false).as_deref(), Some("/timers"));
        assert_eq!(
            to_command("когда зашел 42", false).as_deref(),
            Some("/joined 42")
        );
        assert_eq!(
            to_command("репорт спам", false).as_deref(),
            Some("/report спам")
        );
        assert_eq!(to_command("репорты", false).as_deref(), Some("/reports"));
        assert_eq!(to_command("дежурный", false).as_deref(), Some("/duty"));
    }

    #[test]
    fn phrases_resolve_to_awards_and_custom_rp() {
        assert_eq!(
            to_command("наградить 42 медаль", false).as_deref(),
            Some("/award 42 медаль")
        );
        assert_eq!(to_command("награды", false).as_deref(), Some("/awards"));
        assert_eq!(
            to_command("снять награды 42", false).as_deref(),
            Some("/awarddel 42")
        );
        assert_eq!(
            to_command("+рп обнять %user% обнимает %target%", false).as_deref(),
            Some("/rpadd обнять %user% обнимает %target%")
        );
    }

    #[test]
    fn phrases_resolve_to_creator_commands() {
        assert_eq!(
            to_command("+Завещание 42", false).as_deref(),
            Some("/will_add 42")
        );
        assert_eq!(to_command("-Завещание", false).as_deref(), Some("/will_del"));
        assert_eq!(
            to_command("моё завещание", false).as_deref(),
            Some("/will_mine")
        );
        assert_eq!(
            to_command("вступить в наследство 42", false).as_deref(),
            Some("/inherit 42")
        );
        assert_eq!(
            to_command("восстановить создателя", false).as_deref(),
            Some("/restore_creator")
        );
        assert_eq!(
            to_command("передать создателя 42", false).as_deref(),
            Some("/transfer_creator 42")
        );
    }

    #[test]
    fn phrases_resolve_to_birthday_commands() {
        assert_eq!(
            to_command("день рождения 31.12", false).as_deref(),
            Some("/birthday 31.12")
        );
        assert_eq!(to_command("днюха", false).as_deref(), Some("/birthday"));
    }
}
