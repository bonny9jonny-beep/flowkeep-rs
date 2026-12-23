//! Единый визуальный стиль карточек бота: заголовок, разделители, строки статистики.

/// Заголовок карточки с эмодзи.
pub fn card_title(emoji: &str, title: &str) -> String {
    format!("{emoji} <b>{title}</b>")
}

/// Разделитель карточки.
pub fn divider() -> &'static str {
    "\n<i>──────── • • • ────────</i>\n"
}

/// Строка статистики: метка и значение.
pub fn stat_row(label: &str, value: &str) -> String {
    format!("• <b>{label}:</b> {value}\n")
}

/// Подвал карточки с подсказкой.
pub fn card_footer(hint: &str) -> String {
    format!("\n<i>{hint}</i>")
}
