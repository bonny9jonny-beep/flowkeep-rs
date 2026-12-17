pub mod business;
pub mod private;

use anyhow::Result;

use crate::{
    antispam, checkers, economy, group, menu, stats,
    telegram::{TgClient, Update},
    ttt, AppState,
};

pub async fn dispatch(tg: &TgClient, state: &AppState, upd: Update) -> Result<()> {
    let is_business = upd.business_connection.is_some()
        || upd.business_message.is_some()
        || upd.edited_business_message.is_some()
        || upd.deleted_business_messages.is_some();
    // Бизнес-обновления берёт бизнес-бот, остальные — обычный. Чужое пропускаем.
    if is_business && !state.role.business() {
        return Ok(());
    }
    if !is_business && !state.role.chat() {
        // Бизнес-бот в личке: объясняем, что он умеет и как подключить.
        if let Some(msg) = upd.message {
            if msg.chat.kind == "private" {
                return business::send_help(tg, msg.chat.id).await;
            }
        }
        return Ok(());
    }
    if let Some(q) = upd.pre_checkout_query {
        return economy::handle_pre_checkout(tg, q).await;
    }
    if let Some(cq) = upd.callback_query {
        let data = cq.data.as_deref().unwrap_or("");
        if data.starts_with("ttt:") {
            return ttt::handle_callback(tg, &state.ttt, cq).await;
        }
        if data.starts_with("as:") {
            return antispam::handle_callback(tg, state, cq).await;
        }
        if data.starts_with("mn:") {
            return menu::handle_callback(tg, state, cq).await;
        }
        if data.starts_with("wd:") {
            return economy::handle_wedding_callback(tg, state, cq).await;
        }
        if data.starts_with("rel:") {
            return crate::relations::handle_callback(tg, state, cq).await;
        }
        if data.starts_with("vt:") {
            return crate::votes::handle_callback(tg, state, cq).await;
        }
        if data.starts_with("ch:") || data.starts_with("tp:") || data.starts_with("cp:") {
            return group::handle_callback(tg, &state.group, cq).await;
        }
        return checkers::handle_callback(tg, &state.db, cq).await;
    }
    if let Some(conn) = upd.business_connection {
        return business::handle_connection(state, conn).await;
    }
    if let Some(cm) = upd.chat_member {
        crate::content::on_join(tg, state, &cm).await?;
        return crate::warns::track_member(state, cm).await;
    }
    if let Some(del) = upd.deleted_business_messages {
        return business::handle_deleted(tg, state, del).await;
    }
    if let Some(msg) = upd.business_message {
        return business::handle_message(tg, state, msg).await;
    }
    if let Some(msg) = upd.edited_business_message {
        return business::handle_edited(state, msg).await;
    }
    if let Some(msg) = upd.message {
        if msg.successful_payment.is_some() {
            return economy::handle_successful_payment(tg, state, msg).await;
        }
        if msg.chat.kind == "private" {
            return private::handle(tg, state, msg).await;
        }
        if msg.chat.kind == "group" || msg.chat.kind == "supergroup" {
            // Сначала антиспам: нарушившее сообщение удаляется и дальше не обрабатывается.
            if antispam::check(tg, state, &msg).await? {
                return Ok(());
            }
            // Считаем сообщение в статистику. Ошибка учёта не должна ломать обработку.
            if let Some(from) = msg.from.as_ref() {
                if !from.is_bot {
                    let name = from.first_name.as_deref().unwrap_or("");
                    let _ = stats::record(&state.db, msg.chat.id, from.id, name, msg.date).await;
                }
            }
            return group::handle_message(tg, state, msg).await;
        }
    }
    Ok(())
}
