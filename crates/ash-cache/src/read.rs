//! The reads of resources.

use crate::bytes::{Reason, records_from_bytes, records_to_bytes};
use crate::flight::{Flights, Turn};
use crate::key::{Key, sensitive_field};
use crate::{Rule, is_cached, kept, rules};
use ash::config::{LogLevel, log};
use ash::data_layer::DlResult;
use ash::data_layer::cache::{FinalRead, ReadCache, listen};
use ash::{Atom, Record, Resource, atom, process};
use ash_store::Store;
use parking_lot::{Mutex, RwLock};
use std::collections::HashSet;
use std::sync::LazyLock;

static FLIGHTS: LazyLock<Flights<Vec<Record>>> = LazyLock::new(Flights::new);
/// The resources without the extension that were used in a read of this process.
static USED: LazyLock<RwLock<HashSet<Resource>>> = LazyLock::new(RwLock::default);

pub(crate) struct Cache;
impl ReadCache for Cache {
    fn name(&self) -> Atom {
        atom!("Ash.Cache")
    }
    fn read(
        &self,
        read: FinalRead<'_>,
        run: Box<dyn FnOnce() -> DlResult<Vec<Record>> + '_>,
    ) -> DlResult<Vec<Record>> {
        let query = read.query;
        let action = query.action.as_ref().map(|action| action.name);
        let Some(rule) = rules(query.resource).find(|rule| Some(rule.action) == action) else {
            return run();
        };
        // Ash wants to have the latest records for what it does itself, such as an update. In a transaction, nobody
        // else can see what was written, and this read may not see what others have.
        if process::in_transaction() || query.lock.is_some() || query.private.internal {
            return run();
        }
        let Some(store) = kept::store() else { return run() };
        let key = match key(read, &rule, &*store) {
            Ok(Some(key)) => key,
            Ok(None) => return run(),
            Err(reason) => {
                say(query.resource, rule.action, reason);
                return run();
            }
        };
        let turn = match FLIGHTS.join(&key) {
            Turn::First(turn) => turn,
            Turn::Done(records) => return Ok(records),
            Turn::Alone => return run(),
        };
        let found = kept::works(store.get(&key)).flatten();
        if let Some(records) = found.and_then(|bytes| records_from_bytes(&bytes)) {
            turn.finish(&records);
            return Ok(records);
        }
        let records = run()?;
        match to_keep(&records, &rule) {
            // It may have stopped to work in the meantime.
            Ok(bytes) => {
                kept::store().and_then(|store| kept::works(store.put(&key, &bytes, rule.ttl)));
            }
            Err(reason) => say(query.resource, rule.action, reason),
        }
        turn.finish(&records);
        Ok(records)
    }
    fn written(&self, resource: Resource) {
        if is_cached(resource) || USED.read().contains(&resource) {
            kept::end_generation(generation_key(resource));
        }
    }
}

fn generation_key(resource: Resource) -> String {
    format!("cache:generation:{}", resource.name())
}
/// The key with the generations of now, before anything is read. So what is read before a write is never found after
/// it.
fn key(read: FinalRead<'_>, rule: &Rule, store: &dyn Store) -> Result<Option<String>, Reason> {
    let is_shared = store.name() != "memory";
    if is_shared
        && !rule.sensitive
        && let Some(name) = sensitive_field(read)
    {
        return Err(format!(
            "`{name}` is sensitive, and would be kept in {}. Do not select it, or allow it with \
             `sensitive?: true`",
            store.name()
        )
        .into());
    }
    let key = Key::of(read)?;
    let others: Vec<Resource> = key.uses.iter().copied().filter(|used| !is_cached(*used)).collect();
    if let Some(other) = others.first() {
        if is_shared {
            return Err(format!(
                "it uses {other:?}, and other servers do not say when that changes. Add \
                 `extensions: [Cached]` to it"
            )
            .into());
        }
        listen(&Cache);
        USED.write().extend(others);
    }
    let names: Vec<String> = key.uses.iter().map(|used| generation_key(*used)).collect();
    let generations = kept::generations(store, &names);
    Ok(generations.map(|generations| format!("cache:read:{}", key.with_generations(&generations))))
}
fn to_keep(records: &[Record], rule: &Rule) -> Result<Vec<u8>, Reason> {
    let bytes = records_to_bytes(records)?;
    match bytes.len() > rule.max_size {
        true => Err("a result is larger than its `max_size`".into()),
        false => Ok(bytes),
    }
}

/// Says why an action is not cached, once for each reason.
fn say(resource: Resource, action: Atom, reason: Reason) {
    static SAID: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Mutex::default);
    let message = format!("{resource:?}.{action} is not always cached: {reason}");
    let mut said = SAID.lock();
    if said.len() < 1_000 && said.insert(message.clone()) {
        drop(said);
        log(LogLevel::Warn, &message);
    }
}
