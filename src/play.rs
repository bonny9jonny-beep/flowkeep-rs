//! Мини-игры для групп и лички, без денег:
//! /rps камень|ножницы|бумага — против бота;
//! /guess старт, /guess число — угадай число от 1 до 100 (отдельно в каждом чате);
//! /hang старт, /hang буква, /hang слово, /hang стоп — виселица (отдельно в каждом чате).

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, OnceLock},
};

use rand::{seq::SliceRandom, Rng};

const WORDS: &[&str] = &[
    "программа", "телефон", "клавиатура", "компьютер", "библиотека", "мороженое",
    "зонтик", "вокзал", "дорога", "облако", "шоколад", "пингвин", "гитара",
    "океан", "карандаш", "фонарь", "космос", "учебник", "самолёт", "котлета",
];
const MAX_MISSES: u32 = 6;

struct GuessGame {
    target: u32,
    tries: u32,
}

struct HangGame {
    word: Vec<char>,
    guessed: Vec<char>,
    misses: u32,
}

fn guess_store() -> MutexGuard<'static, HashMap<i64, GuessGame>> {
    static STORE: OnceLock<Mutex<HashMap<i64, GuessGame>>> = OnceLock::new();
    STORE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn hang_store() -> MutexGuard<'static, HashMap<i64, HangGame>> {
    static STORE: OnceLock<Mutex<HashMap<i64, HangGame>>> = OnceLock::new();
    STORE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Точка входа: возвращает текст ответа, если команда из этого модуля.
pub fn command(chat_id: i64, command: &str, args: &str) -> Option<String> {
    Some(match command {
        "/rps" => rps(args),
        "/guess" => guess(chat_id, args),
        "/hang" => hangman(chat_id, args),
        _ => return None,
    })
}

fn rps(args: &str) -> String {
    const NAMES: [&str; 3] = ["камень", "ножницы", "бумага"];
    let me = match args.trim().to_lowercase().as_str() {
        "камень" | "к" => 0,
        "ножницы" | "н" => 1,
        "бумага" | "б" => 2,
        _ => return "Формат: /rps камень | ножницы | бумага".to_string(),
    };
    let bot = rand::thread_rng().gen_range(0..3);
    // Камень бьёт ножницы, ножницы бьют бумагу, бумага бьёт камень.
    let verdict = if me == bot {
        "Ничья"
    } else if matches!((me, bot), (0, 1) | (1, 2) | (2, 0)) {
        "Вы выиграли"
    } else {
        "Бот выиграл"
    };
    format!("Вы: {}\nБот: {}\n{verdict}", NAMES[me], NAMES[bot])
}

fn guess(chat_id: i64, args: &str) -> String {
    let arg = args.trim();
    let mut games = guess_store();

    if arg.is_empty() || arg == "старт" {
        if arg.is_empty() && games.contains_key(&chat_id) {
            return "Игра уже идёт. Пишите /guess число от 1 до 100.".to_string();
        }
        let target = rand::thread_rng().gen_range(1..=100);
        games.insert(chat_id, GuessGame { target, tries: 0 });
        return "Я загадал число от 1 до 100. Пишите /guess число.".to_string();
    }

    let Some(game) = games.get_mut(&chat_id) else {
        return "Сначала начните игру: /guess старт".to_string();
    };
    let Ok(n) = arg.parse::<u32>() else {
        return "Нужно число от 1 до 100.".to_string();
    };
    if !(1..=100).contains(&n) {
        return "Нужно число от 1 до 100.".to_string();
    }
    game.tries += 1;
    if n == game.target {
        let tries = game.tries;
        games.remove(&chat_id);
        return format!("Угадали! Это {n}, попыток: {tries}.");
    }
    let hint = if n < game.target { "Больше" } else { "Меньше" };
    format!("{hint}. Попыток: {}.", game.tries)
}

fn mask(game: &HangGame) -> String {
    game.word
        .iter()
        .map(|c| if game.guessed.contains(c) { c.to_string() } else { "_".to_string() })
        .collect::<Vec<_>>()
        .join(" ")
}

fn hangman(chat_id: i64, args: &str) -> String {
    let arg = args.trim().to_lowercase();
    let mut games = hang_store();

    if arg.is_empty() || arg == "старт" {
        if let Some(game) = games.get(&chat_id) {
            return format!(
                "Игра уже идёт: {}\nОшибок: {} из {}. Пишите /hang буква.",
                mask(game),
                game.misses,
                MAX_MISSES
            );
        }
        let word: Vec<char> = WORDS
            .choose(&mut rand::thread_rng())
            .unwrap_or(&"программа")
            .chars()
            .collect();
        let game = HangGame {
            word,
            guessed: Vec::new(),
            misses: 0,
        };
        let text = format!(
            "Виселица: {}\nПишите /hang буква или сразу слово целиком.",
            mask(&game)
        );
        games.insert(chat_id, game);
        return text;
    }

    if arg == "стоп" {
        return match games.remove(&chat_id) {
            Some(g) => format!("Игра остановлена. Слово было: {}", g.word.iter().collect::<String>()),
            None => "Игры нет. Начните: /hang старт".to_string(),
        };
    }

    let Some(game) = games.get_mut(&chat_id) else {
        return "Сначала начните игру: /hang старт".to_string();
    };
    let word: String = game.word.iter().collect();

    // Целое слово: угадал сразу — победа.
    if arg.chars().count() > 1 {
        if arg == word {
            let out = format!("Победа! Слово: {word}");
            games.remove(&chat_id);
            return out;
        }
        game.misses += 1;
    } else if let Some(c) = arg.chars().next() {
        if game.guessed.contains(&c) {
            return format!("Буква «{c}» уже была. {}", mask(game));
        }
        game.guessed.push(c);
        if !game.word.contains(&c) {
            game.misses += 1;
        }
    }

    if game.word.iter().all(|c| game.guessed.contains(c)) {
        games.remove(&chat_id);
        return format!("Победа! Слово: {word}");
    }
    if game.misses >= MAX_MISSES {
        games.remove(&chat_id);
        return format!("Проигрыш. Слово было: {word}");
    }
    format!(
        "{}\nОшибок: {} из {}. Буквы: {}",
        mask(game),
        game.misses,
        MAX_MISSES,
        game.guessed.iter().collect::<String>()
    )
}
