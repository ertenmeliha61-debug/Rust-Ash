//! A backend as an AI model writes it: services with repositories behind traits, events, queries, retries and states.

use ash::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, LazyLock, Mutex, RwLock};
use std::time::Duration;

domain! { pub Store; resources { resource Purchase } }
resource! {
    pub Purchase, domain: Store, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :state, :string, public?: true }
    actions {
        action :p01_place_order, :integer { run |_, _| { let id = wait(STATE.order_service().place(7, vec![(1, 2), (2, 1)]))?; Ok(id) } }
        action :p02_pay_order, :integer { run |_, _| { wait(STATE.order_service().pay(1, "tok_1"))?; Ok(1) } }
        action :p03_cancel_order, :integer { run |_, _| { wait(STATE.order_service().cancel(1, "changed my mind"))?; Ok(1) } }
        action :p04_ship_batch, :integer { run |_, _| { let n = wait(STATE.order_service().ship_batch(&[1, 2, 3]))?; Ok(n) } }
        action :p05_list_orders, :integer { run |_, _| { let page = wait(STATE.order_service().list(PageRequest::new(2, 500)))?; Ok(page.total) } }
        action :p06_product_cached, :integer { run |_, _| { let p = wait(STATE.catalog.product(3))?; Ok(p.price) } }
        action :p07_change_price, :integer { run |_, _| { wait(STATE.catalog.change_price(3, 990))?; Ok(1) } }
        action :p08_import_products, :integer { run |_, _| { let n = wait(STATE.catalog.import("1;Pen;3\n2;Ink;9"))?; Ok(n) } }
        action :p09_sales_report, :integer { run |_, _| { let r = wait(report::sales(&STATE, "2026-01"))?; Ok(r.len() as i64) } }
        action :p10_search, :integer { run |_, _| { let found = wait(SearchBuilder::new().term("pen").max_price(100).limit(20).run(&STATE.db))?; Ok(found.len() as i64) } }
        action :p11_refund, :integer { run |_, _| { wait(refund_order(&STATE, 1, 500))?; Ok(1) } }
        action :p12_cleanup, :integer { run |_, _| { let n = wait(cleanup(STATE.clone()))?; Ok(n) } }
        action :p13_register, :integer { run |_, _| { let id = wait(register_customer(&STATE, NewCustomer { email: "A@b.c ".into(), name: "A".into() }))?; Ok(id) } }
        action :p14_publish_event, :integer { run |_, _| { STATE.bus.publish(&Event::OrderPlaced { order_id: 1, total: 3 })?; Ok(1) } }
        action :p15_health, :integer { run |_, _| { Ok(wait(health(&STATE))) } }
        action :p16_transfer_stock, :integer { run |_, _| { wait(transfer_stock(&STATE.db, 1, 2, 5))?; Ok(1) } }
        action :p17_apply_coupon, :integer { run |_, _| { let c = apply_coupon(1000, "SAVE10")?; Ok(c) } }
        action :p18_remind_unpaid, :integer { run |_, _| { let n = wait(remind_unpaid(&STATE))?; Ok(n) } }
        action :p19_archive, :integer { run |_, _| { wait(archive_orders(&STATE, vec![1, 2]))?; Ok(1) } }
        action :p20_drain_outbox, :integer { run |_, _| { let n = wait(drain_outbox(&STATE.db))?; Ok(n) } }
    }
}

fn wait<F: Future>(future: F) -> F::Output {
    tokio::runtime::Runtime::new().unwrap().block_on(future)
}

// ------------------------------------------------------------------ errors
#[derive(Debug)]
pub enum AppError {
    NotFound(&'static str),
    Validation(String),
    InvalidTransition { from: OrderStatus, to: OrderStatus },
    OutOfStock,
    PaymentDeclined,
    Timeout,
    Database(DbError),
}
impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppError::NotFound(what) => write!(f, "{what} not found"),
            AppError::Validation(message) => write!(f, "invalid: {message}"),
            AppError::InvalidTransition { from, to } => {
                write!(f, "cannot go from {from:?} to {to:?}")
            }
            AppError::OutOfStock => write!(f, "out of stock"),
            AppError::PaymentDeclined => write!(f, "payment declined"),
            AppError::Timeout => write!(f, "timed out"),
            AppError::Database(error) => write!(f, "database error: {error:?}"),
        }
    }
}
impl std::error::Error for AppError {}
impl From<DbError> for AppError {
    fn from(error: DbError) -> Self {
        AppError::Database(error)
    }
}
impl From<AppError> for AshError {
    fn from(error: AppError) -> Self {
        AshError::invalid_argument("order", error.to_string())
    }
}
impl AppError {
    fn is_retryable(&self) -> bool {
        matches!(self, AppError::Timeout | AppError::Database(_))
    }
}
pub type AppResult<T, E = AppError> = std::result::Result<T, E>;
type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

// ------------------------------------------------------------------ database
#[derive(Debug, Clone)]
pub struct DbError(String);
#[derive(Debug, Clone, Default)]
pub struct Row(BTreeMap<String, String>);
impl Row {
    fn get(&self, column: &str) -> i64 {
        self.0.get(column).and_then(|v| v.parse().ok()).unwrap_or_default()
    }
    fn text(&self, column: &str) -> String {
        self.0.get(column).cloned().unwrap_or_default()
    }
}
#[derive(Clone)]
pub struct Db {
    url: String,
}
impl Db {
    pub async fn execute(
        &self,
        sql: &str,
        args: &[&(dyn fmt::Debug + Sync)],
    ) -> Result<u64, DbError> {
        Ok(1)
    }
    pub async fn fetch_all(
        &self,
        sql: &str,
        args: &[&(dyn fmt::Debug + Sync)],
    ) -> Result<Vec<Row>, DbError> {
        Ok(vec![Row::default()])
    }
    pub async fn fetch_optional(
        &self,
        sql: &str,
        args: &[&(dyn fmt::Debug + Sync)],
    ) -> Result<Option<Row>, DbError> {
        Ok(self.fetch_all(sql, args).await?.into_iter().next())
    }
    pub async fn begin(&self) -> Result<Transaction, DbError> {
        self.execute("BEGIN", &[]).await?;
        Ok(Transaction { db: self.clone(), is_open: true })
    }
}
pub struct Transaction {
    db: Db,
    is_open: bool,
}
impl Transaction {
    async fn execute(
        &mut self,
        sql: &str,
        args: &[&(dyn fmt::Debug + Sync)],
    ) -> Result<u64, DbError> {
        self.db.execute(sql, args).await
    }
    async fn commit(mut self) -> Result<(), DbError> {
        self.is_open = false;
        self.db.execute("COMMIT", &[]).await?;
        Ok(())
    }
}

// ------------------------------------------------------------------ domain
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderStatus {
    Pending,
    Paid,
    Shipped,
    Cancelled,
}
impl OrderStatus {
    fn can_become(self, next: OrderStatus) -> bool {
        use OrderStatus::*;
        matches!((self, next), (Pending, Paid) | (Paid, Shipped) | (Pending | Paid, Cancelled))
    }
    fn transition(self, next: OrderStatus) -> AppResult<OrderStatus> {
        if self.can_become(next) {
            Ok(next)
        } else {
            Err(AppError::InvalidTransition { from: self, to: next })
        }
    }
    fn as_str(&self) -> &'static str {
        match self {
            OrderStatus::Pending => "pending",
            OrderStatus::Paid => "paid",
            OrderStatus::Shipped => "shipped",
            OrderStatus::Cancelled => "cancelled",
        }
    }
}
#[derive(Debug, Clone)]
pub struct Order {
    id: i64,
    customer_id: i64,
    status: OrderStatus,
    total: i64,
    payment_id: Option<String>,
}
impl Order {
    fn from_row(row: &Row) -> Order {
        Order {
            id: row.get("id"),
            customer_id: row.get("customer_id"),
            status: OrderStatus::Pending,
            total: row.get("total"),
            payment_id: None,
        }
    }
    fn is_refundable(&self) -> bool {
        self.payment_id.is_some() && self.status != OrderStatus::Cancelled
    }
}
#[derive(Debug, Clone)]
pub struct Product {
    id: i64,
    name: String,
    price: i64,
    stock: i64,
}
impl From<Row> for Product {
    fn from(row: Row) -> Self {
        Product {
            id: row.get("id"),
            name: row.text("name"),
            price: row.get("price"),
            stock: row.get("stock"),
        }
    }
}
pub struct PageRequest {
    page: i64,
    size: i64,
}
impl PageRequest {
    const MAX: i64 = 100;
    fn new(page: i64, size: i64) -> Self {
        Self { page: page.max(1), size: size.clamp(1, Self::MAX) }
    }
    fn offset(&self) -> i64 {
        (self.page - 1) * self.size
    }
}
pub struct Page<T> {
    items: Vec<T>,
    total: i64,
}

// ------------------------------------------------------------------ repositories
pub trait OrderRepository: Send + Sync {
    fn find(&self, id: i64) -> BoxFuture<'_, AppResult<Option<Order>>>;
    fn insert(&self, customer_id: i64, total: i64) -> BoxFuture<'_, AppResult<Order>>;
    fn set_status(&self, id: i64, status: OrderStatus) -> BoxFuture<'_, AppResult<()>>;
    fn page<'a>(&'a self, request: &'a PageRequest) -> BoxFuture<'a, AppResult<Page<Order>>>;
}
pub struct PgOrderRepository {
    db: Db,
}
impl OrderRepository for PgOrderRepository {
    fn find(&self, id: i64) -> BoxFuture<'_, AppResult<Option<Order>>> {
        Box::pin(async move {
            let row = self.db.fetch_optional("SELECT * FROM orders WHERE id = $1", &[&id]).await?;
            Ok(row.as_ref().map(Order::from_row))
        })
    }
    fn insert(&self, customer_id: i64, total: i64) -> BoxFuture<'_, AppResult<Order>> {
        Box::pin(async move {
            let row = self
                .db
                .fetch_optional(
                    "INSERT INTO orders (customer_id, total) VALUES ($1, $2) RETURNING *",
                    &[&customer_id, &total],
                )
                .await?
                .ok_or(AppError::NotFound("order"))?;
            Ok(Order::from_row(&row))
        })
    }
    fn set_status(&self, id: i64, status: OrderStatus) -> BoxFuture<'_, AppResult<()>> {
        Box::pin(async move {
            let changed = self
                .db
                .execute("UPDATE orders SET status = $2 WHERE id = $1", &[&id, &status.as_str()])
                .await?;
            if changed == 0 {
                return Err(AppError::NotFound("order"));
            }
            Ok(())
        })
    }
    fn page<'a>(&'a self, request: &'a PageRequest) -> BoxFuture<'a, AppResult<Page<Order>>> {
        Box::pin(async move {
            let rows = self
                .db
                .fetch_all(
                    "SELECT * FROM orders ORDER BY id LIMIT $1 OFFSET $2",
                    &[&request.size, &request.offset()],
                )
                .await?;
            let count = self.db.fetch_optional("SELECT count(*) AS total FROM orders", &[]).await?;
            Ok(Page {
                items: rows.iter().map(Order::from_row).collect(),
                total: count.map(|row| row.get("total")).unwrap_or(0),
            })
        })
    }
}

// ------------------------------------------------------------------ payments
pub trait PaymentGateway: Send + Sync {
    fn charge(&self, amount: i64, token: &str) -> AppResult<String>;
    fn refund(&self, payment_id: &str, amount: i64) -> AppResult<()>;
}
pub struct LedgerGateway {
    db: Db,
}
impl PaymentGateway for LedgerGateway {
    fn charge(&self, amount: i64, token: &str) -> AppResult<String> {
        if amount <= 0 {
            return Err(AppError::PaymentDeclined);
        }
        wait(
            self.db
                .execute("INSERT INTO ledger (amount, token) VALUES ($1, $2)", &[&amount, &token]),
        )?;
        Ok(format!("pay_{amount}"))
    }
    fn refund(&self, payment_id: &str, amount: i64) -> AppResult<()> {
        wait(self.db.execute(
            "INSERT INTO ledger (amount, payment_id) VALUES (-$1, $2)",
            &[&amount, &payment_id],
        ))?;
        Ok(())
    }
}

// ------------------------------------------------------------------ events
#[derive(Debug, Clone)]
pub enum Event {
    OrderPlaced { order_id: i64, total: i64 },
    OrderCancelled { order_id: i64 },
}
impl Event {
    fn name(&self) -> &'static str {
        match self {
            Event::OrderPlaced { .. } => "order_placed",
            Event::OrderCancelled { .. } => "order_cancelled",
        }
    }
}
type Handler = Box<dyn Fn(&Event) -> AppResult<()> + Send + Sync>;
#[derive(Default)]
pub struct EventBus {
    handlers: RwLock<HashMap<&'static str, Vec<Handler>>>,
}
impl EventBus {
    fn subscribe(
        &self,
        name: &'static str,
        handler: impl Fn(&Event) -> AppResult<()> + Send + Sync + 'static,
    ) {
        self.handlers.write().unwrap().entry(name).or_default().push(Box::new(handler));
    }
    fn publish(&self, event: &Event) -> AppResult<()> {
        let handlers = self.handlers.read().unwrap();
        if let Some(found) = handlers.get(event.name()) {
            for handler in found {
                handler(event)?;
            }
        }
        Ok(())
    }
}

// ------------------------------------------------------------------ services
pub async fn with_retry<T, F, Fut>(attempts: u32, mut operation: F) -> AppResult<T>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = AppResult<T>>,
{
    let mut attempt = 0;
    loop {
        attempt += 1;
        match operation().await {
            Ok(value) => return Ok(value),
            Err(error) if attempt < attempts && error.is_retryable() => {
                tokio::task::yield_now().await;
            }
            Err(error) => return Err(error),
        }
    }
}
#[derive(Clone)]
pub struct Catalog {
    db: Db,
    cache: Arc<RwLock<HashMap<i64, Product>>>,
}
impl Catalog {
    async fn product(&self, id: i64) -> AppResult<Product> {
        if let Some(product) = self.cache.read().unwrap().get(&id) {
            return Ok(product.clone());
        }
        let row = self.db.fetch_optional("SELECT * FROM products WHERE id = $1", &[&id]).await?;
        let product: Product = row.map(Product::from).ok_or(AppError::NotFound("product"))?;
        self.cache.write().unwrap().insert(id, product.clone());
        Ok(product)
    }
    async fn change_price(&self, id: i64, price: i64) -> AppResult<()> {
        let mut product = self.product(id).await?;
        product.price = price;
        self.save(&product).await?;
        self.cache.write().unwrap().remove(&id);
        Ok(())
    }
    async fn save(&self, product: &Product) -> AppResult<()> {
        self.db
            .execute(
                "INSERT INTO products (id, name, price) VALUES ($1, $2, $3)
                 ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name, price = EXCLUDED.price",
                &[&product.id, &product.name, &product.price],
            )
            .await?;
        Ok(())
    }
    async fn import(&self, csv: &str) -> AppResult<i64> {
        let products = csv.lines().map(parse_product).collect::<AppResult<Vec<Product>>>()?;
        let mut count = 0;
        for chunk in products.chunks(50) {
            for product in chunk {
                self.save(product).await?;
                count += 1;
            }
        }
        Ok(count)
    }
    async fn reserve(&self, id: i64, quantity: i64) -> AppResult<()> {
        let changed = self
            .db
            .execute(
                "UPDATE products SET stock = stock - $2 WHERE id = $1 AND stock >= $2",
                &[&id, &quantity],
            )
            .await?;
        if changed == 0 { Err(AppError::OutOfStock) } else { Ok(()) }
    }
}
fn parse_product(line: &str) -> AppResult<Product> {
    let parts: Vec<&str> = line.split(';').collect();
    let [id, name, price] = parts[..] else {
        return Err(AppError::Validation(format!("bad line: {line}")));
    };
    let number =
        |text: &str| text.parse::<i64>().map_err(|_| AppError::Validation(text.to_owned()));
    Ok(Product { id: number(id)?, name: name.to_owned(), price: number(price)?, stock: 0 })
}
#[derive(Clone)]
pub struct OrderService {
    orders: Arc<dyn OrderRepository>,
    payments: Arc<dyn PaymentGateway>,
    catalog: Catalog,
    bus: Arc<EventBus>,
}
impl OrderService {
    async fn load(&self, id: i64) -> AppResult<Order> {
        self.orders.find(id).await?.ok_or(AppError::NotFound("order"))
    }
    async fn place(&self, customer_id: i64, items: Vec<(i64, i64)>) -> AppResult<i64> {
        if items.is_empty() {
            return Err(AppError::Validation("no items".into()));
        }
        let mut total = 0;
        for (product_id, quantity) in &items {
            let product = self.catalog.product(*product_id).await?;
            self.catalog.reserve(product.id, *quantity).await?;
            total += product.price * quantity;
        }
        let order = self.orders.insert(customer_id, total).await?;
        self.bus.publish(&Event::OrderPlaced { order_id: order.id, total })?;
        Ok(order.id)
    }
    async fn pay(&self, id: i64, token: &str) -> AppResult<()> {
        let order = self.load(id).await?;
        let next = order.status.transition(OrderStatus::Paid)?;
        let payment_id =
            with_retry(3, || async { self.payments.charge(order.total, token) }).await?;
        if let Err(error) = self.orders.set_status(id, next).await {
            self.payments.refund(&payment_id, order.total)?;
            return Err(error);
        }
        Ok(())
    }
    async fn cancel(&self, id: i64, reason: &str) -> AppResult<()> {
        let order = self.load(id).await?;
        order.status.transition(OrderStatus::Cancelled)?;
        if let Some(payment_id) = order.payment_id.as_deref() {
            self.payments.refund(payment_id, order.total)?;
        }
        self.orders.set_status(id, OrderStatus::Cancelled).await?;
        self.bus.publish(&Event::OrderCancelled { order_id: id })
    }
    async fn ship_batch(&self, ids: &[i64]) -> AppResult<i64> {
        let mut handles = Vec::new();
        for id in ids.iter().copied() {
            let service = self.clone();
            handles.push(tokio::spawn(async move { service.ship(id).await }));
        }
        let mut shipped = 0;
        for handle in handles {
            match handle.await {
                Ok(Ok(())) => shipped += 1,
                Ok(Err(error)) if error.is_retryable() => continue,
                Ok(Err(error)) => return Err(error),
                Err(_) => return Err(AppError::Timeout),
            }
        }
        Ok(shipped)
    }
    async fn ship(&self, id: i64) -> AppResult<()> {
        let order = self.load(id).await?;
        let next = order.status.transition(OrderStatus::Shipped)?;
        self.orders.set_status(order.id, next).await
    }
    async fn list(&self, request: PageRequest) -> AppResult<Page<Order>> {
        self.orders.page(&request).await
    }
}

// ------------------------------------------------------------------ state
#[derive(Clone)]
pub struct AppState {
    db: Db,
    catalog: Catalog,
    orders: Arc<dyn OrderRepository>,
    payments: Arc<dyn PaymentGateway>,
    bus: Arc<EventBus>,
    last_order: Arc<Mutex<Option<Order>>>,
}
impl AppState {
    fn new(url: &str) -> Arc<Self> {
        let db = Db { url: url.to_owned() };
        let bus = Arc::new(EventBus::default());
        let audit = db.clone();
        bus.subscribe("order_placed", move |event| {
            wait(audit.execute("INSERT INTO audit_log (event) VALUES ($1)", &[&event.name()]))?;
            Ok(())
        });
        Arc::new(AppState {
            catalog: Catalog { db: db.clone(), cache: Arc::default() },
            orders: Arc::new(PgOrderRepository { db: db.clone() }),
            payments: Arc::new(LedgerGateway { db: db.clone() }),
            bus,
            db,
            last_order: Arc::default(),
        })
    }
    fn order_service(&self) -> OrderService {
        OrderService {
            orders: Arc::clone(&self.orders),
            payments: Arc::clone(&self.payments),
            catalog: self.catalog.clone(),
            bus: Arc::clone(&self.bus),
        }
    }
}
static STATE: LazyLock<Arc<AppState>> =
    LazyLock::new(|| AppState::new("postgres://localhost/shop"));

// ------------------------------------------------------------------ reports, search and jobs
mod report {
    use super::{AppResult, AppState};
    use std::collections::HashMap;
    const MONTHLY: &str = "SELECT p.name, sum(i.quantity) AS sold FROM order_items i JOIN products p ON p.id = i.product_id WHERE i.month = $1 GROUP BY p.name";
    pub async fn sales(state: &AppState, month: &str) -> AppResult<HashMap<String, i64>> {
        let rows = state.db.fetch_all(MONTHLY, &[&month]).await?;
        let mut totals = HashMap::new();
        for row in rows {
            totals.insert(row.text("name"), row.get("sold"));
        }
        Ok(totals)
    }
}
#[derive(Default)]
pub struct SearchBuilder {
    term: Option<String>,
    max_price: Option<i64>,
    limit: i64,
}
impl SearchBuilder {
    fn new() -> Self {
        Self { limit: 50, ..Default::default() }
    }
    fn term(mut self, term: impl Into<String>) -> Self {
        self.term = Some(term.into());
        self
    }
    fn max_price(mut self, price: i64) -> Self {
        self.max_price = Some(price);
        self
    }
    fn limit(mut self, limit: i64) -> Self {
        self.limit = limit;
        self
    }
    async fn run(self, db: &Db) -> AppResult<Vec<Product>> {
        let mut sql = String::from("SELECT * FROM products WHERE 1 = 1");
        let mut args: Vec<Box<dyn fmt::Debug + Sync + Send>> = Vec::new();
        if let Some(term) = self.term {
            args.push(Box::new(format!("%{term}%")));
            sql.push_str(&format!(" AND name ILIKE ${}", args.len()));
        }
        if let Some(price) = self.max_price {
            args.push(Box::new(price));
            sql.push_str(&format!(" AND price <= ${}", args.len()));
        }
        sql.push_str(&format!(" LIMIT {}", self.limit));
        let rows = db.fetch_all(&sql, &[]).await?;
        Ok(rows.into_iter().map(Product::from).collect())
    }
}
async fn refund_order(state: &AppState, id: i64, amount: i64) -> AppResult<()> {
    let order = state.orders.find(id).await?.ok_or(AppError::NotFound("order"))?;
    if !order.is_refundable() || amount > order.total {
        return Err(AppError::Validation(format!("cannot refund {amount}")));
    }
    let payment_id = order.payment_id.clone().ok_or(AppError::PaymentDeclined)?;
    with_retry(3, || async { state.payments.refund(&payment_id, amount) }).await?;
    *state.last_order.lock().unwrap() = Some(order);
    Ok(())
}
async fn cleanup(state: Arc<AppState>) -> AppResult<i64> {
    let db = Arc::new(state.db.clone());
    let jobs = [
        "DELETE FROM sessions WHERE expires_at < now()",
        "DELETE FROM carts WHERE updated_at < now() - interval '30 days'",
    ];
    let mut removed = 0;
    for sql in jobs {
        let db = Arc::clone(&db);
        removed += db.execute(sql, &[]).await? as i64;
    }
    Ok(removed)
}
pub struct NewCustomer {
    email: String,
    name: String,
}
impl NewCustomer {
    fn validate(self) -> AppResult<Self> {
        let email = self.email.trim().to_lowercase();
        if !email.contains('@') {
            return Err(AppError::Validation("email".into()));
        }
        Ok(Self { email, ..self })
    }
}
async fn register_customer(state: &AppState, new: NewCustomer) -> AppResult<i64> {
    let new = new.validate()?;
    let known =
        state.db.fetch_optional("SELECT id FROM customers WHERE email = $1", &[&new.email]).await?;
    if let Some(row) = known {
        return Ok(row.get("id"));
    }
    let mut tx = state.db.begin().await?;
    tx.execute("INSERT INTO customers (email, name) VALUES ($1, $2)", &[&new.email, &new.name])
        .await?;
    tx.execute("INSERT INTO outbox (kind, payload) VALUES ('welcome', $1)", &[&new.email]).await?;
    tx.commit().await?;
    Ok(1)
}
async fn health(state: &AppState) -> i64 {
    match state.db.execute("SELECT 1", &[]).await {
        Ok(_) => 200,
        Err(_) => 503,
    }
}
async fn transfer_stock(db: &Db, from: i64, to: i64, quantity: i64) -> AppResult<()> {
    let mut tx = db.begin().await?;
    for (id, change) in [(from, -quantity), (to, quantity)] {
        let changed = tx
            .execute("UPDATE products SET stock = stock + $2 WHERE id = $1", &[&id, &change])
            .await?;
        if changed != 1 {
            return Err(AppError::NotFound("product"));
        }
    }
    tx.commit().await?;
    Ok(())
}
static COUPONS: LazyLock<HashMap<&'static str, i64>> =
    LazyLock::new(|| HashMap::from([("SAVE10", 10), ("SAVE20", 20)]));
fn apply_coupon(total: i64, code: &str) -> AppResult<i64> {
    let percent = COUPONS
        .get(code)
        .copied()
        .ok_or_else(|| AppError::Validation(format!("unknown coupon {code}")))?;
    Ok(total - total * percent / 100)
}
async fn remind_unpaid(state: &AppState) -> AppResult<i64> {
    let rows = state.db.fetch_all("SELECT * FROM orders WHERE status = 'pending'", &[]).await?;
    let orders = rows.iter().map(Order::from_row).collect::<Vec<_>>();
    let mut by_customer: HashMap<i64, Vec<Order>> = HashMap::new();
    for order in orders {
        by_customer.entry(order.customer_id).or_default().push(order);
    }
    let mut sent = 0;
    for (customer_id, orders) in by_customer.iter().filter(|(_, orders)| orders.len() > 1) {
        let total: i64 = orders.iter().map(|order| order.total).sum();
        state
            .db
            .execute(
                "INSERT INTO reminders (customer_id, total) VALUES ($1, $2)",
                &[customer_id, &total],
            )
            .await?;
        sent += 1;
    }
    Ok(sent)
}
async fn archive_orders(state: &AppState, ids: Vec<i64>) -> AppResult<()> {
    let repository: Arc<dyn OrderRepository> = Arc::new(PgOrderRepository { db: state.db.clone() });
    let results =
        futures_join(ids.iter().map(|id| repository.set_status(*id, OrderStatus::Cancelled))).await;
    for (id, result) in ids.iter().zip(results) {
        if let Err(error) = result {
            state
                .db
                .execute(
                    "INSERT INTO failures (order_id, reason) VALUES ($1, $2)",
                    &[id, &error.to_string()],
                )
                .await?;
        }
    }
    Ok(())
}
async fn futures_join<T, F: Future<Output = T>>(futures: impl Iterator<Item = F>) -> Vec<T> {
    let mut results = Vec::new();
    for future in futures {
        results.push(future.await);
    }
    results
}
#[derive(Debug)]
struct OutboxMessage {
    id: i64,
    kind: String,
}
impl OutboxMessage {
    async fn deliver(&self, db: &Db) -> AppResult<()> {
        db.execute("UPDATE outbox SET sent_at = now() WHERE id = $1", &[&self.id]).await?;
        Ok(())
    }
}
async fn drain_outbox(db: &Db) -> AppResult<i64> {
    let mut sent = 0;
    loop {
        let rows = db
            .fetch_all(
                "SELECT * FROM outbox WHERE sent_at IS NULL LIMIT 100 FOR UPDATE SKIP LOCKED",
                &[],
            )
            .await?;
        if rows.is_empty() {
            break;
        }
        let messages: Vec<OutboxMessage> = rows
            .iter()
            .map(|row| OutboxMessage { id: row.get("id"), kind: row.text("kind") })
            .collect();
        let (urgent, other): (Vec<_>, Vec<_>) =
            messages.into_iter().partition(|message| message.kind == "welcome");
        for message in urgent.iter().chain(other.iter()) {
            message.deliver(db).await?;
            sent += 1;
        }
    }
    Ok(sent)
}
