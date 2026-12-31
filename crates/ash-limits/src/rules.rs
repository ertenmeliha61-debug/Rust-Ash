//! What is written in the section `limits`, and what an action does because of it.

use crate::{Lock, check};
use ash::resource::change::Change;
use ash::resource::preparation::Preparation;
use ash::resource::validation::SubjectKind;
use ash::resource::{Action, ActionType, DslEntity, DslSection};
use ash::{ActionInput, Atom, Changeset, Context, Query, Resource, Result, Subject, SubjectRef};
use ash::{Value, atom};
use sha2::{Digest, Sha256};
use std::net::IpAddr;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Rule {
    pub action: Atom,
    pub by: Vec<Atom>,
    pub kind: Kind,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    /// In seconds.
    Limit {
        to: u64,
        per: u64,
    },
    Lock {
        time: u64,
        wait: u64,
    },
}

/// The rules of an action. Limits come first: who asks too often does not get to wait for a lock.
pub(crate) fn of(section: &DslSection, action: Atom) -> Vec<Rule> {
    let limits = section.entities("limit").chain(section.entities("lock"));
    limits.filter_map(Rule::read).filter(|rule| rule.action == action).collect()
}
impl Rule {
    pub fn read(entity: &DslEntity) -> Option<Rule> {
        let options = &entity.options;
        let number = |name: &str| options.get(name)?.as_int()?.try_into().ok();
        let kind = match entity.name.as_str() {
            "limit" => Kind::Limit { to: number("to")?, per: number("per")? },
            _ => Kind::Lock { time: number("for")?, wait: number("wait")? },
        };
        let by = options.get("by").and_then(Value::as_list).unwrap_or_default();
        let by = by.iter().filter_map(Value::as_atom).collect();
        Some(Rule { action: options.get_atom("action")?, by, kind })
    }

    /// What is wrong with it.
    pub fn problem(&self, resource: Resource, action: &Action) -> Option<String> {
        let everybody = atom!("everybody");
        if self.by.contains(&everybody) && self.by.len() > 1 {
            return Some("`:everybody` can not be combined with others in `by`".to_owned());
        }
        let is_known = |name: Atom| match self.kind {
            _ if action.argument(name).is_some() => true,
            _ if has_attributes(action) && resource.attribute(name).is_some() => true,
            Kind::Limit { .. } if name == everybody => true,
            _ => matches!(name.as_str(), "actor" | "client_ip" | "tenant"),
        };
        let unknown = self.by.iter().find(|name| !is_known(**name))?;
        Some(format!(
            "`{unknown}` in `by` is no argument{} of `{}`, and none of :actor, :client_ip and :tenant",
            if has_attributes(action) { " or attribute" } else { "" },
            action.name
        ))
    }

    /// Who is counted, or what is locked.
    fn key(&self, name: &str, subject: SubjectRef<'_>) -> String {
        let by = self.by.iter().filter(|by| **by != atom!("everybody"));
        let parts: Vec<String> = by.map(|by| format!("{by}={}", value_of(*by, subject))).collect();
        match parts.is_empty() {
            true => name.to_owned(),
            // Nobody has to find names and addresses in the store.
            false => format!("{name}:{:.32}", hex(&Sha256::digest(parts.join("\0")))),
        }
    }
}
fn has_attributes(action: &Action) -> bool {
    !matches!(action.type_, ActionType::Read | ActionType::Action)
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn value_of(by: Atom, subject: SubjectRef<'_>) -> String {
    let resource = subject.resource();
    let is_input = subject.action().is_some_and(|action| {
        action.argument(by).is_some()
            || (has_attributes(action) && resource.attribute(by).is_some())
    });
    match by.as_str() {
        _ if is_input => identity(&subject.get_argument_or_attribute(by)),
        "tenant" => subject.tenant().map(identity).unwrap_or_default(),
        "actor" => match &subject.private().actor {
            Some(actor) if !actor.is_nil() => identity(actor),
            _ => format!("client {}", client(subject)),
        },
        _ => client(subject),
    }
}
/// The same for everything that is the same thing: a user stays the same when their name changes.
fn identity(value: &Value) -> String {
    match value {
        Value::Record(record) => format!("{:?} {:?}", record.resource, record.primary_key()),
        Value::Map(map) if map.has_name("id") => format!("{:?}", value.field("id")),
        Value::CiString(text) => format!("{:?}", text.as_str().to_lowercase()),
        value => format!("{value:?}"),
    }
}
/// The address of the client. One customer usually has a whole `/64` of IPv6 addresses.
fn client(subject: SubjectRef<'_>) -> String {
    let shared = subject.context().get_atom(atom!("shared")).and_then(Value::as_map);
    let ip = shared.and_then(|shared| shared.get_atom(atom!("client_ip")));
    let text = ip.map(Value::to_string).unwrap_or_default();
    match text.parse::<IpAddr>().map(|ip| ip.to_canonical()) {
        Ok(IpAddr::V6(ip)) => format!("{:?}", &ip.segments()[..4]),
        Ok(ip) => ip.to_string(),
        Err(_) => text,
    }
}

/// Goes around the transaction of an action, outside of all other hooks.
#[derive(Clone, Debug)]
pub(crate) struct Guard {
    /// `Shop.Order.place`
    name: String,
    rules: Vec<Rule>,
}
impl Guard {
    pub fn new(resource: Atom, action: Atom, rules: Vec<Rule>) -> Guard {
        Guard { name: format!("{resource}.{action}"), rules }
    }
    fn apply(&self, subject: impl Into<Subject>) -> Subject {
        let guard = self.clone();
        subject.into().around_transaction_first(move |subject, run| {
            let _locks = guard.enter(subject.as_ref())?;
            run(subject)
        })
    }
    fn enter(&self, subject: SubjectRef<'_>) -> Result<Vec<Lock>> {
        let mut locks = vec![];
        for rule in &self.rules {
            let key = rule.key(&self.name, subject);
            match rule.kind {
                Kind::Limit { to, per } => check(&key, to, Duration::from_secs(per))?,
                Kind::Lock { time, wait } => locks.push(Lock::take(
                    &key,
                    Duration::from_secs(time),
                    Duration::from_secs(wait),
                )?),
            }
        }
        Ok(locks)
    }
}
impl Change for Guard {
    fn name(&self) -> Atom {
        atom!("Ash.Limits.Guard")
    }
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        self.apply(changeset).into_changeset().expect("a hook does not change what it is")
    }
    fn atomic(
        &self,
        _: &Changeset,
        _: &Context,
    ) -> Result<ash::types::Atomic<ash::resource::change::AtomicChange>> {
        let reason =
            "it has a limit or a lock, which is for one record at a time. Use the strategy :stream";
        Ok(ash::types::Atomic::NotAtomic(reason.to_owned()))
    }
    fn temporal_safe(&self) -> bool {
        true
    }
}
impl Preparation for Guard {
    fn name(&self) -> Atom {
        atom!("Ash.Limits.Guard")
    }
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::Query, SubjectKind::ActionInput]
    }
    fn prepare(&self, query: Query, _: &Context) -> Query {
        self.apply(query).into_query().expect("a hook does not change what it is")
    }
    fn prepare_input(&self, input: ActionInput, _: &Context) -> ActionInput {
        self.apply(input).into_action_input().expect("a hook does not change what it is")
    }
    fn temporal_safe(&self) -> bool {
        true
    }
}
