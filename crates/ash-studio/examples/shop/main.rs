//! A shop with all web interfaces, and Ash Studio to look into it.
//!
//! Run it with `cargo run -p ash-studio --example shop`, and open <http://localhost:4000/sign-in?as=sam>: the admin pages, with the
//! studio as their section "Developer". `sam` owns the shop, and says there which sections others see. `lee` is staff, and only
//! has records and jobs at first. `ada` and `bob` are customers:
//!
//! ```sh
//! curl 'localhost:4000/api/products?fields=id,name,price,stock,average_rating'
//! curl localhost:4000/api/orders/actions/place -H 'x-user: ada' \
//!     --json '{"lines": [{"product_id": "..", "quantity": 2}], "card": "tok_visa"}'
//! ```
//!
//! The card `tok_declined` is refused, and `tok_flaky` only works the second time. A moment after an order, there is a receipt
//! in the folder that the program names when it starts.
//!
//! It needs no other service. With `REDIS_URL`, caches and limits are in Redis, where several servers can share them. With
//! `SHOP_WAREHOUSE_URL`, a PostgreSQL database with the tables of `backend/sql/schema.sql`, `Report.close_month` and
//! `Report.top_customers` work as well.

mod backend;

use ash_files::Disk;
use ash_messages::Folder;
use ash_redis::Redis;
use ash_server::{Server, Settings};
use std::env::{temp_dir, var};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if let Ok(url) = var("REDIS_URL") {
        ash_store::set(Redis::connect(&url)?.prefix("shop:"));
    }
    let mails = temp_dir().join("ash-shop-mails");
    ash_messages::set_mailer(Folder::new(&mails), "Shop <shop@example.com>");
    ash_files::set_storage(Disk::new(temp_dir().join("ash-shop-files")));

    let shop = backend::shop()?;
    tokio::task::spawn_blocking(backend::warehouse::start).await??;
    tokio::task::spawn_blocking(backend::stock_up).await??;
    let jobs = backend::worker().start()?;

    let address = format!("127.0.0.1:{}", var("PORT").as_deref().unwrap_or("4000"));
    println!("The shop:   http://{address}/api/products");
    println!("The admin:  http://{address}/sign-in?as=sam (or ?as=lee, who sees less)");
    println!("The studio: http://{address}/studio (a section of the admin)");
    println!("The mails:  {}", mails.display());
    let settings = Settings::from_toml(&format!("[server]\naddress = \"{address}\""))?;
    let stop = async move {
        let _ = tokio::signal::ctrl_c().await;
        shop.realtime.close().await;
    };
    let stop_jobs = move || {
        jobs.stop();
    };
    Server::new(&settings).router(shop.router).on_shutdown(stop_jobs).run_until(stop).await?;
    Ok(())
}
