//! The pages for a small shop, with everything in memory. Run it, and open http://127.0.0.1:5190/admin
//!
//! ```sh
//! cargo run -p ash-admin --example admin --features studio
//! ```
//!
//! That is Minji, who is an owner. With http://127.0.0.1:5190/sign-in?as=junho and `?as=yating` it is somebody else, whom
//! Minji can give something to.

use ash::Labels;
use ash::describe::{ResourceDescription, StateMachine, Transition};
use ash::http::RequestExt;
use ash::prelude::*;
use ash::resource::Extension;
use ash_admin::Admin;
use ash_jobs::{Jobs, Worker};
use axum::Router;
use axum::extract::{Query, Request};
use axum::http::header::SET_COOKIE;
use axum::middleware::{Next, from_fn};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use std::collections::HashMap;
use std::time::Duration;

enum_type! { pub OrderStatus { open: "Open", paid: "Paid", shipped: "Shipped", cancelled: "Cancelled" } }
enum_type! { pub Grade { regular: "Regular", gold: "Gold", vip: "VIP" } }

/// Says which action leads from one state to another. An application would use an extension that also checks it.
struct OrderStates;
impl Extension for OrderStates {
    fn name(&self) -> Atom {
        atom!("Shop.OrderStates")
    }
    fn describe_resource(&self, _: Resource) -> ResourceDescription {
        let labels = |ko: &str, ja: &str, en: &str, tw: &str, cn: &str| {
            Labels::new([("ko", ko), ("ja", ja), ("en", en), ("zh-TW", tw), ("zh-CN", cn)])
        };
        let [open, paid, shipped, cancelled] =
            [atom!("open"), atom!("paid"), atom!("shipped"), atom!("cancelled")];
        let transition = |action: &str, from: &[Atom], to: Atom| Transition {
            action: Atom::new(action),
            from: from.to_vec(),
            to: vec![to],
        };
        let machine = StateMachine {
            field: atom!("status"),
            states: vec![
                (open, labels("결제 대기", "支払い待ち", "Open", "待付款", "待付款")),
                (paid, labels("결제 완료", "支払い済み", "Paid", "已付款", "已付款")),
                (shipped, labels("발송됨", "発送済み", "Shipped", "已出貨", "已发货")),
                (cancelled, labels("취소됨", "キャンセル", "Cancelled", "已取消", "已取消")),
            ],
            initial: vec![open],
            transitions: vec![
                transition("pay", &[open], paid),
                transition("ship", &[paid], shipped),
                transition("cancel", &[open, paid], cancelled),
            ],
        };
        ResourceDescription { states: vec![machine], notes: vec![] }
    }
}

resource! {
    /// Somebody who buys something.
    pub Customer, domain: Shop, data_layer: Ets;
    resource { labels [ko: "고객", ja: "顧客", en: "Customer", zh_TW: "顧客", zh_CN: "客户"] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true, allow_nil?: false, constraints: [max_length: 80],
            labels: [ko: "이름", ja: "名前", en: "Name", zh_TW: "姓名", zh_CN: "姓名"]
        attribute :email, :string, public?: true, allow_nil?: false,
            labels: [ko: "이메일", ja: "メール", en: "Email", zh_TW: "電子郵件", zh_CN: "电子邮件"]
        attribute :grade, Grade, public?: true, allow_nil?: false, default: :regular,
            labels: [ko: "등급", ja: "ランク", en: "Grade", zh_TW: "等級", zh_CN: "等级"]
        attribute :newsletter, :boolean, public?: true, allow_nil?: false, default: false,
            labels: [ko: "소식 받기", ja: "ニュースを受け取る", en: "Newsletter", zh_TW: "訂閱電子報", zh_CN: "订阅邮件"]
        attribute :address, :map, public?: true,
            labels: [ko: "주소", ja: "住所", en: "Address", zh_TW: "地址", zh_CN: "地址"]
        attribute :password, :string, public?: true, sensitive?: true,
            labels: [ko: "비밀번호", ja: "パスワード", en: "Password", zh_TW: "密碼", zh_CN: "密码"]
        create_timestamp :inserted_at, public?: true
    }
    relationships {
        has_many :orders, Order {
            public? true
            labels [ko: "주문", ja: "注文", en: "Orders", zh_TW: "訂單", zh_CN: "订单"]
        }
    }
    actions {
        defaults [:read, :destroy]
        create :create { primary? true  accept [:name, :email, :grade, :newsletter, :address, :password] }
        update :update { primary? true  accept [:name, :email, :grade, :newsletter, :address] }
    }
}
resource! {
    pub Order, domain: Shop, data_layer: Ets, extensions: [Jobs, OrderStates];
    resource { labels [ko: "주문", ja: "注文", en: "Order", zh_TW: "訂單", zh_CN: "订单"] }
    jobs {
        schedule :close_day, cron: "0 3 * * *", timezone: "Asia/Seoul"
        schedule :report, cron: "0 9 * * mon", timezone: "Asia/Taipei"
    }
    attributes {
        uuid_primary_key :id
        attribute :number, :string, public?: true, allow_nil?: false,
            labels: [ko: "주문 번호", ja: "注文番号", en: "Number", zh_TW: "訂單編號", zh_CN: "订单编号"]
        attribute :status, OrderStatus, public?: true, allow_nil?: false, default: :open,
            labels: [ko: "상태", ja: "状態", en: "Status", zh_TW: "狀態", zh_CN: "状态"]
        attribute :total, :decimal, public?: true, allow_nil?: false, constraints: [min: 0],
            labels: [ko: "합계", ja: "合計", en: "Total", zh_TW: "總計", zh_CN: "合计"]
        attribute :items, :integer, public?: true, allow_nil?: false, default: 1, constraints: [min: 1, max: 99],
            labels: [ko: "수량", ja: "数量", en: "Items", zh_TW: "數量", zh_CN: "数量"]
        attribute :deliver_on, :date, public?: true,
            labels: [ko: "배송 희망일", ja: "配送希望日", en: "Delivery date", zh_TW: "希望到貨日", zh_CN: "期望送达日"]
        attribute :note, :string, public?: true, constraints: [max_length: 500],
            labels: [ko: "메모", ja: "メモ", en: "Note", zh_TW: "備註", zh_CN: "备注"]
        attribute :margin, :decimal, default: 0
        create_timestamp :inserted_at, public?: true
    }
    relationships {
        belongs_to :customer, Customer {
            public? true  allow_nil? false  attribute_public? true
            labels [ko: "고객", ja: "顧客", en: "Customer", zh_TW: "顧客", zh_CN: "客户"]
        }
    }
    actions {
        defaults [:read, :destroy]
        read :unpaid {
            labels [ko: "미결제", ja: "未払い", en: "Unpaid", zh_TW: "未付款", zh_CN: "未付款"]
            pagination offset?: true, countable: true, required?: false
            filter expr(status == :open)
        }
        create :place {
            labels [ko: "주문 추가", ja: "注文を追加", en: "Place order", zh_TW: "新增訂單", zh_CN: "新建订单"]
            accept [:customer_id, :number, :total, :items, :deliver_on, :note]
        }
        update :edit {
            labels [ko: "수정", ja: "編集", en: "Edit", zh_TW: "編輯", zh_CN: "编辑"]
            accept [:customer_id, :total, :items, :deliver_on, :note]
        }
        update :pay {
            labels [ko: "결제 완료로 표시", ja: "支払い済みにする", en: "Mark as paid", zh_TW: "標記為已付款", zh_CN: "标记为已付款"]
            accept []
            argument :paid_at, :utc_datetime, allow_nil?: false,
                labels: [ko: "결제 일시", ja: "支払い日時", en: "Paid at", zh_TW: "付款時間", zh_CN: "付款时间"]
            change set_attribute(:status, :paid)
        }
        update :ship {
            labels [ko: "발송", ja: "発送", en: "Ship", zh_TW: "出貨", zh_CN: "发货"]
            accept []
            change set_attribute(:status, :shipped)
        }
        update :cancel {
            labels [ko: "주문 취소", ja: "注文をキャンセル", en: "Cancel order", zh_TW: "取消訂單", zh_CN: "取消订单"]
            accept []
            argument :reason, :string, allow_nil?: false, constraints: [min_length: 5],
                labels: [ko: "취소 사유", ja: "キャンセルの理由", en: "Reason", zh_TW: "取消原因", zh_CN: "取消原因"]
            change set_attribute(:status, :cancelled)
        }
        action :close_day {
            labels [ko: "하루 마감", ja: "日次締め", en: "Close the day", zh_TW: "每日結帳", zh_CN: "每日结账"]
            run |_, _| Ok(())
        }
        action :report {
            labels [ko: "주간 보고서 보내기", ja: "週報を送る", en: "Send the weekly report", zh_TW: "寄送每週報表", zh_CN: "发送每周报表"]
            run |_, _| Err::<(), _>(AshError::framework("the mail server does not answer: connection refused"))
        }
    }
}
resource! {
    /// Somebody who works here.
    pub Employee, domain: Shop, data_layer: Ets;
    resource { labels [ko: "직원", ja: "従業員", en: "Employee", zh_TW: "員工", zh_CN: "员工"] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true, allow_nil?: false,
            labels: [ko: "이름", ja: "名前", en: "Name", zh_TW: "姓名", zh_CN: "姓名"]
        attribute :login, :string, allow_nil?: false
        attribute :owner, :boolean, allow_nil?: false, default: false
    }
    actions { defaults [:read]  create :hire { public? false  accept [:name, :login, :owner] } }
}
domain! {
    pub Shop;
    domain { labels [ko: "쇼핑몰", ja: "ショップ", en: "Shop", zh_TW: "商店", zh_CN: "商店"] }
    resources { resource Customer  resource Order  resource Employee }
}

fn fill() -> ash::Result<()> {
    for (name, login, owner) in
        [("김민지", "minji", true), ("이준호", "junho", false), ("林雅婷", "yating", false)]
    {
        let input = map! { name: name, login: login, owner: owner };
        ash::create_input(Employee, input, opts! { action: "hire" })?;
    }
    let people = [
        ("김서연", "seoyeon@example.com", "vip"),
        ("陳怡君", "yichun@example.com", "gold"),
        ("Ada Lovelace", "ada@example.com", "regular"),
        ("田中 陽子", "yoko@example.com", "gold"),
        ("박지훈", "jihoon@example.com", "regular"),
    ];
    let mut customers = vec![];
    for (name, email, grade) in people {
        let address = map! { city: "Taipei", street: "Zhongshan N. Rd. 12" };
        let input =
            map! { name: name, email: email, grade: grade, address: address, password: "secret" };
        customers.push(ash::create_input(Customer, input, ())?);
    }
    for index in 0..38_usize {
        let customer = &customers[index % customers.len()];
        let total = format!("{}.50", 12 + index * 37 % 400);
        let input = map! {
            customer_id: customer.value("id"), number: format!("2026-{:04}", 1000 + index), total: total,
            items: 1 + index % 5,
            deliver_on: format!("2027-01-{:02}", 4 + index % 24),
            note: if index % 4 == 0 { Value::from("Please ring the bell twice") } else { Value::Nil },
        };
        let order = ash::create_input(Order, input, opts! { action: "place" })?;
        if index % 3 > 0 {
            let input = map! { paid_at: "2026-12-30T09:00:00Z" };
            let order = ash::update_input(&order, input, opts! { action: "pay" })?;
            if index % 3 > 1 {
                ash::update_input(&order, (), opts! { action: "ship" })?;
            }
        }
    }
    Ok(())
}

/// Anybody can say who they are here, without a password. A real application uses `ash-auth`.
async fn pretend_to_sign_in(Query(names): Query<HashMap<String, String>>) -> impl IntoResponse {
    let known = ["minji", "junho", "yating"];
    let name = known.into_iter().find(|name| names.get("as").is_some_and(|other| other == name));
    let cookie = format!("employee={}; Path=/; HttpOnly; SameSite=Lax", name.unwrap_or("nobody"));
    ([(SET_COOKIE, cookie)], Redirect::to("/admin"))
}
async fn sign_in(mut request: Request, next: Next) -> Response {
    let cookies = request.headers().get("cookie").and_then(|value| value.to_str().ok());
    let mut cookies = cookies.unwrap_or_default().split("; ");
    let login = cookies.find_map(|cookie| cookie.strip_prefix("employee=")).unwrap_or("minji");
    let query = ash::Query::new(Employee).filter(map! { login: login });
    let found =
        tokio::task::spawn_blocking(move || ash::read_one(query, opts! { authorize: false }));
    if let Ok(Ok(Some(employee))) = found.await {
        request.set_actor(employee);
    }
    next.run(request).await
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let running = Worker::new([Shop::domain()]).in_memory().start()?;
    fill()?;
    ash::later::Later::new(Order, "report").max_attempts(1).add()?;
    ash::later::Later::new(Order, "close_day").add()?;
    let later = Duration::from_secs(3600);
    ash::later::Later::new(Order, "close_day").after(later).add()?;

    let admin = Admin::new([Shop::domain()])?
        .title("Aster Shop")
        .sign_out("/sign-in?as=nobody")
        .allow(|actor| actor.record().is_some_and(|record| record.resource == Employee::resource()))
        .owner(|actor| actor["owner"] == true.into())
        .people(Employee::query())
        .permissions_in_memory();
    #[cfg(feature = "studio")]
    let admin = {
        let api = ash_api::Api::new([(Order, "read"), (Order, "place"), (Order, "pay")])?;
        admin.studio(ash_studio::Studio::new(api).title("Aster Shop"))
    };
    let app: Router = Router::new()
        .nest_service("/admin", admin.router())
        .route("/sign-in", get(pretend_to_sign_in))
        .layer(from_fn(sign_in));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:5190").await?;
    println!("http://{}/admin", listener.local_addr()?);
    let stop = async { drop(tokio::signal::ctrl_c().await) };
    axum::serve(listener, app).with_graceful_shutdown(stop).await?;
    tokio::task::spawn_blocking(|| running.stop()).await?;
    Ok(())
}
