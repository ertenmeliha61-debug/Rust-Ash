//! Tests against a real server. They need its URL in the environment variable `ASH_REDIS_URL`, and pass without
//! doing anything when it is not set.

use ash::data_layer::ets::Ets;
use ash::prelude::*;
use ash_api::Expose;
use ash_redis::Redis;
use ash_store::Store;
use redis::Commands;
use std::time::Duration;

resource! {
    pub Ticket, domain: Support, data_layer: Ets, extensions: [Expose];
    api { actions [:read, :create]  name "tickets" }
    attributes {
        uuid_primary_key :id
        attribute :subject, :string, public?: true
    }
    actions { defaults [:read, create: :*] }
}
domain! { pub Support; resources { resource Ticket } }

fn url() -> Option<String> {
    let url = std::env::var("ASH_REDIS_URL").ok();
    if url.is_none() {
        println!("ASH_REDIS_URL is not set");
    }
    url
}

#[test]
fn it_is_a_store() {
    let Some(url) = url() else { return };
    let redis = Redis::connect(&url).unwrap().prefix("ash-redis*:");
    ash_store::check_store(&redis);

    // Removing everything of one application leaves the others alone, also when the prefix looks like a pattern.
    let other = Redis::connect(&url).unwrap().prefix("ash-redis-other:");
    let minute = Duration::from_secs(60);
    redis.put("a", b"1", minute).unwrap();
    other.put("a", b"2", minute).unwrap();
    redis.remove_all("").unwrap();
    assert_eq!(redis.get("a").unwrap(), None);
    assert_eq!(other.get("a").unwrap().as_deref(), Some(b"2".as_slice()));
    assert!(other.remove("a").unwrap());
}

#[test]
fn changes_go_from_server_to_server() {
    let Some(url) = url() else { return };
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let mut changes = ash_api::changes();
    let mut next = || {
        let next = async { tokio::time::timeout(Duration::from_secs(10), changes.next()).await };
        runtime.block_on(next).expect("nothing has arrived")
    };
    let redis = Redis::connect(&url).unwrap().prefix("ash-redis-relay:");
    redis.relay_changes().unwrap();
    // It is connected now, and nobody knows what has happened before.
    assert_eq!(next(), None);
    assert!(redis.relay_changes().is_err());

    // The other server.
    let mut other = redis::Client::open(url).unwrap().get_connection().unwrap();
    other.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut messages = other.as_pubsub();
    messages.subscribe("ash-redis-relay:changes").unwrap();

    let ticket = ash::create_input(Ticket, map! { subject: "Printer" }, ()).unwrap();
    let id = ticket["id"].to_string();
    assert_eq!(next().unwrap().key["id"], id);
    let sent: String = messages.get_message().unwrap().get_payload().unwrap();
    drop(messages);

    // Its own message is left out, and the one of another server is not.
    let mut message: serde_json::Value = serde_json::from_str(&sent).unwrap();
    message["origin"] = "another server".into();
    let () = other.publish("ash-redis-relay:changes", message.to_string()).unwrap();
    let change = next().unwrap();
    assert_eq!((change.resource, &change.key["id"]), (Ticket::resource(), &id.into()));
}
