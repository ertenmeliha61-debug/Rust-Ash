//! Finding users, and saying which one it is.

use crate::options::{CONFIRMED, HASH, Options};
use crate::password;
use ash::value::{NotLoaded, NotLoadedType};
use ash::{Atom, Keyword, Map, Opts, Query, Record, Resource, Result, Value};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Which user something belongs to, wherever it is stored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Owner {
    /// The name of the resource.
    pub resource: String,
    /// The primary key as JSON.
    pub key: String,
}
impl Owner {
    pub fn of(user: &Record) -> Owner {
        let key = Value::map(user.primary_key()).to_json();
        Owner { resource: user.resource.name().to_string(), key: key.to_string() }
    }
    /// The actor, when it is a user who can sign in.
    pub fn of_actor(actor: &Value) -> Option<Owner> {
        match actor {
            Value::Record(user) if user.resource.section("auth").is_some() => Some(Owner::of(user)),
            _ => None,
        }
    }
    pub fn find(&self, resource: Resource, options: &Options) -> Result<Option<Account>> {
        if self.resource != resource.name().as_str() {
            return Ok(None);
        }
        let Ok(key) = serde_json::from_str::<serde_json::Value>(&self.key) else { return Ok(None) };
        let user = ash::get_optional(resource, Value::from(key), options.reading())?;
        Ok(user.map(Account::new))
    }
}

/// A user together with what nobody else may see. The record does not have it, because it goes to all actions as the actor.
pub(crate) struct Account {
    pub user: Record,
    pub hash: Option<String>,
    /// Whether it is known that the address belongs to the user.
    pub is_confirmed: bool,
}
impl Account {
    fn new(mut user: Record) -> Account {
        let options = Options::of(user.resource);
        let text = |name: &str| user.value(name).as_text().map(str::to_owned);
        let (hash, confirmed) = (text(HASH), text(CONFIRMED));
        let address = options.map(|options| normal(&user.value(options.identity)));
        let is_confirmed = confirmed.is_some() && confirmed == address;
        for name in [HASH, CONFIRMED] {
            if user.resource.attribute(name).is_some() {
                let resource = Some(user.resource);
                let kind = NotLoadedType::Attribute;
                let hidden = NotLoaded { field: Atom::new(name), kind, resource };
                user.put(name, Value::NotLoaded(Arc::new(hidden)));
            }
        }
        Account { user, hash, is_confirmed }
    }
    pub fn owner(&self) -> Owner {
        Owner::of(&self.user)
    }
    pub fn stamp(&self) -> String {
        password::stamp(self.hash.as_deref())
    }
}

/// The same for all ways to write an address.
pub(crate) fn normal(address: &Value) -> String {
    address.to_string().trim().to_lowercase()
}

impl Options {
    fn reading(&self) -> Opts {
        let hidden: Vec<&str> = match self.password {
            Some(_) => vec![HASH, CONFIRMED],
            None => vec![CONFIRMED],
        };
        let mut opts = Opts::new().authorize(false).load(hidden);
        opts.action = self.read_action;
        opts
    }
    pub fn find(&self, resource: Resource, address: &Value) -> Result<Option<Account>> {
        if address.is_nil() {
            return Ok(None);
        }
        let filter = Keyword::new().with(self.identity, address.clone());
        let user = ash::read_one(Query::new(resource).filter(filter), self.reading())?;
        Ok(user.map(Account::new))
    }
}

/// What a middleware knows about the request, for limits and the like.
pub(crate) fn shared(context: &Map, name: &str) -> Option<String> {
    let shared = context.get_atom("shared")?.as_map()?;
    shared.get_atom(Atom::new(name))?.as_text().map(str::to_owned)
}
