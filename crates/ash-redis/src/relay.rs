//! The changes of records, from server to server.

use crate::Redis;
use ash::config::{LogLevel, log};
use ash::{AshError, Result};
use redis::{Commands, RedisResult};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;
use std::time::Duration;

/// How many changes can wait until they are sent.
const CAPACITY: usize = 10_000;
const PAUSE: Duration = Duration::from_secs(1);
/// After so much silence, look whether the connection still works.
const SILENCE: Duration = Duration::from_secs(20);
/// What is sent when changes could not be.
const MISSED: &str = "missed";

struct Outbox {
    changes: SyncSender<String>,
    lost: Arc<AtomicBool>,
}
impl ash_api::Relay for Outbox {
    fn send(&self, message: String) {
        if self.changes.try_send(message).is_err() && !self.lost.swap(true, Ordering::SeqCst) {
            log(LogLevel::Error, "other servers do not hear of some changes, there are too many");
        }
    }
}

pub(crate) fn start(redis: &Redis) -> Result<()> {
    let (changes, waiting) = sync_channel(CAPACITY);
    let lost = Arc::new(AtomicBool::new(false));
    ash_api::set_relay(Outbox { changes, lost: lost.clone() })?;
    let channel = redis.key("changes");
    let (sender, receiver) = ((redis.clone(), channel.clone()), (redis.clone(), channel));
    let spawn = |name: &str, run: Box<dyn FnOnce() + Send>| {
        let thread = thread::Builder::new().name(name.to_owned()).spawn(run);
        thread.map(drop).map_err(|error| AshError::unknown(format!("no thread: {error}")))
    };
    spawn("ash-redis-send", Box::new(move || send(&sender.0, &sender.1, &waiting, &lost)))?;
    spawn("ash-redis-receive", Box::new(move || receive(&receiver.0, &receiver.1)))
}

fn send(redis: &Redis, channel: &str, waiting: &Receiver<String>, lost: &AtomicBool) {
    let publish = |message: &str| redis.run(|redis| redis.publish::<_, _, ()>(channel, message));
    for change in waiting {
        let mut message = change.as_str();
        if lost.swap(false, Ordering::SeqCst) {
            message = MISSED;
        }
        while let Err(error) = publish(message) {
            if message != MISSED {
                let error = format!("other servers do not hear of changes at the moment: {error}");
                log(LogLevel::Error, &error);
            }
            // Nobody knows whether it has arrived. Everybody looks again then.
            message = MISSED;
            thread::sleep(PAUSE);
        }
    }
}

fn receive(redis: &Redis, channel: &str) {
    let mut works = true;
    loop {
        if let Err(error) = listen(redis, channel, &mut works)
            && std::mem::replace(&mut works, false)
        {
            let error = redis.server.failed(error);
            log(
                LogLevel::Error,
                &format!("does not hear of the changes of other servers: {error}"),
            );
        }
        thread::sleep(PAUSE);
    }
}
/// Only returns with an error.
fn listen(redis: &Redis, channel: &str, works: &mut bool) -> RedisResult<()> {
    let mut connection = redis.server.open()?;
    connection.set_read_timeout(Some(SILENCE))?;
    let mut messages = connection.as_pubsub();
    messages.subscribe(channel)?;
    *works = true;
    // What the others did while there was no connection is lost, so clients have to know.
    ash_api::missed();
    loop {
        let message: String = match messages.get_message() {
            Ok(message) => message.get_payload()?,
            Err(error) if error.is_timeout() => {
                messages.ping::<()>()?;
                continue;
            }
            Err(error) => return Err(error),
        };
        if message == MISSED {
            ash_api::missed();
        } else if let Err(error) = ash_api::receive(&message) {
            // For example a resource that only a newer version of the application has.
            log(LogLevel::Warn, &format!("a change of another server was ignored: {error}"));
        }
    }
}
