//! How orders get to the customers, and what they hear of it. It only knows the signals of the sales.

use super::sales::{Customer, Order, Sales, SalesSignals};
use ash::prelude::*;
use ash_api::Expose;
use ash_remote::{Answer, Fake, Remote};
use serde_json::json;
use std::sync::LazyLock;
use std::time::Duration;

domain! {
    pub Delivery, authorizers: [PolicyAuthorizer];
    domain {
        description "How orders get to the customers, and what they hear of it"
        labels [ko: "배송", ja: "配送", en: "Delivery", zh_TW: "配送", zh_CN: "配送"]
    }
    policies {
        bypass actor_attribute_equals(:role, :staff) {
            description "Staff may do everything"
            authorize_if always()
        }
    }
    resources { resource Shipment  resource Message }
}

resource! {
    /// A parcel on its way.
    pub Shipment, domain: Delivery, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];
    resource { labels [ko: "배송 건", ja: "配送", en: "Shipment", zh_TW: "出貨單", zh_CN: "发货单"] }
    ets { transaction_group :shop }
    api { actions [:read, :track, :deliver]  name "shipments" }

    attributes {
        uuid_primary_key :id
        attribute :tracking_code, :string, public?: true, allow_nil?: false, writable?: false,
            labels: [ko: "운송장 번호", ja: "追跡番号", en: "Tracking code", zh_TW: "物流追蹤碼", zh_CN: "物流单号"]
        attribute :delivered_at, :utc_datetime_usec, public?: true,
            labels: [ko: "배송 완료 일시", ja: "配達完了日時", en: "Delivered at", zh_TW: "送達時間", zh_CN: "送达时间"]
    }
    relationships { belongs_to :order, Order, public?: true, attribute_public?: true, allow_nil?: false,
        labels: [ko: "주문", ja: "注文", en: "Order", zh_TW: "訂單", zh_CN: "订单"] }
    identities { identity :one_per_order, [:order_id], pre_check?: true }
    signals_in { from SalesSignals { on :order_shipped, :prepare, inputs: [:order_id] } }

    actions {
        defaults [:read]
        read :track {
            labels [ko: "배송 조회", ja: "配送状況を確認", en: "Track a parcel", zh_TW: "查詢物流", zh_CN: "查询物流"]
            description "Finds a parcel by the code on it. Everybody who has the code may do that."
            argument :code, :string, allow_nil?: false,
                labels: [ko: "운송장 번호", ja: "追跡番号", en: "Tracking code", zh_TW: "物流追蹤碼", zh_CN: "物流单号"]
            get? true
            filter expr(tracking_code == ^arg(:code))
        }
        create :prepare {
            labels [ko: "배송 준비", ja: "配送を準備", en: "Prepare shipment", zh_TW: "準備出貨", zh_CN: "准备发货"]
            description "Books the parcel as soon as an order is shipped."
            public? false
            accept [:order_id]
            change |changeset, _| match book_parcel(&changeset.get_attribute("order_id")) {
                Ok(code) => changeset.force_change_attribute("tracking_code", code),
                Err(error) => changeset.add_error(error),
            } { description "Books it with the carrier" }
        }
        update :deliver {
            labels [ko: "배송 완료 처리", ja: "配達完了にする", en: "Mark as delivered", zh_TW: "標示為已送達", zh_CN: "标记为已送达"]
            description "The customer has it."
            accept []
            require_atomic? false
            validate attributes_absent(:delivered_at) { message "was delivered already" }
            change set_attribute(:delivered_at, Value::now)
            change after_action(|_, shipment, _| {
                let order = shipment["order_id"].clone();
                let order = ash::get(Order, order, opts! { authorize: false })?;
                Sales::complete_order(&order, (), opts! { authorize: false })?;
                Ok(shipment)
            }) { description "Completes the order" }
        }
    }
    policies {
        policy action(:read) { authorize_if expr(order.customer_id == ^actor(:id)) }
        policy action(:track) { authorize_if always() }
    }
}

static CARRIER: LazyLock<Remote> = LazyLock::new(|| {
    Remote::new("carrier", "https://carrier.example/v1").timeout(Duration::from_secs(5)).retries(2)
});
/// Gets the tracking code from the carrier.
fn book_parcel(order: &Value) -> Result<String> {
    // The same order gets the same parcel, however often it is asked for.
    let call = CARRIER.post("/parcels").idempotency_key(&order.to_string());
    let answer = call.json(&json!({ "order": order.to_string() }))?.send()?;
    let code = answer.json()?["tracking_code"].as_str().map(str::to_owned);
    code.ok_or_else(|| AshError::unavailable("the carrier has sent no tracking code"))
}
/// Answers in place of the carrier, as long as it is kept.
pub fn fake_carrier() -> Fake {
    Remote::fake("carrier", |_| {
        let code = ash::uuid::generate().to_uppercase();
        Answer::new(201).with_json(&json!({ "tracking_code": format!("SHP-{}", &code[..8]) }))
    })
}

resource! {
    /// A message to a customer, or to staff. Nobody can call it from outside.
    pub Message, domain: Delivery, data_layer: Ets, authorizers: [PolicyAuthorizer];
    resource { labels [ko: "알림 메시지", ja: "通知メッセージ", en: "Message", zh_TW: "通知訊息", zh_CN: "通知消息"] }
    ets { transaction_group :shop }

    attributes {
        uuid_primary_key :id
        attribute :text, :string, allow_nil?: false,
            labels: [ko: "메시지 내용", ja: "本文", en: "Text", zh_TW: "訊息內容", zh_CN: "消息内容"]
        create_timestamp :sent_at,
            labels: [ko: "발송 일시", ja: "送信日時", en: "Sent at", zh_TW: "寄送時間", zh_CN: "发送时间"]
    }
    relationships { belongs_to :customer, Customer, allow_nil?: false,
        labels: [ko: "받는 사람", ja: "宛先", en: "Recipient", zh_TW: "收件人", zh_CN: "收件人"] }
    signals_in {
        from SalesSignals {
            on :order_shipped, :say_shipped, inputs: [:customer_id]
            on :order_cancelled, :say_cancelled, inputs: [:customer_id]
            on :order_waits, :say_waiting, inputs: [:order_id]
        }
    }
    actions {
        defaults [:read]
        create :say_shipped {
            labels [ko: "발송 알림 보내기", ja: "発送を通知", en: "Notify about shipping", zh_TW: "通知已出貨", zh_CN: "通知已发货"]
            accept [:customer_id]
            change set_attribute(:text, "It is on its way")
        }
        create :say_cancelled {
            labels [ko: "취소 알림 보내기", ja: "キャンセルを通知", en: "Notify about cancellation", zh_TW: "通知已取消", zh_CN: "通知已取消"]
            accept [:customer_id]
            change set_attribute(:text, "Your money is on its way")
        }
        create :say_waiting {
            labels [ko: "직원에게 발송 요청", ja: "スタッフに発送を依頼", en: "Ask staff to ship", zh_TW: "通知員工出貨", zh_CN: "通知员工发货"]
            argument :order_id, :uuid, allow_nil?: false,
                labels: [ko: "주문 ID", ja: "注文 ID", en: "Order ID", zh_TW: "訂單 ID", zh_CN: "订单 ID"]
            change |changeset, _| match somebody_of_staff() {
                Ok(person) => {
                    let text = format!("Order {} waits to be sent", changeset.get_argument("order_id"));
                    changeset.change_attribute("text", text).force_change_attribute("customer_id", person)
                }
                Err(error) => changeset.add_error(error),
            } { description "Says which order it is" }
        }
    }
    policies { policy always() { description "Only signals lead here"  authorize_if always() } }
}
/// Finds somebody who can send it.
fn somebody_of_staff() -> Result<Value> {
    let staff = Customer::query().filter(expr!(role == :staff)).sort("name").limit(1);
    match ash::read_one(staff, opts! { authorize: false })? {
        Some(person) => Ok(person["id"].clone()),
        None => Err(AshError::framework("there is no staff that could send it")),
    }
}
