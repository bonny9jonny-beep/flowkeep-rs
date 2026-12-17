//! Развлечения и справка: время в городах России, погода, кубик, монетка.
//! Команды работают и в личке, и в группах.

use std::time::{SystemTime, UNIX_EPOCH};

use chrono::Utc;
use chrono_tz::{Tz, TZ_VARIANTS};
use rand::{seq::SliceRandom, Rng};
use serde::Deserialize;

/// Города России с фиксированным смещением от UTC.
/// С 2014 года в России нет перехода на летнее время, поэтому смещения постоянные.
/// (ключ для поиска в нижнем регистре, название, смещение в часах)
const CITIES: &[(&str, &str, i64)] = &[
    ("москва", "Москва", 3),
    ("калининград", "Калининград", 2),
    ("самара", "Самара", 4),
    ("екатеринбург", "Екатеринбург", 5),
    ("омск", "Омск", 6),
    ("новосибирск", "Новосибирск", 7),
    ("красноярск", "Красноярск", 7),
    ("иркутск", "Иркутск", 8),
    ("якутск", "Якутск", 9),
    ("владивосток", "Владивосток", 10),
    ("магадан", "Магадан", 11),
    ("камчатка", "Петропавловск-Камчатский", 12),
];

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Дата по числу дней от 1970-01-01 (алгоритм Говарда Хиннанта).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Локальное время «ДД.ММ.ГГГГ ЧЧ:ММ:СС» для смещения offset_h часов от UTC.
fn format_local(offset_h: i64, now: i64) -> String {
    let local = now + offset_h * 3600;
    let days = local.div_euclid(86_400);
    let secs = local.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{d:02}.{m:02}.{y} {:02}:{:02}:{:02}",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

/// /time — без аргумента: Москва и все города. С аргументом: один город.
pub fn time_reply(arg: &str) -> String {
    let now = now_secs();
    let q = arg.trim().to_lowercase();

    if q.is_empty() {
        let mut out = String::from("🕰 Время в России\n");
        for (_, name, off) in CITIES {
            out.push_str(&format!("{name}: {}\n", format_local(*off, now)));
        }
        return out.trim_end().to_string();
    }

    let q = if q == "мск" { "москва".to_string() } else { q };
    let found = CITIES.iter().find(|(key, name, _)| {
        key.contains(q.as_str()) || name.to_lowercase().contains(q.as_str())
    });
    match found {
        Some((_, name, off)) => format!("🕰 {name}: {}", format_local(*off, now)),
        None => match find_zone(&q) {
            Some(tz) => format!("🕰 {}: {}", tz.name(), zone_time(tz)),
            None => "Не знаю такого города или страны. Например: Берлин, Токио, Нью-Йорк, Сидней, Europe/Paris".to_string(),
        },
    }
}

/// Названия стран и городов по-русски (и популярные английские) → часовая зона IANA.
const ALIASES: &[(&str, &str)] = &[
    ("utc", "UTC"),
    ("сша", "America/New_York"),
    ("нью-йорк", "America/New_York"),
    ("вашингтон", "America/New_York"),
    ("лос-анджелес", "America/Los_Angeles"),
    ("канада", "America/Toronto"),
    ("торонто", "America/Toronto"),
    ("мексика", "America/Mexico_City"),
    ("бразилия", "America/Sao_Paulo"),
    ("сан-паулу", "America/Sao_Paulo"),
    ("аргентина", "America/Argentina/Buenos_Aires"),
    ("англия", "Europe/London"),
    ("лондон", "Europe/London"),
    ("великобритания", "Europe/London"),
    ("франция", "Europe/Paris"),
    ("париж", "Europe/Paris"),
    ("германия", "Europe/Berlin"),
    ("берлин", "Europe/Berlin"),
    ("италия", "Europe/Rome"),
    ("рим", "Europe/Rome"),
    ("испания", "Europe/Madrid"),
    ("мадрид", "Europe/Madrid"),
    ("португалия", "Europe/Lisbon"),
    ("нидерланды", "Europe/Amsterdam"),
    ("польша", "Europe/Warsaw"),
    ("варшава", "Europe/Warsaw"),
    ("греция", "Europe/Athens"),
    ("афины", "Europe/Athens"),
    ("турция", "Europe/Istanbul"),
    ("стамбул", "Europe/Istanbul"),
    ("украина", "Europe/Kyiv"),
    ("киев", "Europe/Kyiv"),
    ("беларусь", "Europe/Minsk"),
    ("минск", "Europe/Minsk"),
    ("грузия", "Asia/Tbilisi"),
    ("тбилиси", "Asia/Tbilisi"),
    ("армения", "Asia/Yerevan"),
    ("ереван", "Asia/Yerevan"),
    ("азербайджан", "Asia/Baku"),
    ("баку", "Asia/Baku"),
    ("казахстан", "Asia/Almaty"),
    ("астана", "Asia/Almaty"),
    ("узбекистан", "Asia/Tashkent"),
    ("ташкент", "Asia/Tashkent"),
    ("кыргызстан", "Asia/Bishkek"),
    ("бишкек", "Asia/Bishkek"),
    ("египет", "Africa/Cairo"),
    ("каир", "Africa/Cairo"),
    ("юар", "Africa/Johannesburg"),
    ("йоханнесбург", "Africa/Johannesburg"),
    ("нигерия", "Africa/Lagos"),
    ("оаэ", "Asia/Dubai"),
    ("дубай", "Asia/Dubai"),
    ("израиль", "Asia/Jerusalem"),
    ("иерусалим", "Asia/Jerusalem"),
    ("иран", "Asia/Tehran"),
    ("индия", "Asia/Kolkata"),
    ("дели", "Asia/Kolkata"),
    ("таиланд", "Asia/Bangkok"),
    ("бангкок", "Asia/Bangkok"),
    ("вьетнам", "Asia/Ho_Chi_Minh"),
    ("сингапур", "Asia/Singapore"),
    ("индонезия", "Asia/Jakarta"),
    ("джакарта", "Asia/Jakarta"),
    ("китай", "Asia/Shanghai"),
    ("пекин", "Asia/Shanghai"),
    ("шанхай", "Asia/Shanghai"),
    ("япония", "Asia/Tokyo"),
    ("токио", "Asia/Tokyo"),
    ("корея", "Asia/Seoul"),
    ("сеул", "Asia/Seoul"),
    ("монголия", "Asia/Ulaanbaatar"),
    ("австралия", "Australia/Sydney"),
    ("сидней", "Australia/Sydney"),
    ("мельбурн", "Australia/Melbourne"),
    ("новая зеландия", "Pacific/Auckland"),
    ("окленд", "Pacific/Auckland"),
];

/// Часовая зона по названию: сначала по таблице, затем по базе IANA
/// (например «Berlin», «New York», «Europe/Paris»).
fn find_zone(query: &str) -> Option<Tz> {
    let q = query.trim().to_lowercase();
    if let Some((_, zone)) = ALIASES.iter().find(|(key, _)| *key == q) {
        return zone.parse().ok();
    }
    let needle = q.replace(' ', "_");
    if let Ok(tz) = needle.parse::<Tz>() {
        return Some(tz);
    }
    let city_of = |name: &str| name.rsplit('/').next().unwrap_or("").to_lowercase();
    TZ_VARIANTS
        .iter()
        .find(|tz| city_of(tz.name()) == needle)
        .or_else(|| TZ_VARIANTS.iter().find(|tz| city_of(tz.name()).contains(&needle)))
        .copied()
}

fn zone_time(tz: Tz) -> String {
    Utc::now().with_timezone(&tz).format("%d.%m.%Y %H:%M:%S").to_string()
}

#[derive(Deserialize)]
struct GeoResponse {
    results: Option<Vec<GeoPlace>>,
}

#[derive(Deserialize)]
struct GeoPlace {
    name: String,
    latitude: f64,
    longitude: f64,
    #[serde(default)]
    country: Option<String>,
}

#[derive(Deserialize)]
struct ForecastResponse {
    current: Current,
}

#[derive(Deserialize)]
struct Current {
    temperature_2m: f64,
    apparent_temperature: f64,
    weather_code: i64,
    wind_speed_10m: f64,
}

/// Код погоды WMO в текст.
fn wmo_text(code: i64) -> &'static str {
    match code {
        0 => "ясно ☀️",
        1 | 2 => "переменная облачность ⛅",
        3 => "пасмурно ☁️",
        45 | 48 => "туман 🌫",
        51..=57 => "морось 🌦",
        61..=67 | 80..=82 => "дождь 🌧",
        71..=77 | 85 | 86 => "снег ❄️",
        95..=99 => "гроза ⛈",
        _ => "без описания",
    }
}

/// /weather <город>: геокодинг и текущая погода через Open-Meteo (без ключа API).
pub async fn weather_reply(http: &reqwest::Client, city: &str) -> anyhow::Result<String> {
    let city = city.trim();
    if city.is_empty() {
        return Ok("Напишите город после команды, например: /weather Москва".to_string());
    }

    let geo: GeoResponse = http
        .get("https://geocoding-api.open-meteo.com/v1/search")
        .query(&[("name", city), ("count", "1"), ("language", "ru"), ("format", "json")])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let place = match geo.results.unwrap_or_default().into_iter().next() {
        Some(p) => p,
        None => return Ok(format!("Не знаю такого города: «{city}». Проверьте название.")),
    };

    let lat = place.latitude.to_string();
    let lon = place.longitude.to_string();
    let forecast: ForecastResponse = http
        .get("https://api.open-meteo.com/v1/forecast")
        .query(&[
            ("latitude", lat.as_str()),
            ("longitude", lon.as_str()),
            (
                "current",
                "temperature_2m,apparent_temperature,weather_code,wind_speed_10m",
            ),
            ("timezone", "auto"),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let c = forecast.current;
    let title = match place.country {
        Some(country) => format!("{}, {country}", place.name),
        None => place.name.clone(),
    };
    Ok(format!(
        "🌤 {title}\n{:.0}°C, ощущается как {:.0}°C\n{}\nВетер: {:.1} м/с",
        c.temperature_2m,
        c.apparent_temperature,
        wmo_text(c.weather_code),
        c.wind_speed_10m
    ))
}

pub fn dice_reply() -> String {
    let n = rand::thread_rng().gen_range(1..=6);
    format!("🎲 Выпало: {n}")
}

pub fn coin_reply() -> String {
    if rand::thread_rng().gen_bool(0.5) {
        "🪙 Орёл".to_string()
    } else {
        "🪙 Решка".to_string()
    }
}

const BALL_ANSWERS: &[&str] = &[
    "Бесспорно ✅",
    "Скорее да 👍",
    "Знаки говорят «да» ✨",
    "Не сейчас 🤔",
    "Сомневаюсь ❌",
    "Ни в коем случае ⛔",
    "Спроси позже ⏳",
    "Определённо да 🔥",
];

pub fn ball_reply(question: &str) -> String {
    if question.trim().is_empty() {
        return "Задайте вопрос после команды, например: /8ball Будет ли лето?".to_string();
    }
    let i = rand::thread_rng().gen_range(0..BALL_ANSWERS.len());
    format!("🎱 {}", BALL_ANSWERS[i])
}

pub fn rate_reply(what: &str) -> String {
    let what = what.trim();
    if what.is_empty() {
        return "Что оценить? Например: /rate кофе".to_string();
    }
    let percent = rand::thread_rng().gen_range(0..=100);
    format!("📊 {what}: {percent}%")
}

pub fn love_reply(args: &str) -> String {
    let names: Vec<&str> = args.split_whitespace().collect();
    if names.len() < 2 {
        return "Нужны два имени, например: /love Ваня Маша".to_string();
    }
    let percent = rand::thread_rng().gen_range(0..=100);
    format!("💘 {} + {} = {percent}%", names[0], names[1])
}

/// Общий обработчик развлекательных команд. None — команда не из этого набора.
pub async fn fun_command(http: &reqwest::Client, command: &str, args: &str) -> Option<String> {
    Some(match command {
        "/time" => time_reply(args),
        "/weather" => match weather_reply(http, args).await {
            Ok(text) => text,
            Err(e) => format!("Не удалось получить погоду: {e}"),
        },
        "/dice" => dice_reply(),
        "/8ball" => ball_reply(args),
        "/pct" => pct_reply(args),
        "/choose" => choose_reply(args),
        "/ping" => "Понг 🏓".to_string(),
        "/rate" => rate_reply(args),
        "/love" => love_reply(args),
        "/coin" => coin_reply(),
        _ => return None,
    })
}

/// «инфа кто прав» — случайная вероятность в процентах.
fn pct_reply(args: &str) -> String {
    let p = rand::thread_rng().gen_range(0..=100);
    let subject = args.trim();
    if subject.is_empty() {
        format!("Инфа: {p}%")
    } else {
        format!("{subject} — инфа {p}%")
    }
}

/// «выбери кофе или чай или сок» — выбирает один вариант. Разделители: «или» и запятая.
fn choose_reply(args: &str) -> String {
    let options: Vec<&str> = args
        .split(',')
        .flat_map(|part| part.split(" или "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    match options.choose(&mut rand::thread_rng()) {
        Some(pick) if options.len() >= 2 => format!("Выбираю: {pick}"),
        _ => "Перечислите варианты, например: выбери кофе или чай или сок".to_string(),
    }
}
