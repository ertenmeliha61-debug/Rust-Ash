//! The example shop, from its requests to what the studio says about them.

#[path = "../examples/shop/backend/mod.rs"]
mod backend;

use ash::prelude::*;
use ash::tasks::Finding;
use ash::writes::Recorder;
use ash_data::history;
use ash_files::Memory;
use ash_jobs::Worker;
use ash_messages::Outbox;
use ash_postgres::Postgres;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, header};
use backend::catalog::Product;
use backend::delivery::Message;
use backend::reports::{Month, Reports};
use backend::sales::{Customer, Order, Payment, Sales};
use hmac::{Hmac, Mac};
use serde_json::{Value as Json, json};
use sha2::Sha256;
use std::iter::once;
use std::time::Duration;
use tower::ServiceExt;

struct Client {
    router: Router,
    blueprint: Json,
}
impl Client {
    async fn send(&self, user: &str, method: &str, path: &str, body: Json) -> (u16, Json) {
        let request = Request::builder().method(method).uri(format!("/api/{path}"));
        let request = request.header(header::CONTENT_TYPE, "application/json");
        let request = if user.is_empty() { request } else { request.header("x-user", user) };
        let body = if body.is_null() { Body::empty() } else { Body::from(body.to_string()) };
        self.answer(request.body(body).unwrap()).await
    }
    async fn answer(&self, request: Request<Body>) -> (u16, Json) {
        let answer = self.router.clone().oneshot(request).await.unwrap();
        let status = answer.status().as_u16();
        let body = to_bytes(answer.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or_default())
    }
    async fn post(&self, user: &str, path: &str, body: Json) -> (u16, Json) {
        self.send(user, "POST", path, body).await
    }
    async fn get(&self, user: &str, path: &str) -> Json {
        let (status, body) = self.send(user, "GET", path, Json::Null).await;
        assert_eq!(status, 200, "{path}: {body}");
        body
    }
    async fn stock(&self, product: &str) -> i64 {
        self.get("", &format!("products/{product}?fields=stock")).await["stock"].as_i64().unwrap()
    }
    fn action(&self, id: &str) -> &Json {
        let actions = self.blueprint["actions"].as_array().unwrap();
        let is_it = |action: &&Json| action["id"].as_str().unwrap().ends_with(&format!("::{id}"));
        actions.iter().find(is_it).unwrap_or_else(|| panic!("there is no action {id}"))
    }
    /// A message of the payment provider.
    async fn hear(&self, secret: &str, message: Json) -> u16 {
        let (now, body) = (jiff::Timestamp::now().as_second(), message.to_string());
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{now}.{body}").as_bytes());
        let signature = format!("t={now},v1={:x}", mac.finalize().into_bytes());
        let request = Request::post("/webhooks/stripe").header("stripe-signature", signature);
        let request = request.body(Body::from(body)).unwrap();
        self.answer(request).await.0
    }
    /// That a call was refused in a way that the studio shows for a step of this action.
    #[track_caller]
    fn assert_documented(&self, action: &str, (status, body): &(u16, Json)) {
        let error = &body["errors"][0];
        let is_it = |failure: &Json| {
            failure["status"] == *status
                && failure["code"] == error["code"]
                && failure["message"] == error["message"]
        };
        let mut failures = steps(self.action(action))
            .flat_map(|step| once(step).chain(nodes(&step["logic"])))
            .map(|one| &one["failure"]);
        assert!(
            failures.any(is_it),
            "{action} does not say that it can fail with {status} {error}"
        );
    }
}
/// Everything that is known about what a function does.
fn nodes(logic: &Json) -> Vec<&Json> {
    let mut found = vec![];
    for node in list(logic) {
        found.push(node);
        found.extend(list(&node["branches"]).iter().flat_map(|branch| nodes(&branch["nodes"])));
    }
    found
}
fn steps(action: &Json) -> impl Iterator<Item = &Json> {
    let stages = action["stages"].as_array().unwrap().iter();
    stages.flat_map(|stage| stage["steps"].as_array().unwrap())
}
/// A text of the developer, or the English one of the studio.
fn said(json: &Json) -> &str {
    json.as_str().or_else(|| json["text"].as_str()).unwrap()
}
fn list(json: &Json) -> &[Json] {
    json.as_array().unwrap()
}
/// All of Ash blocks.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> T {
    tokio::task::spawn_blocking(work).await.unwrap().unwrap()
}
/// Not as anybody, to look behind the API.
async fn count(query: Query) -> usize {
    blocking(move || ash::count(query, opts! { authorize: false })).await
}
/// Runs only what the test asks for, and not also what was due a few minutes ago.
fn worker() -> Worker {
    backend::worker().make_up_for(Duration::from_secs(1))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_shop_does_what_the_studio_says() {
    let recorder = Recorder::start();
    let shop = backend::shop().unwrap();
    blocking(backend::stock_up).await;
    blocking(backend::warehouse::start).await;
    let mails = Outbox::new();
    ash_files::set_storage(Memory::new());
    ash_messages::set_mailer(mails.clone(), "Shop <shop@example.com>");
    blocking(|| worker().run_waiting()).await;
    let client = Client { router: shop.router, blueprint: shop.studio.blueprint() };
    assert_eq!(client.blueprint["problems"], json!([]));

    let products = client.get("", "products?fields=id,name").await;
    let id = |name: &str| {
        let product = list(&products["data"]).iter().find(|product| product["name"] == name);
        product.unwrap()["id"].as_str().unwrap().to_owned()
    };
    let (drill, hammer) = (id("Cordless Drill"), id("Hammer"));
    let basket = |lines: &[(&str, i64)], card: &str| {
        let line = |(product, quantity): &(&str, i64)| json!({"product_id": product, "quantity": quantity});
        json!({"lines": lines.iter().map(line).collect::<Vec<_>>(), "card": card})
    };
    let place = "orders/actions/place";

    // Refused before anything has happened
    let nobody = client.post("", place, basket(&[(&drill, 1)], "tok_visa")).await;
    assert_eq!(nobody.0, 401);
    client.assert_documented("Order.place", &nobody);
    let cash = client.post("ada", place, basket(&[(&drill, 1)], "cash")).await;
    assert_eq!(cash.0, 422);
    client.assert_documented("Order.place", &cash);

    let (status, order) = client.post("ada", place, basket(&[(&drill, 2)], "tok_visa")).await;
    assert_eq!((status, &order["status"]), (200, &json!("paid")));
    assert_eq!(client.stock(&drill).await, 3);

    // When a later step fails, the ones before it are undone.
    let declined = client.post("ada", place, basket(&[(&drill, 2)], "tok_declined")).await;
    let error = json!({"code": "invalid", "field": "card", "message": "was declined"});
    assert_eq!(declined, (422, json!({"errors": [error]})));
    let too_many = client.post("ada", place, basket(&[(&drill, 1), (&hammer, 1)], "tok_visa"));
    let too_many = too_many.await;
    assert_eq!(too_many.0, 422);
    client.assert_documented("Product.take", &too_many);
    assert_eq!(client.stock(&drill).await, 3);
    assert_eq!((count(Order::query()).await, count(Payment::query()).await), (1, 1));

    // It works the second time.
    let (status, other) = client.post("bob", place, basket(&[(&drill, 1)], "tok_flaky")).await;
    assert_eq!((status, client.stock(&drill).await), (200, 2));

    let path = |order: &Json, action: &str| {
        format!("orders/{}/actions/{action}", order["id"].as_str().unwrap())
    };
    let ada_ships = client.post("ada", &path(&order, "ship"), Json::Null).await;
    assert_eq!(ada_ships.0, 403);
    client.assert_documented("Order.ship", &ada_ships);
    assert_eq!(client.post("sam", &path(&order, "ship"), Json::Null).await.0, 200);
    let late = client.post("ada", &path(&order, "cancel"), Json::Null).await;
    assert_eq!(late.0, 422);
    client.assert_documented("Order.cancel", &late);

    // Those who hear the signal
    let shipments = client.get("ada", "shipments").await;
    let [shipment] = list(&shipments["data"]) else { panic!("{shipments}") };
    assert_eq!(shipment["order_id"], order["id"]);
    assert_eq!(client.get("bob", "shipments").await["data"], json!([]));
    let deliver = format!("shipments/{}/actions/deliver", shipment["id"].as_str().unwrap());
    assert_eq!(client.post("sam", &deliver, Json::Null).await.0, 200);
    let again = client.post("sam", &deliver, Json::Null).await;
    assert_eq!(again.0, 422);
    client.assert_documented("Shipment.deliver", &again);
    let orders = client.get("ada", "orders?fields=status,total,item_count").await;
    let shown =
        json!({"id": order["id"], "status": "delivered", "total": "258.00", "item_count": 2});
    assert_eq!(orders["data"], json!([shown]));

    assert_eq!(client.post("bob", &path(&other, "cancel"), Json::Null).await.0, 200);
    assert_eq!(client.stock(&drill).await, 3);
    assert_eq!(count(Payment::query().filter(expr!(status == :refunded))).await, 1);
    assert_eq!(count(Message::query()).await, 2);

    // Only of what one has bought, and not of what was given back
    let review = |product: &str| json!({"product_id": product, "rating": 5});
    assert_eq!(client.post("ada", "reviews/actions/write", review(&drill)).await.0, 201);
    assert_eq!(client.post("bob", "reviews/actions/write", review(&drill)).await.0, 422);
    assert_eq!(client.post("sam", "orders/actions/revenue", json!({})).await.1["orders"], 1);

    let restock = format!("products/{hammer}/actions/restock");
    assert_eq!(client.post("sam", &restock, json!({"quantity": 4})).await.1["stock"], 4);
    let discontinue = format!("products/{hammer}/actions/discontinue");
    assert_eq!(client.post("sam", &discontinue, Json::Null).await.0, 204);
    assert_eq!(count(Product::query().filter(expr!(is_nil(discontinued_at)))).await, 3);

    reports_do_what_the_studio_says(&client, &drill).await;
    the_fields_that_are_shown_come_back(&client).await;

    receipts_are_sent_later(&mails).await;
    what_waits_for_too_long_is_noticed(&client, &id("Ash in a Nutshell")).await;
    a_search_is_kept_until_something_changes(&client, &drill).await;
    the_payment_provider_is_heard(&client).await;
    prices_have_a_history(&client, &drill).await;
    what_was_deleted_can_come_back(&client, &drill).await;
    a_photo_is_uploaded(&client, &drill).await;
    only_staff_gets_into_the_admin_pages(&client).await;
    nobody_orders_too_often(&client).await;

    // Everything that was written meanwhile is on the page of the action that did it.
    let findings = shop.studio.recorded(recorder.recorded()).findings();
    let is_hint = |finding: &Finding| finding.problem.contains("they did not run in the tests");
    assert!(findings.iter().all(is_hint), "{findings:#?}");
}

async fn receipts_are_sent_later(mails: &Outbox) {
    assert_eq!(mails.mails().len(), 0);
    assert_eq!(blocking(|| worker().run_waiting()).await, 3);
    let mails = mails.mails();
    let [ada, bob, _] = &mails[..] else { panic!("{mails:?}") };
    assert_eq!((&*ada.to[0], &*ada.subject), ("ada@example.com", "결제가 완료되었습니다 (258.00)"));
    assert!(ada.text.as_ref().unwrap().contains("- Cordless Drill 2개: 258.00\n"), "{ada:?}");
    assert_eq!((&*bob.to[0], &*bob.subject), ("bob@example.com", "您的訂單已完成付款（129.00）"));
}

/// On a Monday morning, products are ordered that are nearly gone, and staff hears of orders that nobody has sent.
async fn what_waits_for_too_long_is_noticed(client: &Client, book: &str) {
    let lines = json!([{"product_id": book, "quantity": 1}]);
    let basket = json!({"lines": lines, "card": "tok_visa"});
    let (_, today) = client.post("ada", "orders/actions/place", basket).await;
    let customer = today["customer_id"].as_str().unwrap().to_owned();
    let old = blocking(move || {
        let placed_at = jiff::Timestamp::now() - Duration::from_secs(3 * 24 * 60 * 60);
        let input = map! { customer_id: customer, placed_at: placed_at.to_string() };
        ash::seed::seed(Order, input, ())
    });
    let old = old.await["id"].to_string();
    let heard = count(Message::query()).await;
    assert_eq!(client.stock(book).await, 1);

    let monday = || {
        let seven = "2027-01-04T07:00:00+09:00".parse::<jiff::Timestamp>().unwrap();
        worker().add_due(seven.into())?;
        worker().run_waiting()
    };
    blocking(monday).await;
    // Two were sold lately, so there are twice as many now.
    assert_eq!(client.stock(book).await, 4);
    let all = || ash::read(Message, opts! { authorize: false });
    let messages = blocking(all).await.into_records();
    assert_eq!(messages.len(), heard + 1);
    let text = format!("Order {old} waits to be sent");
    assert!(messages.iter().any(|message| message["text"].to_string() == text));
}

async fn a_search_is_kept_until_something_changes(client: &Client, drill: &str) {
    let search = "products/actions/search?text=drill&fields=name,price";
    let names = |found: &Json| list(&found["data"]).len();
    assert_eq!(names(&client.get("", search).await), 1);
    // Nobody hears of this one.
    let add_behind = || {
        let input = map! { name: "Drill bits", sku: "TL-102", price: "9.00", stock: 5 };
        let changeset = Changeset::for_create(Product, "add", input, opts! { authorize: false });
        Ok(Product::resource().data_layer().create(Product::resource(), &changeset)?)
    };
    blocking(add_behind).await;
    assert_eq!(names(&client.get("", search).await), 1);
    let reprice = format!("products/{drill}/actions/reprice");
    assert_eq!(client.post("sam", &reprice, json!({"price": "99.00"})).await.0, 200);
    let found = client.get("", search).await;
    let prices: Vec<&Json> = list(&found["data"]).iter().map(|product| &product["price"]).collect();
    assert_eq!(prices, [&json!("99.00"), &json!("9.00")]);
}

async fn prices_have_a_history(client: &Client, drill: &str) {
    let reprice = format!("products/{drill}/actions/reprice");
    assert_eq!(client.post("sam", &reprice, json!({"price": "89.00"})).await.0, 200);
    let id = drill.to_owned();
    let versions = blocking(move || history::of_key(Product, map! { id: id })).await;
    let latest = &versions[0];
    assert_eq!(latest["action"].to_string(), "reprice");
    let price = latest["changes"].field("price");
    assert_eq!(
        (price.field("from").to_string(), price.field("to").to_string()),
        ("99.00".into(), "89.00".into())
    );
    let sam = blocking(|| Sales::customer_by_name("sam", (), opts! { authorize: false })).await;
    assert_eq!(latest["actor_key"].to_string(), sam.unwrap()["id"].to_string());
}

async fn what_was_deleted_can_come_back(client: &Client, drill: &str) {
    let reviews = format!("reviews?filter=%7B%22product_id%22:%22{drill}%22%7D");
    let all = client.get("", &reviews).await;
    let [review] = list(&all["data"]) else { panic!("{all}") };
    let path = format!("reviews/{}", review["id"].as_str().unwrap());
    assert_eq!(client.send("ada", "DELETE", &path, Json::Null).await.0, 204);
    assert_eq!(client.get("", &reviews).await["data"], json!([]));

    let archive = "reviews/actions/read_archived";
    let refused = client.send("ada", "GET", archive, Json::Null).await;
    assert_eq!(refused.0, 403);
    client.assert_documented("Review.read_archived", &refused);
    let restore = format!("{path}/actions/restore");
    assert_eq!(client.post("ada", &restore, Json::Null).await.0, 403);
    assert_eq!(client.post("sam", &restore, Json::Null).await.0, 200);
    assert_eq!(list(&client.get("", &reviews).await["data"]).len(), 1);
}

async fn a_photo_is_uploaded(client: &Client, drill: &str) {
    // As the studio says, and not with JSON
    let entries = &client.action("Product.change_photo")["entries"];
    let [form] = list(entries) else { panic!("{entries}") };
    assert_eq!(form["target"], "/files/products/{key}/actions/change_photo");
    let send = async |content: &[u8]| {
        let head = "--end\r\nContent-Disposition: form-data; name=\"photo\"; filename=\"drill.png\"\r\n\
            Content-Type: image/png\r\n\r\n";
        let body = [head.as_bytes(), content, b"\r\n--end--\r\n"].concat();
        let path = form["target"].as_str().unwrap().replace("{key}", drill);
        let request = Request::post(path).header("x-user", "sam");
        let request = request.header(header::CONTENT_TYPE, "multipart/form-data; boundary=end");
        client.answer(request.body(Body::from(body)).unwrap()).await
    };
    let (status, product) = send(b"\x89PNG\r\n\x1a\n a photo").await;
    assert_eq!(
        (status, &product["photo"]["content_type"]),
        (200, &json!("image/png")),
        "{product}"
    );
    let photo = Request::get(format!("/files/products/{drill}/photo")).body(Body::empty()).unwrap();
    assert_eq!(client.answer(photo).await.0, 200);
    let text = send(b"no photo").await;
    assert_eq!(text.0, 422);
    client.assert_documented("Product.change_photo", &text);
}

/// Browsers have a cookie, and no header of their own.
async fn only_staff_gets_into_the_admin_pages(client: &Client) {
    let schema = async |user: &str| {
        let path = format!("/sign-in?as={user}");
        let request = Request::get(path).body(Body::empty()).unwrap();
        let answer = client.router.clone().oneshot(request).await.unwrap();
        assert_eq!(answer.headers()[header::LOCATION], "/admin/");
        let cookie = answer.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next();
        let request = Request::get("/admin/data/schema.json");
        let request = request.header(header::COOKIE, cookie.unwrap());
        client.answer(request.body(Body::empty()).unwrap()).await
    };
    assert_eq!(schema("").await.0, 401);
    assert_eq!(schema("ada").await.0, 403);
    let (status, document) = schema("sam").await;
    assert_eq!((status, &document["me"]["name"]), (200, &json!("sam")));

    // Owners see how everything works, and others when an owner lets them.
    let ask = async |user: &str, path: &str, body: Json| {
        let method = if body.is_null() { "GET" } else { "POST" };
        let request = Request::builder().method(method).uri(format!("/admin/data/{path}"));
        let request = request.header("x-user", user).header("x-ash-admin", "1");
        client.answer(request.body(Body::from(body.to_string())).unwrap()).await
    };
    let studio = async |user: &str| ask(user, "studio/blueprint.json", Json::Null).await;
    let (status, blueprint) = studio("sam").await;
    assert_eq!((status, &blueprint["app"]["name"]), (200, &json!("Shop")));
    // What the admin pages offer is not only for the backend itself.
    let actions = list(&blueprint["actions"]);
    let deliver = actions.iter().find(|one| said(&one["id"]).ends_with("::Shipment.deliver"));
    let entries = list(&deliver.unwrap()["entries"]);
    assert!(entries.iter().any(|entry| entry["protocol"] == "admin"), "{entries:?}");

    assert_eq!(studio("lee").await.0, 403);
    let people = ask("sam", "people", json!({"search": "lee"})).await.1;
    let give = |sections: Json| json!({"key": people["people"][0]["key"], "sections": sections});
    let developer = give(json!(["records", "developer"]));
    assert_eq!(ask("lee", "people/give", developer.clone()).await.0, 403);
    assert_eq!(ask("sam", "people/give", developer).await.0, 200);
    assert_eq!(studio("lee").await.0, 200);
    assert_eq!(ask("sam", "people/give", give(Json::Null)).await.0, 200);
    assert_eq!(studio("lee").await.0, 403);
}

async fn the_payment_provider_is_heard(client: &Client) {
    let charged = Payment::query().filter(expr!(status == :charged and is_nil(confirmed_at)));
    let read = move || ash::read_first(charged, opts! { authorize: false });
    let reference = blocking(read).await.unwrap()["reference"].to_string();
    let message = |event: &str, charge: &str| {
        let id = format!("evt_{event}_{charge}");
        json!({"id": id, "type": event, "data": {"object": {"id": charge}}})
    };
    let is = |query: Query| {
        let reference = reference.clone();
        count(query.filter(expr!(reference == ^reference)))
    };
    let confirmed = || is(Payment::query().filter(expr!(not is_nil(confirmed_at))));
    let refunded = || is(Payment::query().filter(expr!(status == :refunded)));

    let paid = message("charge.succeeded", &reference);
    assert_eq!(client.hear("whsec_of_somebody_else", paid.clone()).await, 401);
    assert_eq!(confirmed().await, 0);
    assert_eq!(client.hear(backend::FAKE_SECRET, paid).await, 200);
    assert_eq!((confirmed().await, refunded().await), (1, 0));
    assert_eq!(
        client.hear(backend::FAKE_SECRET, message("charge.refunded", &reference)).await,
        200
    );
    assert_eq!(refunded().await, 1);
    let unknown = message("charge.refunded", "ch_unknown");
    assert_eq!(client.hear(backend::FAKE_SECRET, unknown).await, 422);
}

/// Declined ones count as well, or a thief could try one card after the other.
async fn nobody_orders_too_often(client: &Client) {
    let products = client.get("", "products?fields=id").await;
    let lines = json!([{"product_id": products["data"][0]["id"], "quantity": 1}]);
    let basket = || json!({"lines": lines, "card": "tok_declined"});
    for _ in 0..10 {
        assert_eq!(client.post("sam", "orders/actions/place", basket()).await.0, 422);
    }
    let refused = client.post("sam", "orders/actions/place", basket()).await;
    assert_eq!(refused.0, 429);
    client.assert_documented("Order.place", &refused);
}

/// What the studio reads out of functions is what they do. Somebody has bought two drills, and somebody else gave one back.
async fn reports_do_what_the_studio_says(client: &Client, drill: &str) {
    let customers = || ash::read(Customer, opts! { authorize: false });
    let customers = tokio::task::spawn_blocking(customers).await.unwrap().unwrap().into_records();
    let customer = |name: &str| {
        let customer = customers.iter().find(|one| one["name"].to_string() == name).unwrap();
        json!({"customer_id": customer["id"].to_string()})
    };
    let loyalty = "reports/actions/loyalty";
    let own = client.post("ada", loyalty, customer("ada")).await;
    assert_eq!(own.0, 403);
    client.assert_documented("Report.loyalty", &own);
    let none = client.post("sam", loyalty, customer("sam")).await;
    assert_eq!(none.1["errors"][0]["message"], "has not bought anything yet");
    client.assert_documented("Report.loyalty", &none);
    let silver = client.post("sam", loyalty, customer("ada")).await;
    assert_eq!(silver, (200, json!({"level": "silver", "discount": 5})));
    let gave_back = client.post("sam", loyalty, customer("bob")).await;
    assert_eq!(gave_back, (200, json!({"level": "none", "discount": 0})));

    // Three are left of a product that was asked for three times, and nobody wants the others that are nearly gone.
    let plan = client.post("sam", "reports/actions/restock_plan", json!({"order": true})).await;
    assert_eq!(plan, (200, json!([{"product": "Cordless Drill", "quantity": 3}])));
    assert_eq!(client.stock(drill).await, 6);

    match std::env::var("SHOP_WAREHOUSE_URL") {
        Ok(url) => the_sql_does_what_the_studio_says(client, url).await,
        Err(_) => {
            let top = client.post("sam", "reports/actions/top_customers", json!({})).await;
            let month = json!({"month": "2020-05-01"});
            let closed = client.post("sam", "reports/actions/close_month", month).await;
            assert_eq!((top.0, closed.0), (500, 500));
            // Only the backend itself hears why.
            let close =
                || Ok(Reports::close_month("2020-05-01", (), opts! { authorize: false }).err());
            let error = blocking(close).await.unwrap().to_string();
            assert!(error.contains("set `SHOP_WAREHOUSE_URL`"), "{error}");
        }
    }
}

/// Needs an empty database.
async fn the_sql_does_what_the_studio_says(client: &Client, url: String) {
    let connect = move || postgres::Client::connect(&url, postgres::NoTls).unwrap();
    let setup = connect.clone();
    let setup = move || {
        let mut database = setup();
        database.batch_execute(include_str!("../examples/shop/backend/sql/schema.sql")).unwrap();
        database
            .batch_execute(
                "INSERT INTO customers VALUES ('a', 'ada'), ('b', 'bob'), ('e', 'eve');
                 INSERT INTO blocked_customers VALUES ('e');
                 INSERT INTO products (id, name) VALUES ('d', 'Drill'), ('h', 'Hammer');
                 INSERT INTO orders VALUES
                     ('1', 'a', 'paid', now()), ('2', 'a', 'cancelled', now()),
                     ('3', 'b', 'paid', now()), ('4', 'e', 'paid', now()),
                     ('5', 'b', 'paid', '2020-05-10');
                 INSERT INTO order_items VALUES
                     ('1', 'd', 2, 129.00), ('1', 'h', 1, 18.00), ('2', 'd', 9, 129.00),
                     ('3', 'h', 1, 18.00), ('4', 'd', 5, 129.00), ('5', 'h', 7, 18.00);
                 INSERT INTO carts VALUES ('a', now() - interval '3 months'), ('b', now())",
            )
            .unwrap();
        let month: String = database
            .query_one(
                "SELECT date_trunc('month', now() AT TIME ZONE 'Asia/Seoul')::date::text",
                &[],
            )
            .unwrap()
            .get(0);
        month
    };
    let month = tokio::task::spawn_blocking(setup).await.unwrap();
    // Not what was cancelled, not those who have spent too little, and not those who are blocked
    let top = client.post("sam", "reports/actions/top_customers", json!({})).await;
    assert_eq!(top, (200, json!([{"name": "ada", "spent": 276.0, "favourite": "Drill"}])));

    let close = json!({"month": month});
    let closed = client.post("sam", "reports/actions/close_month", close.clone()).await;
    assert_eq!(closed, (200, json!(2)));
    let again = client.post("sam", "reports/actions/close_month", close).await;
    assert_eq!(again.0, 422);
    client.assert_documented("Report.close_month", &again);

    // Somebody else closes a month while this does, and is a moment faster. So the last step fails, and nothing stays of
    // the others.
    let written = || {
        let sql =
            "SELECT (SELECT count(*) FROM monthly_sales), (SELECT sum(sold)::bigint FROM products)";
        let row = Postgres::query(Month, sql, &[])?.remove(0);
        Ok((row.get::<_, i64>(0), row.get::<_, i64>(1)))
    };
    assert_eq!(blocking(written).await, (2, 9));
    let insert = move || {
        let mut other = connect();
        other.batch_execute("BEGIN; INSERT INTO months VALUES ('2020-05-01', now())").unwrap();
        Ok(other)
    };
    let mut other = blocking(insert).await;
    let commit = move || {
        let waits = "SELECT 1 FROM pg_locks WHERE NOT granted";
        // It never waits when it has failed before the last step.
        for _ in 0..1000 {
            if !other.query(waits, &[]).unwrap().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        other.batch_execute("COMMIT").unwrap();
        Ok(())
    };
    let close = || {
        let month = json!({"month": "2020-05-01"});
        client.post("sam", "reports/actions/close_month", month)
    };
    let (slower, ()) = tokio::join!(close(), blocking(commit));
    assert_eq!(slower, again);
    assert_eq!(blocking(written).await, (2, 9));
    // The same statements do write something.
    let open = || Postgres::execute(Month, "DELETE FROM months WHERE month = '2020-05-01'", &[]);
    assert_eq!(blocking(open).await, 1);
    assert_eq!(close().await, (200, json!(1)));
    assert_eq!(blocking(written).await, (3, 16));
}

/// What the studio says about the answers of REST is what they have.
async fn the_fields_that_are_shown_come_back(client: &Client) {
    let fields = |action: &str, always: bool| -> Vec<&str> {
        let fields = list(&client.action(action)["output"]["fields"]).iter();
        let fields = fields.filter(|field| !always || field["always"] == true);
        let mut names: Vec<&str> = fields.map(|field| field["name"].as_str().unwrap()).collect();
        names.sort();
        names
    };
    let status = |action: &str| client.action(action)["output"]["status"].as_u64().unwrap() as u16;

    // Nothing else is there when nobody asks for it, and everything can be asked for.
    let page = client.get("", "products").await;
    let product = &page["data"][0];
    assert_eq!(keys(product), fields("Product.read", true));
    let all = fields("Product.read", false);
    let asked = client.get("", &format!("products?fields={}", all.join(","))).await;
    assert_eq!(keys(&asked["data"][0]), all);

    let id = product["id"].as_str().unwrap();
    let lines = json!([{"product_id": id, "quantity": 1}]);
    let basket = json!({"lines": lines, "card": "tok_visa"});
    let (code, order) = client.post("bob", "orders/actions/place", basket).await;
    assert_eq!((code, keys(&order)), (status("Order.place"), fields("Order.place", false)));
    let name = json!({"name": "Garden"});
    let (code, category) = client.post("sam", "categories", name).await;
    assert_eq!(
        (code, keys(&category)),
        (status("Category.create"), fields("Category.create", true))
    );
    let (code, revenue) = client.post("sam", "orders/actions/revenue", json!({})).await;
    assert_eq!((code, keys(&revenue)), (status("Order.revenue"), fields("Order.revenue", true)));
    let review = json!({"product_id": id, "rating": 4});
    let (_, review) = client.post("bob", "reviews/actions/write", review).await;
    let path = format!("reviews/{}", review["id"].as_str().unwrap());
    let gone = client.send("bob", "DELETE", &path, Json::Null).await;
    assert_eq!(gone, (status("Review.delete"), Json::Null));
    assert_eq!(fields("Review.delete", true), ["id"]);
}

#[test]
fn what_is_shown_about_the_shop_is_true() {
    let shop = backend::shop().unwrap();
    let client = Client { router: shop.router, blueprint: shop.studio.blueprint() };
    let titles = |action: &str| -> Vec<&str> {
        steps(client.action(action)).map(|step| said(&step["title"])).collect()
    };
    // An expression says what is wrong, and not what is right.
    let refuses = "Refuse it when stock < ^arg(:quantity) or not is_nil(discontinued_at)";
    assert!(titles("Product.take").contains(&refuses), "{:?}", titles("Product.take"));
    // The actor becomes the author later on.
    assert!(!titles("Review.write").contains(&"Check that author_id is set by now"));
    // It can not change the key of an identity.
    for action in ["Product.restock", "Product.change_photo"] {
        assert!(!titles(action).iter().any(|title| title.contains("sku")), "{:?}", titles(action));
    }
    // It has nothing to do with files, although the extension watches every update.
    assert!(!titles("Product.restock").contains(&"Remove old"));
    assert!(titles("Product.add").iter().any(|title| title.contains("the same sku")));
    // Everybody may search, so nobody is refused.
    let search = steps(client.action("Product.search"));
    assert!(search.filter(|step| step["kind"] == "policy").all(|step| step["failure"].is_null()));

    let mut cancel = steps(client.action("Order.cancel"));
    let emit = cancel.find(|step| said(&step["title"]) == "Emit order_cancelled").unwrap();
    assert_eq!(said(&emit["conditions"][0]), "everything before has worked");

    // Everything is undone together, and the last step says what happens when somebody else was faster.
    let mut close =
        steps(client.action("Report.close_month")).flat_map(|step| nodes(&step["logic"]));
    let transaction = close.find(|node| said(&node["title"]).starts_with("In one transaction"));
    let inside = nodes(&transaction.unwrap()["branches"][0]["nodes"]);
    let link = |node: &&Json| {
        node["links"][0]["id"].as_str().is_some_and(|id| id.ends_with("Month.close"))
    };
    assert!(inside.iter().any(link), "{inside:#?}");
    let mut last = steps(client.action("Month.close")).flat_map(|step| nodes(&step["logic"]));
    assert!(last.any(|node| node["failure"]["status"] == 422));

    let lines = &client.action("Order.place")["inputs"][0];
    assert_eq!(lines["parts"][1]["name"], "quantity");
    let about = "each with product_id (uuid) and quantity (integer, at least 1, at most 10)";
    assert_eq!(said(&lines["constraints"][2]), about);
}

/// The names of what is in an object.
fn keys(json: &Json) -> Vec<&str> {
    json.as_object().unwrap_or_else(|| panic!("{json}")).keys().map(String::as_str).collect()
}

#[tokio::test]
async fn clients_and_developers_get_the_names_of_all_fields() {
    let shop = backend::shop().unwrap();
    let types = shop.studio.typescript();
    let client = Client { router: shop.router, blueprint: shop.studio.blueprint() };
    let document = client.get("", "openapi.json").await;

    let labels = json!({
        "ko": "판매 가격", "ja": "販売価格", "en": "Price", "zh-TW": "售價", "zh-CN": "售价",
    });
    assert_eq!(
        document["components"]["schemas"]["Product"]["properties"]["price"]["x-labels"],
        labels
    );
    assert_eq!(client.action("Product.add")["inputs"][2]["labels"], labels);
    let comment = "/** ko: 판매 가격 · ja: 販売価格 · en: Price · zh-TW: 售價 · zh-CN: 售价. A decimal number */";
    assert!(types.contains(&format!("  {comment}\n  price: string\n")), "{types}");
    // Fields in fields, and the attribute of a relationship
    let place = client.action("Order.place");
    assert_eq!(place["inputs"][0]["parts"][1]["labels"]["zh-TW"], "訂購數量");
    let product = &client.action("Product.read")["output"]["fields"];
    let category = list(product).iter().find(|field| field["name"] == "category_id").unwrap();
    assert_eq!(category["labels"]["ja"], "商品カテゴリー ID");
    // Everything in the shop has a name in all languages: whoever adds something has to say what it is called.
    let named =
        ["domains", "resources", "actions"].iter().flat_map(|all| list(&client.blueprint[*all]));
    let languages = ["en", "ja", "ko", "zh-CN", "zh-TW"];
    let missing = named.filter(|one| keys(&one["labels"]) != languages).map(|one| &one["id"]);
    assert_eq!(missing.collect::<Vec<_>>(), Vec::<&Json>::new());
    let labels = &place["labels"];
    assert_eq!((&labels["ko"], &labels["zh-TW"]), (&json!("주문하기"), &json!("送出訂單")));
    assert_eq!(&document["paths"]["/orders/actions/place"]["post"]["x-labels"], labels);
    assert_eq!(client.action("Review.delete")["labels"]["ko"], "삭제");
    let order = document["tags"].as_array().unwrap().iter().find(|tag| tag["name"] == "orders");
    assert_eq!(order.unwrap()["x-labels"]["ja"], "注文");
    let comment = "/** orders.place. ko: 주문하기 · ja: 注文する · en: Place an order · zh-TW: 送出訂單 · zh-CN: 提交订单. \
        Buys everything in the basket.";
    assert!(types.contains(comment), "{types}");

    // An action returns only what it returns.
    let code = place["typescript"].as_str().unwrap();
    assert!(code.contains("lines: LineInput[]") && !code.contains("total"), "{code}");

    for action in list(&client.blueprint["actions"]) {
        let is_page = action["output"]["kind"] == "page";
        // A page has another way in for a single record, which knows less.
        let mut entries =
            list(&action["entries"]).iter().filter(|entry| entry["protocol"] == "rest");
        let Some(entry) =
            entries.find(|entry| !is_page || !entry["target"].as_str().unwrap().contains("{key}"))
        else {
            continue;
        };
        let path = entry["target"].as_str().unwrap().strip_prefix("/api").unwrap();
        let method = entry["method"].as_str().unwrap().to_lowercase();
        let known = &document["paths"][path][&method]["parameters"];
        let known = known.as_array().into_iter().flatten().filter(|known| known["in"] == "query");
        let inputs =
            list(&action["inputs"]).iter().filter(|_| method == "get" || method == "delete");
        let inputs = inputs.map(|input| &input["name"]);
        let shown: Vec<&Json> = list(&action["parameters"]).iter().chain(inputs).collect();
        assert_eq!(known.map(|parameter| &parameter["name"]).collect::<Vec<_>>(), shown, "{path}");
    }
}

#[test]
fn what_starts_by_itself_is_in_the_document() {
    let shop = backend::shop().unwrap();
    let client = Client { router: shop.router, blueprint: shop.studio.blueprint() };
    let trigger = |action: &str| {
        let [trigger] = list(&client.action(action)["triggers"]) else { panic!("{action}") };
        let texts = &trigger["title"]["texts"];
        [&trigger["kind"], &trigger["timezone"], &texts["ko"], &texts["zh-TW"]].map(Json::clone)
    };
    let monthly = json!(["schedule", "Asia/Seoul", "매월 1일 03:00", "每月 1 日 03:00"]);
    assert_eq!(json!(trigger("Report.close_last_month")), monthly);
    let mornings = json!(["schedule", "Asia/Seoul", "평일 07:00", "平日 07:00"]);
    assert_eq!(json!(trigger("Report.restock_plan")), mornings);
    let hourly = json!(["condition", null, "매시 정각", "每小時整點"]);
    assert_eq!(json!(trigger("Order.remind_staff")), hourly);
    let webhook = &client.action("Payment.hear_provider")["triggers"][0];
    assert_eq!(
        (&webhook["kind"], &webhook["code"]),
        (&json!("webhook"), &json!("/webhooks/stripe"))
    );
}
