//! The backend of a small shop: what it sells, who buys it, and how it gets to them.

pub mod catalog;
pub mod checkout;
pub mod delivery;
pub mod reports;
pub mod sales;
pub mod warehouse;

use ash::http::RequestExt;
use ash::prelude::*;
use ash_admin::Admin;
use ash_api::Api;
use ash_files::FileApi;
use ash_graphql::GraphQl;
use ash_jobs::Worker;
use ash_mcp::Mcp;
use ash_messages::Incoming;
use ash_realtime::Realtime;
use ash_remote::Fake;
use ash_rest::Rest;
use ash_studio::Studio;
use axum::Router;
use axum::extract::{Query as UrlQuery, Request};
use axum::http::header::{HeaderMap, HeaderValue, SET_COOKIE};
use axum::middleware::{Next, from_fn};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use catalog::{Catalog, Product};
use delivery::Delivery;
use reports::Reports;
use sales::{Customer, Sales};
use std::collections::HashMap;

/// The program does not need the studio itself, and a test not all of the rest.
#[allow(dead_code)]
pub struct Shop {
    pub router: Router,
    pub realtime: Realtime,
    pub studio: Studio,
    /// There is no real one, not even in development. It answers for as long as this is kept.
    pub carrier: Fake,
}

pub fn shop() -> Result<Shop> {
    let domains = [Catalog::domain(), Sales::domain(), Delivery::domain(), Reports::domain()];
    let api = Api::of(domains)?;
    let rest = Rest::new(api.clone()).title("Shop").servers(["/api"]);
    let graphql = GraphQl::new(api.clone())?;
    let mcp = Mcp::new(api.clone())?.name("shop");
    let realtime = Realtime::new(api.clone());
    let files = FileApi::new(api.clone());
    let studio = Studio::new(api)
        .title("Shop")
        .version(env!("CARGO_PKG_VERSION"))
        .interface("/api", &rest)
        .interface("/graphql", &graphql)
        .interface("/mcp", &mcp)
        .interface("/live", &realtime)
        .interface("/files", &files);
    let admin = Admin::new(domains)?
        .title("Shop")
        .allow(|actor| actor["role"].as_text() == Some("staff"))
        .owner(|actor| actor["owner"] == true.into())
        .people(Customer::query().filter(expr!(role == :staff)))
        .permissions_in_memory()
        .sign_in("/sign-in?as=sam")
        .sign_out("/sign-in")
        .studio(studio.clone());
    let mut router = Router::new()
        .nest("/api", rest.router())
        .nest("/graphql", graphql.router())
        .nest("/mcp", mcp.router())
        .nest("/live", realtime.router())
        .nest("/files", files.router())
        .nest_service("/admin", admin.router())
        .layer(from_fn(sign_in))
        .merge(webhooks()?)
        .route("/sign-in", get(pretend_to_sign_in));
    // The studio is in the admin pages, for those who have the section "Developer". Without such pages, it can also be alone.
    // Then everybody sees it, so only do that in development.
    router = match std::env::var("SHOP_STUDIO").as_deref() {
        Ok("alone") => router.nest_service("/studio", studio.router()),
        _ => router.route("/studio", get(async || Redirect::to("/admin/#/developer"))),
    };
    Ok(Shop { router, realtime, studio, carrier: delivery::fake_carrier() })
}

/// Runs what happens later, and at certain times. The jobs are in memory here, so they are gone when the program ends. With
/// `data_layer: Postgres`, leave out `in_memory`: then the queue is a table, see `docs/jobs.md`.
pub fn worker() -> Worker {
    Worker::new([Catalog::domain(), Sales::domain(), Reports::domain()]).in_memory()
}

/// Signs the messages of the payment provider when `STRIPE_SECRET` is not set, which is only good enough for a fake one.
pub const FAKE_SECRET: &str = "whsec_only_for_development";
/// What other systems send. Their signature says who they are.
fn webhooks() -> Result<Router> {
    let secret = std::env::var("STRIPE_SECRET").unwrap_or_else(|_| FAKE_SECRET.to_owned());
    Incoming::new([Sales::domain()]).secret("STRIPE_SECRET", &secret).router()
}

/// Who asks. **Anybody can say so here, without a password**: with the header `x-user`, or the cookie of
/// [`pretend_to_sign_in`]. A real application uses `ash-auth`, see `docs/auth.md`.
async fn sign_in(mut request: Request, next: Next) -> Response {
    if let Some(name) = user_of(request.headers()) {
        let find = move || Sales::customer_by_name(name, (), opts! { authorize: false });
        if let Ok(Ok(Some(customer))) = tokio::task::spawn_blocking(find).await {
            request.set_actor(customer);
        }
    }
    next.run(request).await
}

fn user_of(headers: &HeaderMap) -> Option<String> {
    let text = |name| headers.get(name).and_then(|value: &HeaderValue| value.to_str().ok());
    let mut cookies = text("cookie").unwrap_or_default().split("; ");
    let cookie = || cookies.find_map(|cookie| cookie.strip_prefix("shop_user="));
    text("x-user").or_else(cookie).map(str::to_owned)
}

/// `/sign-in?as=sam` makes a browser `sam`, who then gets into the pages at `/admin`, and `lee` is staff who sees less there. Without a name, it is nobody again. Only for this
/// example: it asks for no password.
async fn pretend_to_sign_in(UrlQuery(query): UrlQuery<HashMap<String, String>>) -> Response {
    let known = ["ada", "bob", "sam", "lee"]
        .into_iter()
        .find(|name| query.get("as") == Some(&(*name).into()));
    let age = if known.is_some() { 24 * 60 * 60 } else { 0 };
    let user = known.unwrap_or_default();
    let cookie = format!("shop_user={user}; Path=/; Max-Age={age}; HttpOnly; SameSite=Lax");
    ([(SET_COOKIE, cookie)], Redirect::to("/admin/")).into_response()
}

/// Something to begin with. Does nothing when it is there already.
pub fn stock_up() -> Result<()> {
    let setup = || opts! { authorize: false };
    if ash::count(Product, setup())? > 0 {
        return Ok(());
    }
    let people = [
        ("ada", "customer", "ko"),
        ("bob", "customer", "zh_TW"),
        ("sam", "staff", "en"),
        ("lee", "staff", "ko"),
    ];
    for (name, role, language) in people {
        let email = format!("{name}@example.com");
        let owner = name == "sam";
        let input = map! { name: name, email: email, role: role, language: language, owner: owner };
        ash::seed::seed(Customer, input, ())?;
    }
    let books = Catalog::add_category("Books", (), setup())?;
    let tools = Catalog::add_category("Tools", (), setup())?;
    let products = [
        ("The Art of Rust", "bk-001", "39.90", 12, &books),
        ("Ash in a Nutshell", "bk-002", "24.50", 3, &books),
        ("Cordless Drill", "tl-100", "129.00", 5, &tools),
        ("Hammer", "tl-101", "18.00", 0, &tools),
    ];
    for (name, sku, price, stock, category) in products {
        let input =
            map! { sku: sku, price: price, stock: stock, category_id: category["id"].clone() };
        Catalog::add_product(name, input, setup())?;
    }
    Ok(())
}
