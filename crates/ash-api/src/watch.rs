//! Telling a client what happens to the records that it can see.

use crate::{Api, Call, Change, Changes, ClientError, Exposed, List, Reply, Selected, Selection};
use ash::Resource;
use ash::http::RequestScope;
use ash::resource::ActionType;
use serde_json::{Map as JsonMap, Value as Json};
use std::collections::{HashMap, HashSet};
use std::time::Duration;
use tokio::time::{Instant, timeout_at};

/// Changes that come this soon after each other are read together.
const WINDOW: Duration = Duration::from_millis(50);
/// Of how many records a watch remembers that the client knows them.
const MAX_KNOWN: usize = 10_000;

/// What a client wants to hear of.
#[derive(Clone, Debug)]
pub struct Watch {
    /// Who listens. It stays the same until the end.
    pub scope: RequestScope,
    pub resource: Resource,
    /// Only records that match, as in [`List::filter`].
    pub filter: Option<Json>,
    /// Which fields to send.
    pub selection: Selection,
    /// Begin with the records that exist already, like a read with this list. Its filter is not used, but
    /// the one of the watch. No record is missed in between.
    pub snapshot: Option<List>,
    /// The primary keys of records that the client has from elsewhere, or from before it has lost its
    /// connection. It hears at once which of them are gone, and later as well. Otherwise it only hears that a
    /// record is gone when it got it from this watch.
    pub known: Vec<JsonMap<String, Json>>,
}
impl Watch {
    pub fn new(resource: impl Into<Resource>) -> Self {
        Watch {
            scope: RequestScope::default(),
            resource: resource.into(),
            filter: None,
            selection: Selection::default(),
            snapshot: None,
            known: vec![],
        }
    }
}
/// What has happened, for one client.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The records in the beginning, see [`Watch::snapshot`], and whether there are more than that.
    Snapshot {
        records: Vec<Json>,
        more: bool,
    },
    Created(Json),
    /// A record has changed. The client may not have seen it before, when it only matches now.
    Updated(Json),
    /// A record that the client knows was destroyed, does not match any more, or may not be seen by the
    /// client any more. This is its primary key.
    Gone(Json),
    /// There were too many changes to tell all of them. What the client knows may be out of date.
    Missed,
}

/// The events of a [`Watch`].
pub struct Watching {
    api: Api,
    exposed: Exposed,
    action: String,
    watch: Watch,
    changes: Changes,
    known: HashSet<String>,
    /// What was not read yet, and whether it was created. In the order in which it has happened.
    pending: Vec<(JsonMap<String, Json>, bool)>,
    has_begun: bool,
}

impl Api {
    /// Follows the changes of a resource, which has to be exposed with a primary read action.
    ///
    /// Each changed record is read again as the one who listens, so that policies decide who gets to know
    /// of it, and what of it. When one was destroyed, or is out of sight, only those are told who knew it.
    pub fn watch(&self, watch: Watch) -> Result<Watching, ClientError> {
        let exposed = self.of_resource(watch.resource).ok_or_else(ClientError::not_found)?.clone();
        let action = exposed.primary(ActionType::Read).ok_or_else(ClientError::not_found)?;
        let action = action.name.to_string();
        // Before anything else, so that nothing is missed.
        let changes = crate::changes();
        // Mistakes are reported now, and not when something happens.
        self.check_size(&watch.selection)?;
        self.wanted(&exposed, &watch.selection)?;
        let filter = List { filter: watch.filter.clone(), ..Default::default() };
        let query = self.narrow(ash::Query::new(exposed.resource), &exposed, &filter)?;
        if let Some(error) = query.to_error() {
            return Err(error.into());
        }
        Ok(Watching {
            api: self.clone(),
            exposed,
            action,
            watch,
            changes,
            known: HashSet::new(),
            pending: vec![],
            has_begun: false,
        })
    }
}
impl Watching {
    /// Waits for the next events. An error is about reading the records, for example because the actor is
    /// not allowed to do that at all. Nothing is lost when the future is dropped before it is done.
    pub async fn next(&mut self) -> Result<Vec<Event>, ClientError> {
        if !self.has_begun {
            let events = self.begin().await?;
            self.has_begun = true;
            if !events.is_empty() {
                return Ok(events);
            }
        }
        loop {
            if self.pending.is_empty() {
                match self.changes.next().await {
                    Some(change) => self.note(&change),
                    None => return Ok(vec![Event::Missed]),
                }
                continue;
            }
            let end = Instant::now() + WINDOW;
            while self.pending.len() < self.api.limits().max_page_size {
                match timeout_at(end, self.changes.next()).await {
                    Ok(Some(change)) => self.note(&change),
                    Ok(None) => {
                        self.pending.clear();
                        return Ok(vec![Event::Missed]);
                    }
                    Err(_) => break,
                }
            }
            let events = self.look().await?;
            if !events.is_empty() {
                return Ok(events);
            }
        }
    }
    async fn begin(&mut self) -> Result<Vec<Event>, ClientError> {
        let mut events = vec![];
        for keys in self.watch.known.chunks(self.api.limits().max_page_size) {
            // Whoever names a record has not shown yet that it may be seen.
            let list = List { keys: keys.to_vec(), ..Default::default() };
            let found: HashSet<String> =
                self.read(list).await?.0.iter().filter_map(|record| self.name(record)).collect();
            for key in keys.iter().cloned().map(Json::Object) {
                match self.name(&key) {
                    Some(name) if found.contains(&name) => drop(self.known.insert(name)),
                    _ => events.push(Event::Gone(key)),
                }
            }
        }
        if let Some(list) = self.watch.snapshot.clone() {
            let (records, more) = self.read(list).await?;
            records.iter().for_each(|record| self.remember(record));
            let records = records.into_iter().map(|record| self.visible(record)).collect();
            events.push(Event::Snapshot { records, more });
        }
        Ok(events)
    }
    fn note(&mut self, change: &Change) {
        let is_shared = self.exposed.shape.multitenancy.is_none();
        if change.resource != self.exposed.resource
            || !is_shared && change.tenant.is_some() && change.tenant != self.watch.scope.tenant
        {
            return;
        }
        let was_created = change.type_ == ActionType::Create;
        match self.pending.iter_mut().find(|(key, _)| *key == change.key) {
            Some((_, created)) => *created |= was_created,
            None => self.pending.push((change.key.clone(), was_created)),
        }
    }
    /// Reads what has changed, and compares it with what the client knows.
    async fn look(&mut self) -> Result<Vec<Event>, ClientError> {
        let keys: Vec<_> = self.pending.iter().map(|(key, _)| key.clone()).collect();
        let mut found: HashMap<String, Json> = HashMap::new();
        for keys in keys.chunks(self.api.limits().max_page_size) {
            for record in self.read(List { keys: keys.to_vec(), ..Default::default() }).await?.0 {
                found.extend(self.name(&record).map(|name| (name, record)));
            }
        }
        let mut events = vec![];
        for (key, was_created) in std::mem::take(&mut self.pending) {
            let key = Json::Object(key);
            let Some(name) = self.name(&key) else { continue };
            match found.remove(&name) {
                Some(record) => {
                    self.remember(&record);
                    let record = self.visible(record);
                    let event = if was_created { Event::Created } else { Event::Updated };
                    events.push(event(record));
                }
                None if self.known.remove(&name) => events.push(Event::Gone(key)),
                None => {}
            }
        }
        Ok(events)
    }
    /// The records, and whether there are more.
    async fn read(&self, list: List) -> Result<(Vec<Json>, bool), ClientError> {
        let limit = list.limit.or((!list.keys.is_empty()).then_some(list.keys.len()));
        let mut call = Call::new(self.exposed.resource, self.action.clone());
        call.scope = self.watch.scope.clone();
        call.list = List { filter: self.watch.filter.clone(), limit, ..list };
        call.selection = self.watch.selection.clone();
        if !call.selection.is_empty() {
            for (index, name) in self.exposed.shape.primary_key.iter().enumerate() {
                let alias = Some(format!("{KEY}{index}"));
                call.selection.0.push(Selected { alias, ..Selected::new(name.as_str()) });
            }
        }
        match self.api.call(call).await? {
            Reply::Page(page) => Ok((page.records, page.more)),
            reply => Ok((vec![reply.into_json()], false)),
        }
    }
    /// The primary key of what [`read`](Self::read) or a change has.
    fn name(&self, record: &Json) -> Option<String> {
        let names = self.exposed.shape.primary_key.iter().enumerate();
        let values = names.map(|(index, name)| {
            record.get(format!("{KEY}{index}")).or_else(|| record.get(name.as_str())).cloned()
        });
        values.collect::<Option<Vec<Json>>>().map(|values| Json::from(values).to_string())
    }
    fn remember(&mut self, record: &Json) {
        if self.known.len() < MAX_KNOWN {
            self.known.extend(self.name(record));
        }
    }
    /// Without the primary key that nobody has asked for.
    fn visible(&self, mut record: Json) -> Json {
        if let Json::Object(fields) = &mut record {
            fields.retain(|name, _| !name.starts_with(KEY));
        }
        record
    }
}
/// The primary key is also read under this name, since the client may not want it, or use its name for
/// something else.
const KEY: &str = "\0key";
