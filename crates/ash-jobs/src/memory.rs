//! Jobs that are only in the memory of this process, for development and tests.

use crate::entry::{Entry, KeyUntil, State, now};
use crate::store::{BELL, Group, SharedStore, Store, after};
use ash::notifier::{Notification, Notifier};
use ash::prelude::*;
use ash::{UtcDateTime, Value};
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

/// All queues in memory are the same one, so that a job can be added before there is a worker.
pub(crate) fn store() -> SharedStore {
    static STORE: LazyLock<SharedStore> = LazyLock::new(|| Arc::new(InMemory));
    STORE.clone()
}
struct InMemory;
/// The ids begin with the time, so older ones come first.
static ENTRIES: Mutex<BTreeMap<String, Entry>> = Mutex::new(BTreeMap::new());

fn with_key(entries: &BTreeMap<String, Entry>, key: Option<&String>) -> Option<String> {
    let key = key?;
    entries.values().find(|other| other.unique_key.as_ref() == Some(key)).map(|e| e.id.clone())
}
impl Store for InMemory {
    fn add(&self, entry: Entry) -> Result<String> {
        if let Some(id) = with_key(&ENTRIES.lock(), entry.unique_key.as_ref()) {
            return Ok(id);
        }
        let id = entry.id.clone();
        // Notifications are only sent when the transaction around this has succeeded.
        let input = map! { entry: Value::opaque(entry) };
        ash::create_input(Announcement, input, opts! { authorize: false })?;
        Ok(id)
    }
    fn take(&self, worker: &str, resources: &[Atom], lease: Duration) -> Result<Option<Entry>> {
        let now = now();
        let mut entries = ENTRIES.lock();
        let is_due = |entry: &&mut Entry| {
            let is_abandoned = entry.lease_until.is_some_and(|until| until < now);
            resources.contains(&entry.resource)
                && match entry.state {
                    State::Waiting => entry.run_at <= now,
                    State::Running => is_abandoned,
                    _ => false,
                }
        };
        let due = entries.values_mut().filter(is_due);
        let Some(entry) = due.min_by_key(|entry| (-i64::from(entry.priority), entry.run_at)) else {
            return Ok(None);
        };
        entry.state = State::Running;
        entry.attempts += 1;
        entry.worker = Some(worker.to_owned());
        entry.started_at = Some(now);
        entry.lease_until = Some(after(now, lease));
        if entry.key_until == KeyUntil::Start {
            entry.unique_key = None;
        }
        Ok(Some(entry.clone()))
    }
    fn renew(&self, worker: &str, lease: Duration) -> Result<()> {
        let until = after(now(), lease);
        let is_ours = |entry: &&mut Entry| {
            entry.state == State::Running && entry.worker.as_deref() == Some(worker)
        };
        let mut entries = ENTRIES.lock();
        entries.values_mut().filter(is_ours).for_each(|entry| entry.lease_until = Some(until));
        Ok(())
    }
    fn finish(&self, done: &Entry) -> Result<bool> {
        let mut entries = ENTRIES.lock();
        let is_ours = |entry: &&mut Entry| {
            entry.state == State::Running
                && entry.worker == done.worker
                && entry.attempts == done.attempts
        };
        let Some(entry) = entries.get_mut(&done.id).filter(is_ours) else { return Ok(false) };
        *entry = Entry { worker: None, lease_until: None, ..done.clone() };
        Ok(true)
    }
    fn retry(&self, id: &str) -> Result<bool> {
        let mut entries = ENTRIES.lock();
        let entry = entries.get_mut(id).filter(|entry| entry.state == State::Dead);
        let Some(entry) = entry else { return Ok(false) };
        entry.state = State::Waiting;
        entry.attempts = 0;
        entry.run_at = now();
        entry.finished_at = None;
        BELL.ring();
        Ok(true)
    }
    fn cancel(&self, id: &str) -> Result<bool> {
        let mut entries = ENTRIES.lock();
        let entry = entries.get_mut(id).filter(|entry| entry.state == State::Waiting);
        let Some(entry) = entry else { return Ok(false) };
        entry.state = State::Cancelled;
        entry.finished_at = Some(now());
        if entry.key_until != KeyUntil::Deletion {
            entry.unique_key = None;
        }
        Ok(true)
    }
    fn dead(&self) -> Result<Vec<Entry>> {
        let entries = ENTRIES.lock();
        Ok(entries.values().rev().filter(|entry| entry.state == State::Dead).cloned().collect())
    }
    fn is_busy(&self, prefix: &str) -> Result<bool> {
        let is_busy = |entry: &Entry| {
            matches!(entry.state, State::Waiting | State::Running)
                && entry.unique_key.as_ref().is_some_and(|key| key.starts_with(prefix))
        };
        Ok(ENTRIES.lock().values().any(is_busy))
    }
    fn clean(&self, before: UtcDateTime) -> Result<()> {
        let is_old = |entry: &Entry| entry.finished_at.is_some_and(|finished| finished < before);
        ENTRIES.lock().retain(|_, entry| !is_old(entry));
        Ok(())
    }
    fn groups(&self) -> Result<Vec<Group>> {
        let mut groups: Vec<Group> = vec![];
        for entry in ENTRIES.lock().values() {
            let is_same = |group: &Group| {
                (group.resource, group.action, group.trigger)
                    == (entry.resource, entry.action, entry.trigger)
            };
            let index = groups.iter().position(is_same).unwrap_or_else(|| {
                groups.push(Group {
                    resource: entry.resource,
                    action: entry.action,
                    trigger: entry.trigger,
                    waiting: 0,
                    running: 0,
                    dead: 0,
                    next: None,
                    last: None,
                });
                groups.len() - 1
            });
            let group = &mut groups[index];
            match entry.state {
                State::Waiting => {
                    group.waiting += 1;
                    group.next = Some(group.next.map_or(entry.run_at, |n| n.min(entry.run_at)));
                }
                State::Running => group.running += 1,
                State::Dead => group.dead += 1,
                State::Done | State::Cancelled => {}
            }
            let last = group.last.as_ref().and_then(|last| last.started_at);
            if entry.started_at > last {
                group.last = Some(entry.clone());
            }
        }
        Ok(groups)
    }
}

resource! {
    /// Something to add to the queue once the transaction is done. It is not stored.
    pub Announcement, domain: InMemoryQueue, notifiers: [Announced];
    resource {
        labels [ko: "추가할 작업", ja: "追加するジョブ", en: "Job to add", zh_TW: "待加入的背景工作",
            zh_CN: "待添加的后台任务"]
    }
    attributes {
        uuid_primary_key :id
        attribute :entry, :term, labels: [ko: "작업", ja: "ジョブ", en: "Job", zh_TW: "背景工作", zh_CN: "后台任务"]
    }
    actions {
        create :announce {
            primary? true
            labels [ko: "작업 추가", ja: "ジョブを追加", en: "Add a job", zh_TW: "加入背景工作", zh_CN: "添加后台任务"]
            accept [:entry]
        }
    }
}
domain! {
    pub InMemoryQueue;
    domain {
        labels [ko: "메모리 작업 대기열", ja: "メモリ内のジョブキュー", en: "Job queue in memory",
            zh_TW: "記憶體中的背景工作佇列", zh_CN: "内存中的后台任务队列"]
    }
    resources { resource Announcement }
}
struct Announced;
impl Notifier for Announced {
    fn notify(&self, notification: &Notification) {
        let entry = notification.data.as_ref().map(|data| data.value("entry"));
        let Some(Value::Opaque(entry)) = entry else { return };
        let Some(entry) = entry.downcast_ref::<Entry>() else { return };
        let mut entries = ENTRIES.lock();
        if with_key(&entries, entry.unique_key.as_ref()).is_none() {
            entries.insert(entry.id.clone(), entry.clone());
        }
        drop(entries);
        BELL.ring();
    }
}
