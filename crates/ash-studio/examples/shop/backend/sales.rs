//! Customers, their orders, and the money for them.

use super::catalog::{Catalog, Product};
use super::checkout::{self, Checkout};
use ash::prelude::*;
use ash_api::Expose;
use ash_data::States;
use ash_jobs::{Jobs, run_later};
use ash_limits::Limited;
use ash_messages::{Mail, Template, Webhooks};
use bigdecimal::BigDecimal;
use serde_json::json;
use std::sync::LazyLock;

enum_type! {
    pub Role {
        customer: [description: "Buys", labels: [ko: "고객", ja: "顧客", en: "Customer", zh_TW: "顧客", zh_CN: "客户"]],
        staff: [description: "Sells", labels: [ko: "직원", ja: "スタッフ", en: "Staff", zh_TW: "員工", zh_CN: "员工"]]
    }
}
// Each language is called what its speakers call it.
enum_type! {
    pub Language {
        ko: [description: "Korean", labels: [ko: "한국어", ja: "한국어", en: "한국어", zh_TW: "한국어", zh_CN: "한국어"]],
        ja: [description: "Japanese", labels: [ko: "日本語", ja: "日本語", en: "日本語", zh_TW: "日本語", zh_CN: "日本語"]],
        en: [description: "English", labels: [ko: "English", ja: "English", en: "English", zh_TW: "English", zh_CN: "English"]],
        zh_TW: [description: "Traditional Chinese", labels: [ko: "繁體中文", ja: "繁體中文", en: "繁體中文", zh_TW: "繁體中文", zh_CN: "繁體中文"]],
        zh_CN: [description: "Simplified Chinese", labels: [ko: "简体中文", ja: "简体中文", en: "简体中文", zh_TW: "简体中文", zh_CN: "简体中文"]]
    }
}
enum_type! {
    pub OrderStatus {
        paid: [description: "Waits to be sent", labels: [ko: "결제 완료", ja: "支払い済み", en: "Paid", zh_TW: "已付款", zh_CN: "已付款"]],
        shipped: [description: "On its way", labels: [ko: "배송 중", ja: "配送中", en: "Shipped", zh_TW: "運送中", zh_CN: "运送中"]],
        delivered: [description: "There", labels: [ko: "배송 완료", ja: "配達完了", en: "Delivered", zh_TW: "已送達", zh_CN: "已送达"]],
        cancelled: [description: "The money was given back", labels: [ko: "취소됨", ja: "キャンセル済み", en: "Cancelled", zh_TW: "已取消", zh_CN: "已取消"]]
    }
}
typed_struct! {
    /// How many of what.
    pub Line {
        field :product_id, :uuid, allow_nil?: false,
            labels: [ko: "상품 ID", ja: "商品 ID", en: "Product ID", zh_TW: "商品 ID", zh_CN: "商品 ID"]
        field :quantity, :integer, allow_nil?: false, constraints: [min: 1, max: 10],
            labels: [ko: "주문 수량", ja: "注文数", en: "Quantity", zh_TW: "訂購數量", zh_CN: "订购数量"]
    }
}
signals! {
    pub SalesSignals {
        /// The parcel has left the house.
        signal :order_shipped {
            argument :order_id, :uuid, allow_nil?: false
            argument :customer_id, :uuid, allow_nil?: false
        }
        /// Nobody waits for it any more.
        signal :order_cancelled {
            phase :after_transaction
            argument :order_id, :uuid, allow_nil?: false
            argument :customer_id, :uuid, allow_nil?: false
        }
        /// It is paid, but nobody has sent it.
        signal :order_waits { argument :order_id, :uuid, allow_nil?: false }
    }
}

domain! {
    pub Sales, authorizers: [PolicyAuthorizer];
    domain {
        description "Customers, their orders, and the money for them"
        labels [ko: "판매", ja: "販売", en: "Sales", zh_TW: "銷售", zh_CN: "销售"]
    }
    policies {
        bypass actor_attribute_equals(:role, :staff) {
            description "Staff may do everything"
            authorize_if always()
        }
    }
    resources {
        resource Customer {
            define :customer_by_name, action: :read, get_by: [:name], not_found_error?: false
        }
        resource Order {
            define :place_order, action: :place, args: [:lines, :card], type: :action
            define :complete_order, action: :complete, type: :update
        }
        resource OrderItem
        resource Payment {
            define :refund_payment, action: :refund, type: :update
            define :confirm_payment, action: :confirm, type: :update
            define :note_refund, action: :note_refund, type: :update
        }
    }
}

resource! {
    /// Somebody with an account.
    pub Customer, domain: Sales, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];
    resource { labels [ko: "고객", ja: "顧客", en: "Customer", zh_TW: "顧客", zh_CN: "客户"] }
    ets { transaction_group :shop }
    api { actions [:read, :register, :rename]  name "customers" }

    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true, allow_nil?: false, constraints: [min_length: 2],
            labels: [ko: "고객 이름", ja: "顧客名", en: "Customer name", zh_TW: "顧客姓名", zh_CN: "客户姓名"]
        attribute :email, :ci_string, public?: true, allow_nil?: false, sensitive?: true,
            labels: [ko: "이메일", ja: "メールアドレス", en: "Email", zh_TW: "電子郵件", zh_CN: "电子邮箱"]
        attribute :role, Role, public?: true, allow_nil?: false, default: :customer,
            labels: [ko: "역할", ja: "役割", en: "Role", zh_TW: "角色", zh_CN: "角色"]
        /// Of the mails to them.
        attribute :language, Language, public?: true, allow_nil?: false, default: :en,
            labels: [ko: "언어", ja: "言語", en: "Language", zh_TW: "語言", zh_CN: "语言"]
        /// Says who of the staff sees what in the admin pages.
        attribute :owner, :boolean, allow_nil?: false, default: false,
            labels: [ko: "소유자 여부", ja: "オーナー", en: "Owner", zh_TW: "是否為擁有者", zh_CN: "是否为所有者"]
    }
    relationships { has_many :orders, Order, public?: true,
        labels: [ko: "주문 목록", ja: "注文一覧", en: "Orders", zh_TW: "訂單清單", zh_CN: "订单列表"] }
    aggregates {
        sum :spent, [:orders, :items], :amount {
            filter expr(order.status != :cancelled)
            public? true
            labels [ko: "누적 구매 금액", ja: "累計購入金額", en: "Total spent", zh_TW: "累計消費金額", zh_CN: "累计消费金额"]
        }
    }
    identities {
        identity :unique_name, [:name], eager_check?: true, message: "is taken"
        identity :unique_email, [:email], eager_check?: true, message: "has an account already"
    }
    actions {
        defaults [:read]
        create :register {
            labels [ko: "회원 가입", ja: "会員登録", en: "Sign up", zh_TW: "註冊會員", zh_CN: "注册会员"]
            description "Opens an account."
            accept [:name, :email, :language]
            validate match(:email, r"^[^@\s]+@[^@\s]+$") { message "is not an address" }
        }
        update :rename {
            labels [ko: "이름 변경", ja: "名前を変更", en: "Change name", zh_TW: "變更姓名", zh_CN: "修改姓名"]
            accept [:name]
        }
    }
    policies {
        policy action(:register) { authorize_if always() }
        policy action_type([:read, :update]) {
            description "Everybody sees and changes only themselves"
            authorize_if expr(id == ^actor(:id))
        }
    }
    field_policies {
        field_policy :spent { authorize_if actor_attribute_equals(:role, :staff) }
        field_policy :* { authorize_if always() }
    }
}

resource! {
    /// What a customer has bought.
    pub Order, domain: Sales, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose, Jobs, Limited, States];
    resource { labels [ko: "주문", ja: "注文", en: "Order", zh_TW: "訂單", zh_CN: "订单"] }
    ets { transaction_group :shop }
    api { actions [:read, :place, :ship, :cancel, :revenue]  name "orders" }
    states {
        field :status
        initial :paid
        transition :ship, from: :paid, to: :shipped
        transition :complete, from: :shipped, to: :delivered
        transition :cancel, from: :paid, to: :cancelled
    }
    limits { limit :place, to: 10, per: 60, by: :actor }
    jobs {
        trigger :remind_staff, cron: "0 * * * *", max_attempts: 3,
            where: expr(status == :paid and is_nil(reminded_at) and placed_at < ago(2, :day))
    }

    attributes {
        uuid_primary_key :id
        attribute :status, OrderStatus, public?: true, allow_nil?: false,
            labels: [ko: "주문 상태", ja: "注文状況", en: "Order status", zh_TW: "訂單狀態", zh_CN: "订单状态"]
        attribute :shipping, :decimal, public?: true, allow_nil?: false, default: 0,
            labels: [ko: "배송비", ja: "送料", en: "Shipping fee", zh_TW: "運費", zh_CN: "运费"]
        attribute :gift_note, :string, public?: true, constraints: [max_length: 200],
            labels: [ko: "선물 메시지", ja: "ギフトメッセージ", en: "Gift note", zh_TW: "禮物留言", zh_CN: "礼物留言"]
        attribute :cancel_reason, :string, public?: true,
            labels: [ko: "취소 사유", ja: "キャンセル理由", en: "Reason for cancelling", zh_TW: "取消原因", zh_CN: "取消原因"]
        create_timestamp :placed_at {
            public? true
            labels [ko: "주문 일시", ja: "注文日時", en: "Ordered at", zh_TW: "下單時間", zh_CN: "下单时间"]
        }
        attribute :shipped_at, :utc_datetime_usec, public?: true,
            labels: [ko: "발송 일시", ja: "発送日時", en: "Shipped at", zh_TW: "出貨時間", zh_CN: "发货时间"]
        /// When staff was told that it still waits.
        attribute :reminded_at, :utc_datetime_usec,
            labels: [ko: "지연 알림 일시", ja: "催促日時", en: "Reminded at", zh_TW: "提醒時間", zh_CN: "提醒时间"]
    }
    relationships {
        belongs_to :customer, Customer, public?: true, attribute_public?: true, allow_nil?: false,
            labels: [ko: "고객", ja: "顧客", en: "Customer", zh_TW: "顧客", zh_CN: "客户"]
        has_many :items, OrderItem, public?: true,
            labels: [ko: "주문 상품", ja: "注文明細", en: "Order items", zh_TW: "訂單明細", zh_CN: "订单明细"]
        has_one :payment, Payment, public?: true,
            labels: [ko: "결제 정보", ja: "支払い", en: "Payment", zh_TW: "付款資訊", zh_CN: "付款信息"]
    }
    aggregates {
        sum :subtotal, :items, :amount, public?: true, default: 0,
            labels: [ko: "상품 합계", ja: "小計", en: "Subtotal", zh_TW: "商品小計", zh_CN: "商品小计"]
        sum :item_count, :items, :quantity, public?: true, default: 0,
            labels: [ko: "상품 개수", ja: "商品点数", en: "Number of items", zh_TW: "商品件數", zh_CN: "商品件数"]
    }
    calculations { calculate :total, :decimal, expr(subtotal + shipping), public?: true,
        labels: [ko: "총 결제 금액", ja: "合計金額", en: "Total", zh_TW: "應付總額", zh_CN: "应付总额"] }

    actions {
        read :read { primary? true  pagination keyset?: true, countable: true, required?: false }
        action :place, :struct {
            labels [ko: "주문하기", ja: "注文する", en: "Place an order", zh_TW: "送出訂單", zh_CN: "提交订单"]
            description "Buys everything in the basket. Nothing is left behind when a part of it fails."
            constraints [instance_of: Order]
            argument :lines, {:array, Line}, allow_nil?: false, constraints: [min_length: 1, max_length: 20],
                labels: [ko: "주문할 상품", ja: "注文する商品", en: "Products to order", zh_TW: "要訂購的商品", zh_CN: "要订购的商品"]
            argument :card, :string, allow_nil?: false, sensitive?: true,
                labels: [ko: "카드 토큰", ja: "カードトークン", en: "Card token", zh_TW: "信用卡權杖", zh_CN: "银行卡令牌"]
            argument :gift_note, :string, constraints: [max_length: 200],
                labels: [ko: "선물 메시지", ja: "ギフトメッセージ", en: "Gift note", zh_TW: "禮物留言", zh_CN: "礼物留言"]
            validate match(:card, r"^tok_") { message "is not a token of the payment provider" }
            run reactor(Checkout)
        }
        create :open {
            labels [ko: "주문 생성", ja: "注文を作成", en: "Create order", zh_TW: "建立訂單", zh_CN: "创建订单"]
            description "Writes down an order that is paid already."
            public? false
            accept [:shipping, :gift_note]
            argument :items, {:array, :map}, allow_nil?: false,
                labels: [ko: "주문 상품", ja: "注文明細", en: "Order items", zh_TW: "訂單明細", zh_CN: "订单明细"]
            change relate_actor(:customer)
            change manage_relationship(:items, type: :create)
            // Customers can not call it themselves, so it runs without them.
            change run_later(:send_receipt, as_system: true)
        }
        update :send_receipt {
            labels [ko: "영수증 보내기", ja: "領収書を送る", en: "Send the receipt", zh_TW: "寄送收據", zh_CN: "发送收据"]
            description "Mails what was bought, in the language of the customer."
            public? false
            accept []
            require_atomic? false
            // Not before, or somebody could get a mail about something that was rolled back.
            change after_transaction(|_, result, _| {
                let order = result?;
                send_receipt(&order)?;
                Ok(order)
            }) { description "Sends the mail" }
        }
        update :ship {
            labels [ko: "상품 발송", ja: "商品を発送", en: "Ship order", zh_TW: "出貨", zh_CN: "发货"]
            description "Hands the parcel to the carrier."
            accept []
            require_atomic? false
            change set_attribute(:shipped_at, Value::now)
            emit SalesSignals, :order_shipped, fields: [:customer_id, order_id: :id]
        }
        update :remind_staff {
            labels [ko: "발송 지연 알림", ja: "発送の遅れを通知", en: "Remind the staff", zh_TW: "提醒尚未出貨", zh_CN: "提醒尚未发货"]
            description "Tells the staff that a paid order still waits."
            public? false
            accept []
            require_atomic? false
            change set_attribute(:reminded_at, Value::now)
            emit SalesSignals, :order_waits, fields: [order_id: :id]
        }
        update :cancel {
            labels [ko: "주문 취소", ja: "注文をキャンセル", en: "Cancel order", zh_TW: "取消訂單", zh_CN: "取消订单"]
            description "Gives the money back, and puts everything on the shelf again."
            accept [:cancel_reason]
            require_atomic? false
            validate present(:cancel_reason) {
                where [negate(attribute_equals(:gift_note, nil))]
                message "is needed for a gift"
            }
            change before_action(|changeset, _| match give_back_money(&changeset) {
                Ok(()) => changeset,
                Err(error) => changeset.add_error(error),
            }) { description "Gives the money back" }
            change after_action(|_, order, _| {
                put_back_items(&order)?;
                Ok(order)
            }) { description "Puts everything on the shelf again" }
            emit SalesSignals, :order_cancelled, phase: :after_transaction, fields: [:customer_id, order_id: :id]
        }
        update :complete {
            labels [ko: "주문 완료", ja: "注文を完了", en: "Complete order", zh_TW: "完成訂單", zh_CN: "完成订单"]
            description "The parcel has arrived."
            public? false
            accept []
        }
        action :revenue, :map {
            labels [ko: "매출 집계", ja: "売上を集計", en: "Revenue report", zh_TW: "營收統計", zh_CN: "营收统计"]
            description "What was sold in the last days, without what was cancelled. The numbers can be a minute old."
            constraints [fields: [
                orders: [
                    type: :integer,
                    allow_nil?: false,
                    labels: [ko: "주문 수", ja: "注文数", en: "Number of orders", zh_TW: "訂單數", zh_CN: "订单数"]
                ],
                total: [
                    type: :decimal,
                    allow_nil?: false,
                    labels: [ko: "매출 합계", ja: "売上合計", en: "Revenue", zh_TW: "營業額", zh_CN: "营业额"]
                ],
            ]]
            argument :days, :integer, default: 30, constraints: [min: 1, max: 365],
                labels: [ko: "조회 기간(일)", ja: "対象期間（日）", en: "Number of days", zh_TW: "查詢天數", zh_CN: "查询天数"]
            run |input, _| {
                let days = input.get_argument("days");
                ash_cache::fetch_value(&format!("revenue:{days}"), 60, || revenue(&days))
            }
        }
    }
    policies {
        policy action_type(:read) {
            description "Customers see their own orders"
            authorize_if relates_to_actor_via(:customer)
        }
        policy action([:place, :open]) { authorize_if actor_present() }
        policy action(:cancel) {
            description "Customers can change their mind"
            forbid_unless actor_present()
            authorize_if relates_to_actor_via(:customer)
        }
    }
}
/// Adds up all orders of these days.
fn revenue(days: &Value) -> Result<Value> {
    let sold = Order::query()
        .filter(expr!(status != :cancelled and placed_at > ago(^days, :day)))
        .load(["total"]);
    let orders = ash::read(sold, opts! { authorize: false })?;
    let mut total = BigDecimal::from(0);
    for order in &orders {
        total += order.get_as::<BigDecimal>("total")?;
    }
    Ok(map! { orders: orders.len(), total: total }.into())
}
fn give_back_money(changeset: &Changeset) -> Result<()> {
    let order = changeset.get_data("id");
    let payment = Payment::query().filter(expr!(order_id == ^order and status == :charged));
    let all = || opts! { authorize: false };
    match ash::read_one(payment, all())? {
        Some(payment) => Sales::refund_payment(&payment, (), all()).map(drop),
        None => Ok(()),
    }
}
fn put_back_items(order: &Record) -> Result<()> {
    let order = order["id"].clone();
    let items = OrderItem::query().filter(expr!(order_id == ^order)).load(["product"]);
    let all = || opts! { authorize: false };
    for item in ash::read(items, all())? {
        if let Some(product) = item.related("product") {
            let input = map! { quantity: item["quantity"].clone() };
            Catalog::put_back(product, input, all())?;
        }
    }
    Ok(())
}

static RECEIPT: LazyLock<Template> = LazyLock::new(|| {
    let texts = [
        ("ko", include_str!("mails/receipt.ko.txt")),
        ("ja", include_str!("mails/receipt.ja.txt")),
        ("en", include_str!("mails/receipt.en.txt")),
        ("zh-TW", include_str!("mails/receipt.zh-TW.txt")),
        ("zh-CN", include_str!("mails/receipt.zh-CN.txt")),
    ];
    let add = |all: Template, (language, text)| all.language(language, text, None);
    texts.into_iter().try_fold(Template::new("en"), add).expect("the texts of the mails are right")
});
/// Fills in the texts in the language of the customer.
fn send_receipt(order: &Record) -> Result<()> {
    let all = || opts! { authorize: false };
    let order = ash::load(order.clone(), ["total"], all())?;
    let customer = ash::get(Customer, order["customer_id"].clone(), all())?;
    let id = order["id"].clone();
    let items = OrderItem::query().filter(expr!(order_id == ^id)).load(["product", "amount"]);
    let mut lines = vec![];
    for item in ash::read(items, all())? {
        lines.push(json!({
            "product": item.related("product").map(|product| product["name"].to_string()),
            "quantity": item["quantity"].to_string(),
            "amount": item["amount"].to_string(),
        }));
    }
    let values = json!({
        "name": customer["name"].to_string(),
        "items": lines,
        "shipping": order["shipping"].to_string(),
        "total": order["total"].to_string(),
    });
    let language = customer["language"].to_string();
    let mail = Mail::to(customer["email"].to_string()).template(&RECEIPT, &language, &values)?;
    ash_messages::send(mail)
}

resource! {
    /// Some of one product, for the price that it had then.
    pub OrderItem, domain: Sales, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];
    resource { labels [ko: "주문 상품", ja: "注文商品", en: "Order item", zh_TW: "訂單商品", zh_CN: "订单商品"] }
    ets { transaction_group :shop }
    api { actions [:read]  name "order_items" }

    attributes {
        uuid_primary_key :id
        attribute :quantity, :integer, public?: true, allow_nil?: false, constraints: [min: 1],
            labels: [ko: "수량", ja: "数量", en: "Quantity", zh_TW: "數量", zh_CN: "数量"]
        attribute :unit_price, :decimal, public?: true, allow_nil?: false,
            labels: [ko: "단가", ja: "単価", en: "Unit price", zh_TW: "單價", zh_CN: "单价"]
    }
    relationships {
        belongs_to :order, Order, public?: true, allow_nil?: false,
            labels: [ko: "주문", ja: "注文", en: "Order", zh_TW: "訂單", zh_CN: "订单"]
        belongs_to :product, Product, public?: true, attribute_public?: true, allow_nil?: false,
            labels: [ko: "상품", ja: "商品", en: "Product", zh_TW: "商品", zh_CN: "商品"]
    }
    calculations { calculate :amount, :decimal, expr(quantity * unit_price), public?: true,
        labels: [ko: "금액", ja: "金額", en: "Amount", zh_TW: "金額", zh_CN: "金额"] }
    actions { defaults [:read, create: [:product_id, :quantity, :unit_price]] }
    policies {
        policy action_type(:read) { authorize_if expr(order.customer_id == ^actor(:id)) }
        policy action_type(:create) { authorize_if actor_present() }
    }
}

enum_type! {
    pub PaymentStatus {
        charged: [labels: [ko: "결제됨", ja: "支払い済み", en: "Charged", zh_TW: "已扣款", zh_CN: "已扣款"]],
        refunded: [labels: [ko: "환불됨", ja: "返金済み", en: "Refunded", zh_TW: "已退款", zh_CN: "已退款"]]
    }
}
resource! {
    /// Money that was taken from a card.
    pub Payment, domain: Sales, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose, Webhooks];
    resource { labels [ko: "결제", ja: "支払い", en: "Payment", zh_TW: "付款", zh_CN: "付款"] }
    ets { transaction_group :shop }
    api { actions [:read]  name "payments" }
    webhooks {
        receive :hear_provider, path: "/webhooks/stripe", scheme: :stripe, secret: "STRIPE_SECRET",
            events: ["charge.succeeded", "charge.refunded"]
    }

    attributes {
        uuid_primary_key :id
        attribute :amount, :decimal, public?: true, allow_nil?: false,
            labels: [ko: "결제 금액", ja: "支払金額", en: "Amount paid", zh_TW: "付款金額", zh_CN: "付款金额"]
        attribute :status, PaymentStatus, public?: true, allow_nil?: false, default: :charged,
            labels: [ko: "결제 상태", ja: "支払状況", en: "Payment status", zh_TW: "付款狀態", zh_CN: "付款状态"]
        /// What the payment provider calls it.
        attribute :reference, :string, allow_nil?: false,
            labels: [ko: "결제사 거래 번호", ja: "決済会社の取引番号", en: "Reference of the provider", zh_TW: "金流交易編號", zh_CN: "支付平台交易号"]
        /// When the payment provider has told us that the money has arrived.
        attribute :confirmed_at, :utc_datetime_usec, public?: true,
            labels: [ko: "결제 확정 일시", ja: "支払い確定日時", en: "Confirmed at", zh_TW: "付款確認時間", zh_CN: "付款确认时间"]
    }
    relationships { belongs_to :order, Order, public?: true, allow_nil?: false,
            labels: [ko: "주문", ja: "注文", en: "Order", zh_TW: "訂單", zh_CN: "订单"] }
    actions {
        defaults [:read]
        create :record {
            labels [ko: "결제 기록", ja: "支払いを記録", en: "Record payment", zh_TW: "記錄付款", zh_CN: "记录付款"]
            public? false
            accept [:amount, :reference, :order_id]
        }
        update :refund {
            labels [ko: "환불", ja: "返金", en: "Refund", zh_TW: "退款", zh_CN: "退款"]
            public? false
            accept []
            require_atomic? false
            change set_attribute(:status, :refunded)
            change after_action(|_, payment, _| {
                checkout::refund(&payment["reference"])?;
                Ok(payment)
            }) { description "Tells the payment provider" }
        }
        action :hear_provider {
            labels [ko: "결제사 알림 처리", ja: "決済通知を処理", en: "Handle payment news", zh_TW: "處理金流通知", zh_CN: "处理支付通知"]
            description "The payment provider says what has become of a charge."
            public? false
            argument :event, :string, allow_nil?: false,
                labels: [ko: "이벤트 종류", ja: "イベントの種類", en: "Kind of event", zh_TW: "事件類型", zh_CN: "事件类型"]
            argument :payload, :map, allow_nil?: false,
                labels: [ko: "알림 내용", ja: "通知の内容", en: "Message", zh_TW: "通知內容", zh_CN: "通知内容"]
            run hear_provider
        }
        update :confirm {
            labels [ko: "결제 확정", ja: "支払いを確定", en: "Confirm payment", zh_TW: "確認付款", zh_CN: "确认付款"]
            public? false
            accept []
            change set_attribute(:confirmed_at, Value::now)
        }
        update :note_refund {
            labels [ko: "환불 기록", ja: "返金を記録", en: "Record refund", zh_TW: "記錄退款", zh_CN: "记录退款"]
            description "The provider has given the money back already."
            public? false
            accept []
            change set_attribute(:status, :refunded)
        }
    }
    policies {
        policy action_type(:read) { authorize_if expr(order.customer_id == ^actor(:id)) }
        policy action_type(:create) { authorize_if actor_present() }
    }
}

fn hear_provider(input: &ActionInput, _: &Context) -> Result<()> {
    let charge = input.get_argument("payload").field("data").field("object").field("id");
    let payment = Payment::query().filter(expr!(reference == ^charge));
    let all = || opts! { authorize: false };
    let Some(payment) = ash::read_one(payment, all())? else {
        return Err(AshError::invalid_argument(
            "payload",
            "is about a payment that we do not know",
        ));
    };
    match input.get_argument("event").as_text() {
        Some("charge.succeeded") => Sales::confirm_payment(&payment, (), all())?,
        Some("charge.refunded") => Sales::note_refund(&payment, (), all())?,
        _ => return Ok(()),
    };
    Ok(())
}
