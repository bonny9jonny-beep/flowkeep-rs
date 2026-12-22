//! Минимальный клиент Telegram Bot API поверх reqwest.
#![allow(dead_code)]

use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use reqwest::Client;
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use zeroize::Zeroizing;

const API_BASE: &str = "https://api.telegram.org/bot";
const TG_TEXT_LIMIT: usize = 4096;

pub struct TgClient {
    http: Client,
    token: Zeroizing<String>,
}

#[derive(Deserialize)]
struct ApiResponse<T> {
    ok: bool,
    result: Option<T>,
    description: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Update {
    pub update_id: i64,
    #[serde(default)]
    pub message: Option<Message>,
    #[serde(default)]
    pub edited_business_message: Option<Message>,
    #[serde(default)]
    pub business_message: Option<Message>,
    #[serde(default)]
    pub business_connection: Option<BusinessConnection>,
    #[serde(default)]
    pub callback_query: Option<CallbackQuery>,
    #[serde(default)]
    pub pre_checkout_query: Option<PreCheckoutQuery>,
    #[serde(default)]
    pub deleted_business_messages: Option<DeletedBusinessMessages>,
    #[serde(default)]
    pub chat_member: Option<ChatMemberUpdated>,
}

/// Изменение статуса участника группы (бан, кик, выход, назначение админом).
#[derive(Deserialize, Clone, Debug)]
pub struct ChatMemberUpdated {
    pub chat: Chat,
    pub new_chat_member: ChatMember,
    #[serde(default)]
    pub old_chat_member: Option<ChatMember>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct ChatMember {
    pub user: User,
    pub status: String,
}

/// Удалённые сообщения бизнес-чата: Telegram присылает только номера, без содержимого.
#[derive(Deserialize, Clone, Debug)]
pub struct DeletedBusinessMessages {
    pub business_connection_id: String,
    pub chat: Chat,
    pub message_ids: Vec<i32>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct PreCheckoutQuery {
    pub id: String,
    pub from: User,
    pub currency: String,
    pub total_amount: i64,
    pub invoice_payload: String,
}

#[derive(Deserialize, Clone, Debug)]
pub struct SuccessfulPayment {
    pub currency: String,
    pub total_amount: i64,
    pub invoice_payload: String,
    pub telegram_payment_charge_id: String,
}

#[derive(Deserialize, Clone, Debug)]
pub struct User {
    pub id: i64,
    #[serde(default)]
    pub is_bot: bool,
    #[serde(default)]
    pub first_name: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Chat {
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Message {
    pub message_id: i32,
    pub date: i64,
    pub chat: Chat,
    #[serde(default)]
    pub from: Option<User>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub business_connection_id: Option<String>,
    #[serde(default)]
    pub reply_to_message: Option<Box<Message>>,
    #[serde(default)]
    pub photo: Option<Value>,
    #[serde(default)]
    pub successful_payment: Option<SuccessfulPayment>,
    #[serde(default)]
    pub caption: Option<String>,
    #[serde(default)]
    pub entities: Vec<MessageEntity>,
    #[serde(default)]
    pub caption_entities: Vec<MessageEntity>,
    #[serde(default)]
    pub forward_origin: Option<Value>,
    #[serde(default)]
    pub sticker: Option<Value>,
    #[serde(default)]
    pub voice: Option<Value>,
    #[serde(default)]
    pub dice: Option<DiceInfo>,
    #[serde(default)]
    pub animation: Option<FileRef>,
    #[serde(default)]
    pub video: Option<FileRef>,
    #[serde(default)]
    pub video_note: Option<FileRef>,
    #[serde(default)]
    pub document: Option<FileRef>,
    #[serde(default)]
    pub audio: Option<FileRef>,
}

impl Message {
    /// Тип и file_id файла, если в сообщении есть медиа.
    pub fn media(&self) -> Option<(&'static str, String)> {
        let photo = self
            .photo
            .as_ref()
            .and_then(|p| p.as_array())
            .and_then(|a| a.last())
            .and_then(|p| p.get("file_id"))
            .and_then(|v| v.as_str())
            .map(String::from);
        if let Some(f) = photo {
            return Some(("photo", f));
        }
        if let Some(f) = &self.video {
            return Some(("video", f.file_id.clone()));
        }
        if let Some(f) = &self.video_note {
            return Some(("video_note", f.file_id.clone()));
        }
        if let Some(f) = &self.animation {
            return Some(("animation", f.file_id.clone()));
        }
        if let Some(f) = &self.document {
            return Some(("document", f.file_id.clone()));
        }
        if let Some(f) = &self.audio {
            return Some(("audio", f.file_id.clone()));
        }
        let voice = self
            .voice
            .as_ref()
            .and_then(|v| v.get("file_id"))
            .and_then(|v| v.as_str())
            .map(String::from);
        if let Some(f) = voice {
            return Some(("voice", f));
        }
        let sticker = self
            .sticker
            .as_ref()
            .and_then(|v| v.get("file_id"))
            .and_then(|v| v.as_str())
            .map(String::from);
        sticker.map(|f| ("sticker", f))
    }
}

#[derive(Deserialize, Clone, Debug)]
pub struct DiceInfo {
    pub value: i64,
}

#[derive(Deserialize, Clone, Debug)]
pub struct FileRef {
    pub file_id: String,
}

#[derive(Deserialize, Clone, Debug)]
pub struct MessageEntity {
    #[serde(rename = "type")]
    pub kind: String,
    /// Для text_link: адрес ссылки (у бота упоминания вида tg://user?id=...).
    #[serde(default)]
    pub url: Option<String>,
    /// Для text_mention: упомянутый пользователь.
    #[serde(default)]
    pub user: Option<User>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct CallbackQuery {
    pub id: String,
    pub from: User,
    #[serde(default)]
    pub message: Option<Message>,
    #[serde(default)]
    pub data: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct BusinessBotRights {
    #[serde(default)]
    pub can_reply: Option<bool>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct BusinessConnection {
    pub id: String,
    pub user: User,
    pub user_chat_id: i64,
    pub is_enabled: bool,
    #[serde(default, rename = "can_reply")]
    pub can_reply_legacy: Option<bool>,
    #[serde(default)]
    pub rights: Option<BusinessBotRights>,
}

impl BusinessConnection {
    pub fn can_reply(&self) -> bool {
        self.rights
            .as_ref()
            .and_then(|r| r.can_reply)
            .or(self.can_reply_legacy)
            .unwrap_or(false)
    }
}

impl TgClient {
    pub fn new(token: Zeroizing<String>) -> Result<Self> {
        let http = Client::builder()
            .timeout(Duration::from_secs(70))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .context("не удалось создать HTTP-клиент")?;
        Ok(Self { http, token })
    }

    async fn call<T: DeserializeOwned>(&self, method: &str, body: &Value) -> Result<T> {
        let url = format!("{API_BASE}{}/{method}", self.token.as_str());
        let resp = self
            .http
            .post(&url)
            .json(body)
            .send()
            .await
            .map_err(|e| anyhow!("{method}: сетевая ошибка: {}", e.without_url()))?;

        let parsed: ApiResponse<T> = resp
            .json()
            .await
            .map_err(|e| anyhow!("{method}: некорректный ответ: {}", e.without_url()))?;

        if !parsed.ok {
            bail!(
                "{method}: {}",
                parsed.description.unwrap_or_else(|| "неизвестная ошибка".into())
            );
        }
        parsed
            .result
            .with_context(|| format!("{method}: пустой result"))
    }

    pub async fn get_updates(&self, offset: i64) -> Result<Vec<Update>> {
        self.call(
            "getUpdates",
            &json!({
                "offset": offset,
                "timeout": 30,
                "allowed_updates": [
                    "message",
                    "business_connection",
                    "business_message",
                    "edited_business_message",
                    "deleted_business_messages",
                    "chat_member",
                    "callback_query",
                    "pre_checkout_query"
                ],
            }),
        )
        .await
    }

    pub async fn send_message(
        &self,
        chat_id: i64,
        text: &str,
        business_connection_id: Option<&str>,
    ) -> Result<()> {
        let clipped: String = text.chars().take(TG_TEXT_LIMIT).collect();
        let mut body = json!({ "chat_id": chat_id, "text": clipped });
        if let Some(bc) = business_connection_id {
            body["business_connection_id"] = json!(bc);
        }
        let _: Value = self.call("sendMessage", &body).await?;
        Ok(())
    }

    /// Список команд для подсказки по «/». scope — тип чатов (личка, группы).
    pub async fn set_my_commands(&self, commands: &[Value], scope: Value) -> Result<()> {
        let body = json!({ "commands": commands, "scope": scope });
        let _: Value = self.call("setMyCommands", &body).await?;
        Ok(())
    }

    pub async fn send_rich(&self, chat_id: i64, text: &str, markup: Option<Value>) -> Result<Message> {
        let mut body = json!({ "chat_id": chat_id, "text": text, "parse_mode": "HTML" });
        if let Some(m) = markup {
            body["reply_markup"] = m;
        }
        self.call("sendMessage", &body).await
    }

    pub async fn edit_rich(
        &self,
        chat_id: i64,
        message_id: i32,
        text: &str,
        markup: Option<Value>,
    ) -> Result<()> {
        let mut body = json!({
            "chat_id": chat_id,
            "message_id": message_id,
            "text": text,
            "parse_mode": "HTML",
        });
        body["reply_markup"] = markup.unwrap_or_else(|| json!({ "inline_keyboard": [] }));
        // Telegram отвечает ошибкой, если текст и клавиатура не изменились.
        // Для игрового интерфейса это не сбой, поэтому такую ошибку пропускаем.
        match self.call::<Value>("editMessageText", &body).await {
            Ok(_) => Ok(()),
            Err(e) if e.to_string().contains("message is not modified") => Ok(()),
            Err(e) => Err(e),
        }
    }

    pub async fn answer_callback(&self, callback_id: &str, text: &str) -> Result<()> {
        let _: bool = self
            .call(
                "answerCallbackQuery",
                &json!({ "callback_query_id": callback_id, "text": text }),
            )
            .await?;
        Ok(())
    }

    /// Счёт в Telegram Stars (XTR): provider_token пустой, цена — целое число звёзд.
    pub async fn send_stars_invoice(
        &self,
        chat_id: i64,
        title: &str,
        description: &str,
        payload: &str,
        stars: i64,
    ) -> Result<()> {
        let _: Value = self
            .call(
                "sendInvoice",
                &json!({
                    "chat_id": chat_id,
                    "title": title,
                    "description": description,
                    "payload": payload,
                    "provider_token": "",
                    "currency": "XTR",
                    "prices": [{ "label": title, "amount": stars }],
                }),
            )
            .await?;
        Ok(())
    }

    pub async fn answer_pre_checkout(&self, query_id: &str, ok: bool) -> Result<()> {
        let mut body = json!({ "pre_checkout_query_id": query_id, "ok": ok });
        if !ok {
            body["error_message"] = json!("Товар сейчас недоступен");
        }
        let _: bool = self.call("answerPreCheckoutQuery", &body).await?;
        Ok(())
    }

    /// Анимированный кубик Telegram. Число определяет сама анимация, бот читает его из ответа.
    pub async fn send_dice(&self, chat_id: i64, emoji: &str) -> Result<i64> {
        let msg: Message = self
            .call("sendDice", &json!({ "chat_id": chat_id, "emoji": emoji }))
            .await?;
        msg.dice
            .map(|d| d.value)
            .context("sendDice: в ответе нет значения кубика")
    }

    /// Фото с подписью и кнопками (баннер меню).
    pub async fn send_photo(
        &self,
        chat_id: i64,
        bytes: &'static [u8],
        caption: &str,
        markup: Option<Value>,
    ) -> Result<Message> {
        let url = format!("{API_BASE}{}/sendPhoto", self.token.as_str());
        let part = reqwest::multipart::Part::bytes(bytes.to_vec())
            .file_name("banner.png".to_string())
            .mime_str("image/png")?;
        let mut form = reqwest::multipart::Form::new()
            .text("chat_id", chat_id.to_string())
            .text("caption", caption.to_string())
            .text("parse_mode", "HTML")
            .part("photo", part);
        if let Some(m) = markup {
            form = form.text("reply_markup", m.to_string());
        }
        let resp = self
            .http
            .post(&url)
            .multipart(form)
            .send()
            .await
            .map_err(|e| anyhow!("sendPhoto: сетевая ошибка: {}", e.without_url()))?;
        let parsed: ApiResponse<Message> = resp
            .json()
            .await
            .map_err(|e| anyhow!("sendPhoto: некорректный ответ: {}", e.without_url()))?;
        if !parsed.ok {
            bail!(
                "sendPhoto: {}",
                parsed.description.unwrap_or_else(|| "неизвестная ошибка".into())
            );
        }
        parsed.result.context("sendPhoto: пустой result")
    }

    /// Подпись фото и кнопки на месте текущего экрана.
    pub async fn edit_caption(
        &self,
        chat_id: i64,
        message_id: i32,
        caption: &str,
        markup: Option<Value>,
    ) -> Result<()> {
        let mut body = json!({
            "chat_id": chat_id,
            "message_id": message_id,
            "caption": caption,
            "parse_mode": "HTML",
        });
        if let Some(m) = markup {
            body["reply_markup"] = m;
        }
        let _: Value = self.call("editMessageCaption", &body).await?;
        Ok(())
    }

    /// Загружает MP4 как анимацию и возвращает file_id для повторных отправок.
    pub async fn upload_animation(&self, chat_id: i64, bytes: &'static [u8], file_name: &str) -> Result<String> {
        let url = format!("{API_BASE}{}/sendAnimation", self.token.as_str());
        let part = reqwest::multipart::Part::bytes(bytes.to_vec())
            .file_name(file_name.to_string())
            .mime_str("video/mp4")?;
        let form = reqwest::multipart::Form::new()
            .text("chat_id", chat_id.to_string())
            .part("animation", part);
        let resp = self
            .http
            .post(&url)
            .multipart(form)
            .send()
            .await
            .map_err(|e| anyhow!("sendAnimation: сетевая ошибка: {}", e.without_url()))?;
        let parsed: ApiResponse<Message> = resp
            .json()
            .await
            .map_err(|e| anyhow!("sendAnimation: некорректный ответ: {}", e.without_url()))?;
        if !parsed.ok {
            bail!(
                "sendAnimation: {}",
                parsed.description.unwrap_or_else(|| "неизвестная ошибка".into())
            );
        }
        let msg = parsed.result.context("sendAnimation: пустой result")?;
        msg.animation
            .map(|a| a.file_id)
            .context("sendAnimation: в ответе нет file_id")
    }

    /// Повторная отправка уже загруженной анимации по file_id.
    pub async fn send_animation_id(&self, chat_id: i64, file_id: &str) -> Result<()> {
        let _: Message = self
            .call("sendAnimation", &json!({ "chat_id": chat_id, "animation": file_id }))
            .await?;
        Ok(())
    }

    /// Создать ссылку-приглашение; creates_join_request — вступление по заявкам.
    pub async fn create_invite_link(&self, chat_id: i64, creates_join_request: bool) -> Result<String> {
        let v: Value = self
            .call(
                "createChatInviteLink",
                &json!({ "chat_id": chat_id, "creates_join_request": creates_join_request }),
            )
            .await?;
        Ok(v.get("invite_link")
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string())
    }

    /// Отозвать ссылку-приглашение.
    pub async fn revoke_invite_link(&self, chat_id: i64, link: &str) -> Result<()> {
        self.call::<Value>(
            "revokeChatInviteLink",
            &json!({ "chat_id": chat_id, "invite_link": link }),
        )
        .await?;
        Ok(())
    }

    /// Статус участника: creator, administrator, member, restricted, left, kicked.
    pub async fn chat_member_status(&self, chat_id: i64, user_id: i64) -> Result<String> {
        let v: Value = self
            .call("getChatMember", &json!({ "chat_id": chat_id, "user_id": user_id }))
            .await?;
        Ok(v.get("status").and_then(|s| s.as_str()).unwrap_or("").to_string())
    }

    /// Мут (can_send = false) или снятие ограничений (true). until = 0 — навсегда.
    pub async fn restrict_member(&self, chat_id: i64, user_id: i64, until: i64, can_send: bool) -> Result<()> {
        let permissions = json!({
            "can_send_messages": can_send,
            "can_send_audios": can_send,
            "can_send_documents": can_send,
            "can_send_photos": can_send,
            "can_send_videos": can_send,
            "can_send_video_notes": can_send,
            "can_send_voice_notes": can_send,
            "can_send_polls": can_send,
            "can_send_other_messages": can_send,
            "can_add_web_page_previews": can_send,
        });
        let _: bool = self
            .call(
                "restrictChatMember",
                &json!({
                    "chat_id": chat_id,
                    "user_id": user_id,
                    "permissions": permissions,
                    "until_date": until,
                }),
            )
            .await?;
        Ok(())
    }

    /// Бан. until = 0 — навсегда.
    pub async fn ban_member(&self, chat_id: i64, user_id: i64, until: i64) -> Result<()> {
        let _: bool = self
            .call(
                "banChatMember",
                &json!({ "chat_id": chat_id, "user_id": user_id, "until_date": until }),
            )
            .await?;
        Ok(())
    }

    pub async fn unban_member(&self, chat_id: i64, user_id: i64) -> Result<()> {
        let _: bool = self
            .call(
                "unbanChatMember",
                &json!({ "chat_id": chat_id, "user_id": user_id, "only_if_banned": true }),
            )
            .await?;
        Ok(())
    }

    /// Пакетное удаление до 100 сообщений одного чата.
    pub async fn delete_messages(&self, chat_id: i64, message_ids: &[i32]) -> Result<()> {
        let _: bool = self
            .call(
                "deleteMessages",
                &json!({ "chat_id": chat_id, "message_ids": message_ids }),
            )
            .await?;
        Ok(())
    }

    /// Отправляет HTML-текст от имени бизнес-аккаунта (для .code, .bold и т.д.).
    pub async fn send_html_business(&self, chat_id: i64, html: &str, business_connection_id: &str) -> Result<()> {
        let _: Value = self
            .call(
                "sendMessage",
                &json!({
                    "chat_id": chat_id,
                    "text": html,
                    "parse_mode": "HTML",
                    "business_connection_id": business_connection_id,
                }),
            )
            .await?;
        Ok(())
    }

    /// Меняет имя бизнес-аккаунта (для таймера в нике).
    pub async fn set_business_name(&self, business_connection_id: &str, first_name: &str) -> Result<()> {
        let _: bool = self
            .call(
                "setBusinessAccountName",
                &json!({ "business_connection_id": business_connection_id, "first_name": first_name }),
            )
            .await?;
        Ok(())
    }

    /// Закрепляет сообщение в группе (без уведомления).
    pub async fn pin_message(&self, chat_id: i64, message_id: i32) -> Result<()> {
        let _: bool = self
            .call(
                "pinChatMessage",
                &json!({ "chat_id": chat_id, "message_id": message_id, "disable_notification": true }),
            )
            .await?;
        Ok(())
    }

    /// Открепляет сообщение; без message_id открепляется последнее закреплённое.
    pub async fn unpin_message(&self, chat_id: i64, message_id: Option<i32>) -> Result<()> {
        let mut body = json!({ "chat_id": chat_id });
        if let Some(id) = message_id {
            body["message_id"] = json!(id);
        }
        let _: bool = self.call("unpinChatMessage", &body).await?;
        Ok(())
    }

    /// Статус пользователя в канале или группе: member, left, administrator и т.д.
    pub async fn get_chat_member_status(&self, chat: &str, user_id: i64) -> Result<String> {
        let v: Value = self.call("getChatMember", &json!({ "chat_id": chat, "user_id": user_id })).await?;
        Ok(v["status"].as_str().unwrap_or("").to_string())
    }

    /// Удаляет сообщения собеседника в бизнес-чате (от имени бизнес-аккаунта).
    pub async fn delete_business_messages(&self, business_connection_id: &str, message_ids: &[i32]) -> Result<()> {
        let _: bool = self
            .call(
                "deleteBusinessMessages",
                &json!({ "business_connection_id": business_connection_id, "message_ids": message_ids }),
            )
            .await?;
        Ok(())
    }

    /// Копирует сообщение в бизнес-чат от имени владельца: медиа и текст без пометки «переслано».
    pub async fn copy_message(
        &self,
        chat_id: i64,
        from_chat_id: i64,
        message_id: i32,
        business_connection_id: &str,
    ) -> Result<()> {
        let _: Value = self
            .call(
                "copyMessage",
                &json!({
                    "chat_id": chat_id,
                    "from_chat_id": from_chat_id,
                    "message_id": message_id,
                    "business_connection_id": business_connection_id,
                }),
            )
            .await?;
        Ok(())
    }

    /// Отправляет файл по file_id: фото, видео, голосовое и т.д.
    pub async fn send_file(
        &self,
        chat_id: i64,
        kind: &str,
        file_id: &str,
        caption: &str,
        business_connection_id: Option<&str>,
    ) -> Result<()> {
        let (method, field) = match kind {
            "photo" => ("sendPhoto", "photo"),
            "video" => ("sendVideo", "video"),
            "video_note" => ("sendVideoNote", "video_note"),
            "voice" => ("sendVoice", "voice"),
            "animation" => ("sendAnimation", "animation"),
            "document" => ("sendDocument", "document"),
            "audio" => ("sendAudio", "audio"),
            "sticker" => ("sendSticker", "sticker"),
            other => bail!("неизвестный тип файла: {other}"),
        };
        let mut body = json!({ "chat_id": chat_id });
        body[field] = json!(file_id);
        // У кружков и стикеров подписи не бывает.
        if !caption.is_empty() && kind != "video_note" && kind != "sticker" {
            body["caption"] = json!(caption.chars().take(1024).collect::<String>());
        }
        if let Some(bc) = business_connection_id {
            body["business_connection_id"] = json!(bc);
        }
        let _: Value = self.call(method, &body).await?;
        Ok(())
    }

    pub async fn delete_message(&self, chat_id: i64, message_id: i32) -> Result<()> {
        let _: bool = self
            .call(
                "deleteMessage",
                &json!({ "chat_id": chat_id, "message_id": message_id }),
            )
            .await?;
        Ok(())
    }
}
