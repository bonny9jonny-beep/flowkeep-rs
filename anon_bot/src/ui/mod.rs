use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup};

pub fn dialog_keyboard(peer_public_id: &str) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![vec![
        InlineKeyboardButton::callback("Сохранить", format!("save_request:{peer_public_id}")),
        InlineKeyboardButton::callback("Заблокировать", format!("block_user:{peer_public_id}")),
    ]])
}

pub fn save_request_keyboard(peer_public_id: &str) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![vec![
        InlineKeyboardButton::callback("Принять", format!("save_accept:{peer_public_id}")),
        InlineKeyboardButton::callback("Отклонить", format!("save_decline:{peer_public_id}")),
    ]])
}

pub fn group_preview_keyboard(public_id: &str) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![
        vec![InlineKeyboardButton::callback(
            "Отправить в группу",
            format!("group_confirm:{public_id}"),
        )],
        vec![InlineKeyboardButton::callback(
            "Отмена",
            format!("group_cancel:{public_id}"),
        )],
    ])
}

pub fn group_post_keyboard(public_id: &str) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![
        vec![InlineKeyboardButton::callback(
            "Ответить в ЛС через бота",
            format!("group_reply:{public_id}"),
        )],
        vec![
            InlineKeyboardButton::callback("Сохранить автора", format!("group_save:{public_id}")),
            InlineKeyboardButton::callback("Репорт", format!("group_report:{public_id}")),
        ],
    ])
}

pub fn dm_keyboard(token: &str) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![
        vec![InlineKeyboardButton::callback(
            "Ответить",
            format!("dm_accept:{token}"),
        )],
        vec![
            InlineKeyboardButton::callback("Сохранить", format!("dm_save:{token}")),
            InlineKeyboardButton::callback("Заблокировать", format!("dm_block:{token}")),
        ],
        vec![InlineKeyboardButton::callback(
            "Репорт",
            format!("dm_report:{token}"),
        )],
    ])
}

pub fn dm_request_keyboard(token: &str) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
        "Принять анонимный диалог",
        format!("dm_accept:{token}"),
    )]])
}
