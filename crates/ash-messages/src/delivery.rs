use crate::{Mail, Slack, Webhook};
use ash::later::Later;
use ash::prelude::*;
use ash::{AshError, Result};

resource! {
    /// What is sent later. The jobs of the queue call its actions.
    pub Delivery, domain: Messages;

    resource { labels [ko: "발송", ja: "送信", en: "Delivery", zh_TW: "寄送", zh_CN: "发送"] }
    actions {
        action :send {
            description "Sends a mail"
            labels [ko: "메일 보내기", ja: "メールを送る", en: "Send mail", zh_TW: "寄送郵件", zh_CN: "发送邮件"]
            argument :mail, :map, allow_nil?: false, sensitive?: true,
                labels: [ko: "메일", ja: "メール", en: "Mail", zh_TW: "郵件", zh_CN: "邮件"]
            run |input, _| {
                let mail = serde_json::from_value(input.get_argument("mail").to_json());
                crate::send(mail.map_err(|_| AshError::invalid_argument("mail", "is not a mail"))?)
            }
        }
        action :send_webhook {
            description "Tells another system that something has happened"
            labels [ko: "웹훅 보내기", ja: "Webhook を送る", en: "Send webhook", zh_TW: "發送 Webhook", zh_CN: "发送 Webhook"]
            argument :url, :string, allow_nil?: false, sensitive?: true,
                labels: [ko: "주소", ja: "アドレス", en: "Address", zh_TW: "網址", zh_CN: "网址"]
            argument :secret, :string, allow_nil?: false, sensitive?: true,
                labels: [ko: "서명 비밀 키", ja: "署名の秘密鍵", en: "Signing secret", zh_TW: "簽章密鑰", zh_CN: "签名密钥"]
            argument :id, :string, allow_nil?: false,
                labels: [ko: "메시지 ID", ja: "メッセージ ID", en: "Message ID", zh_TW: "訊息 ID", zh_CN: "消息 ID"]
            argument :body, :string, allow_nil?: false, sensitive?: true, constraints: [trim?: false],
                labels: [ko: "내용", ja: "内容", en: "Content", zh_TW: "內容", zh_CN: "内容"]
            run |input, _| {
                let text = |name: &str| input.get_argument(name).as_text().unwrap_or_default().to_owned();
                Webhook::new(&text("url"), &text("secret")).send_body(&text("id"), &text("body"))
            }
        }
        action :send_chat {
            description "Writes to a channel of a chat"
            labels [ko: "채팅 보내기", ja: "チャットに送る", en: "Send chat message", zh_TW: "發送聊天訊息", zh_CN: "发送聊天消息"]
            argument :url, :string, allow_nil?: false, sensitive?: true,
                labels: [ko: "주소", ja: "アドレス", en: "Address", zh_TW: "網址", zh_CN: "网址"]
            argument :text, :string, allow_nil?: false, sensitive?: true, constraints: [trim?: false],
                labels: [ko: "내용", ja: "内容", en: "Text", zh_TW: "內容", zh_CN: "内容"]
            run |input, _| {
                let text = |name: &str| input.get_argument(name).as_text().unwrap_or_default().to_owned();
                Slack::webhook(&text("url")).send(&text("text"))
            }
        }
    }
}
domain! {
    /// Mails, chat messages and webhooks that are sent later.
    pub Messages;
    domain { labels [ko: "메시지", ja: "メッセージ", en: "Messages", zh_TW: "訊息", zh_CN: "消息"] }
    resources { resource Delivery }
}

/// Sends a mail in a job, which tries it again when it fails. Returns the id of the job.
///
/// It needs a [queue](ash::later::set_queue), such as the one of `ash-jobs`. Inside of a transaction the job belongs to it
/// when the queue is in the same database: when it is rolled back, there is no mail.
pub fn deliver_later(mail: Mail) -> Result<String> {
    // Mistakes in the addresses are errors now, and not in a job that nobody looks at.
    mail.message("nobody@example.com")?;
    let mail = serde_json::to_value(&mail).map_err(AshError::from_std)?;
    later("send", ash::map! { mail: mail })
}
pub(crate) fn later(action: &str, input: Map) -> Result<String> {
    Later::new(Delivery, action).input(input).add()
}
