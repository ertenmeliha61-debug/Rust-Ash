//! Questions that staff asks. The answers are worked out in functions and in SQL, which Ash knows nothing about.
//! The studio reads them, and shows what they do.

use super::catalog::{Catalog, Product};
use super::sales::{Customer, Order, OrderItem};
use super::warehouse;
use ash::prelude::*;
use ash_api::Expose;
use ash_jobs::Jobs;
use ash_limits::Limited;
use ash_postgres::Postgres;
use bigdecimal::{BigDecimal, ToPrimitive};
use jiff::{Timestamp, ToSpan};

domain! {
    pub Reports;
    domain {
        description "Numbers, and what follows from them"
        labels [ko: "보고서", ja: "レポート", en: "Reports", zh_TW: "報表", zh_CN: "报表"]
    }
    policies {
        policy always() {
            description "Only staff"
            authorize_if actor_attribute_equals(:role, :staff)
        }
    }
    resources {
        resource Report { define :close_month, args: [:month], type: :action }
        resource Month { define :mark_closed, action: :close, args: [:month], type: :create }
    }
}

resource! {
    /// A question that staff asks.
    pub Report, domain: Reports, authorizers: [PolicyAuthorizer], extensions: [Expose, Jobs, Limited];
    resource {
        require_primary_key? false
        labels [ko: "보고서", ja: "レポート", en: "Report", zh_TW: "報表", zh_CN: "报表"]
    }
    api { actions [:loyalty, :restock_plan, :top_customers, :close_month]  name "reports" }
    jobs {
        schedule :close_last_month, cron: "0 3 1 * *", timezone: "Asia/Seoul"
        schedule :restock_plan, cron: "0 7 * * mon-fri", timezone: "Asia/Seoul", input: [order: true]
    }
    limits { lock :close_month, for: 600 }
    actions {
        action :loyalty, :map {
            labels [ko: "고객 등급 계산", ja: "会員ランクを判定", en: "Loyalty level", zh_TW: "計算會員等級", zh_CN: "计算会员等级"]
            description "Which discount somebody has earned."
            argument :customer_id, :uuid, allow_nil?: false,
                labels: [ko: "고객 ID", ja: "顧客 ID", en: "Customer ID", zh_TW: "顧客 ID", zh_CN: "客户 ID"]
            constraints [fields: [
                level: [
                    type: :string,
                    allow_nil?: false,
                    labels: [ko: "등급", ja: "ランク", en: "Level", zh_TW: "等級", zh_CN: "等级"]
                ],
                discount: [
                    type: :integer,
                    allow_nil?: false,
                    labels: [ko: "할인율(%)", ja: "割引率（%）", en: "Discount in percent", zh_TW: "折扣（%）", zh_CN: "折扣（%）"]
                ],
            ]]
            run loyalty
        }
        action :restock_plan, {:array, :map} {
            labels [ko: "재입고 계획", ja: "補充計画", en: "Restocking plan", zh_TW: "補貨計畫", zh_CN: "补货计划"]
            description "What has to be ordered, before it is gone."
            argument :order, :boolean, default: false,
                labels: [ko: "바로 입고 처리", ja: "すぐに補充する", en: "Restock right away", zh_TW: "立即補貨", zh_CN: "立即补货"]
            run |input, context| {
                let products = ash::read(Product::query().filter(expr!(stock < 5)), opts! { authorize: false })?;
                let mut plan = vec![];
                for product in products.into_records() {
                    let sold = sold_lately(&product)?;
                    // Nobody has asked for it
                    if sold == 0 {
                        continue;
                    }
                    let quantity = (sold * 2 - product.get_as::<i64>("stock")?).max(1);
                    if input.get_argument("order").is_truthy() {
                        Catalog::restock_product(&product, map! { quantity: quantity }, context)?;
                    }
                    plan.push(map! { product: product.value("name"), quantity: quantity });
                }
                Ok(Value::list(plan))
            }
        }
        action :top_customers, {:array, :map} {
            labels [ko: "우수 고객 조회", ja: "上位の顧客", en: "Top customers", zh_TW: "消費排行", zh_CN: "消费排行"]
            description "Who has spent the most, and on what."
            argument :days, :integer, default: 30, constraints: [min: 1, max: 365],
                labels: [ko: "조회 기간(일)", ja: "対象期間（日）", en: "Number of days", zh_TW: "查詢天數", zh_CN: "查询天数"]
            run |input, _| {
                warehouse::check()?;
                let days = input.get_argument("days").to_string().parse::<i32>().unwrap_or(30);
                // `Month` only says which database it is.
                let rows = Postgres::query(Month, TOP_CUSTOMERS, &[&days, &100.0_f64])?;
                let row = |row: &postgres::Row| {
                    let (name, spent, favourite): (String, f64, Option<String>) = (row.get(0), row.get(1), row.get(2));
                    map! { name: name, spent: spent, favourite: favourite }
                };
                Ok(Value::list(rows.iter().map(row)))
            }
        }
        action :close_month, :integer {
            labels [ko: "월 마감", ja: "月次締め", en: "Close a month", zh_TW: "月結", zh_CN: "月结"]
            description "Adds up a month. Nobody can change it afterwards."
            argument :month, :date, allow_nil?: false,
                labels: [ko: "마감할 달", ja: "締める月", en: "Month", zh_TW: "結帳月份", zh_CN: "结账月份"]
            run close_month
        }
        action :close_last_month, :integer {
            labels [ko: "지난달 마감", ja: "先月の締め", en: "Close last month", zh_TW: "上月結帳", zh_CN: "上月结账"]
            description "Closes the month that has just ended."
            public? false
            run |_, context| Reports::close_month(last_month()?, (), context)
        }
    }
    policies { policy always() { authorize_if actor_present() } }
}

resource! {
    /// A month that nobody can close again.
    pub Month, domain: Reports, data_layer: Postgres, authorizers: [PolicyAuthorizer];
    resource { labels [ko: "마감한 달", ja: "締めた月", en: "Closed month", zh_TW: "已結帳月份", zh_CN: "已结账月份"] }
    postgres {
        table "months"
        repo :warehouse
        // The tables of this database come from `sql/schema.sql`.
        migrate? false
    }

    attributes {
        attribute :month, :date, primary_key?: true, public?: true, allow_nil?: false,
            labels: [ko: "마감한 달", ja: "締めた月", en: "Month", zh_TW: "結帳月份", zh_CN: "结账月份"]
        create_timestamp :closed_at, public?: true,
            labels: [ko: "마감 일시", ja: "締め日時", en: "Closed at", zh_TW: "結帳時間", zh_CN: "结账时间"]
    }
    actions {
        create :close {
            labels [ko: "마감 기록", ja: "締めを記録", en: "Record closing", zh_TW: "記錄結帳", zh_CN: "记录结账"]
            description "The last step of closing a month."
            public? false
            accept [:month]
            // When two close it at the same time, only the primary key of the table stops the second one.
            error_handler |_, error| match error.kind() {
                ErrorKind::InvalidChanges => AshError::invalid_attribute("month", "is closed already"),
                _ => error,
            }
        }
    }
}

/// Uses what somebody has bought, and how much of it they gave back.
fn loyalty(input: &ActionInput, _: &Context) -> Result<Value> {
    let id = input.get_argument("customer_id");
    let customer = ash::get(Customer, id, opts! { authorize: false })?;
    let customer_id = customer.value("id");
    let orders = Order::query().filter(expr!(customer_id == ^customer_id)).load(["total"]);
    let orders = ash::read(orders, opts! { authorize: false })?.into_records();
    if orders.is_empty() {
        return Err(AshError::invalid_argument("customer_id", "has not bought anything yet"));
    }
    let mut spent = BigDecimal::from(0);
    let mut cancelled = 0;
    for order in &orders {
        match order.value("status").as_text() {
            Some("cancelled") => cancelled += 1,
            _ => spent += order.get_as::<BigDecimal>("total")?,
        }
    }
    let level = level_for(spent.to_i64().unwrap_or(i64::MAX), cancelled * 100 / orders.len());
    let discount = match level {
        "gold" => 10,
        "silver" => 5,
        _ => 0,
    };
    Ok(map! { level: level, discount: discount }.into())
}
/// Those who give most things back get nothing, whatever they have spent.
fn level_for(spent: i64, given_back: usize) -> &'static str {
    if given_back > 50 {
        return "none";
    }
    if spent >= 500 {
        "gold"
    } else if spent >= 100 {
        "silver"
    } else {
        "none"
    }
}
/// How many of it were sold in the last two weeks.
fn sold_lately(product: &Record) -> Result<i64> {
    let product_id = product.value("id");
    let items = OrderItem::query()
        .filter(expr!(product_id == ^product_id and order.placed_at > ago(14, :day)));
    let mut sold = 0;
    for item in ash::read(items, opts! { authorize: false })?.into_records() {
        sold += item.get_as::<i64>("quantity")?;
    }
    Ok(sold)
}

const TOP_CUSTOMERS: &str = include_str!("sql/top_customers.sql");

/// The first day of the month before this one.
fn last_month() -> Result<String> {
    let now = Timestamp::now().in_tz("Asia/Seoul").map_err(AshError::from_std)?;
    let last = now.date().first_of_month().checked_sub(1.month());
    Ok(last.map_err(AshError::from_std)?.to_string())
}
/// Everything in one transaction, so that a month is closed completely or not at all.
fn close_month(input: &ActionInput, context: &Context) -> Result<Value> {
    warehouse::check()?;
    let month = input.get_argument("month").to_string();
    ash::transact(&[Month::resource()], || {
        let closed = Postgres::query(
            Month,
            "SELECT closed_at FROM months WHERE month = $1::text::date FOR UPDATE",
            &[&month],
        )?;
        if !closed.is_empty() {
            return Err(AshError::invalid_argument("month", "is closed already"));
        }
        // The connections of Ash are in UTC, where a month ends nine hours later than in the shop.
        let products = Postgres::execute(
            Month,
            "INSERT INTO monthly_sales (month, product_id, quantity, amount)
             SELECT $1::text::date, i.product_id, sum(i.quantity), sum(i.quantity * i.unit_price)
             FROM orders o JOIN order_items i ON i.order_id = o.id
             WHERE date_trunc('month', o.placed_at AT TIME ZONE 'Asia/Seoul') = $1::text::date
               AND o.status <> 'cancelled'
             GROUP BY i.product_id
             ON CONFLICT (month, product_id)
             DO UPDATE SET quantity = EXCLUDED.quantity, amount = EXCLUDED.amount",
            &[&month],
        )?;
        Postgres::execute(
            Month,
            "UPDATE products p SET sold = p.sold + s.quantity::bigint
             FROM monthly_sales s WHERE s.product_id = p.id AND s.month = $1::text::date",
            &[&month],
        )?;
        Postgres::execute(
            Month,
            "DELETE FROM carts c WHERE c.updated_at < $1::text::date
             AND NOT EXISTS (SELECT 1 FROM orders o WHERE o.customer_id = c.customer_id AND o.status = 'placed')",
            &[&month],
        )?;
        // It belongs to the same transaction: when it fails, nothing of the above stays.
        Reports::mark_closed(month.as_str(), (), context)?;
        Ok(Value::from(products))
    })
}
