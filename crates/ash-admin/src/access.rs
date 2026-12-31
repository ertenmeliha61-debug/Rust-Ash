//! Who may see which section. It is found out anew for each request, so what was taken away is gone at once.

use crate::permission::MemoryPermission;
use crate::{Actor, Admin};
use ash::http::RequestScope;
use ash::prelude::*;
use ash::{Map, UtcDateTime};
use ash_api::{ClientError, Problem, Status};
use std::collections::BTreeSet;

/// A part of the pages that owners can give to others, see [`Admin::owner`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Section {
    /// The records of the resources, with their actions. The policies decide about the rest.
    Records,
    /// What runs in the background, with the buttons to try again, to cancel and to run now.
    Jobs,
    /// How everything works: Ash Studio, see `Admin::studio`.
    Developer,
}
impl Section {
    pub(crate) const ALL: [Section; 3] = [Section::Records, Section::Jobs, Section::Developer];
    pub fn as_str(self) -> &'static str {
        match self {
            Section::Records => "records",
            Section::Jobs => "jobs",
            Section::Developer => "developer",
        }
    }
    pub(crate) fn parse(name: &str) -> Option<Section> {
        Section::ALL.into_iter().find(|section| section.as_str() == name)
    }
}
pub(crate) type Sections = BTreeSet<Section>;

/// What a request is for.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Need {
    /// Anybody who gets in.
    Entry,
    Section(Section),
    Owner,
}
/// What the person who asks has.
#[derive(Clone, Debug)]
pub(crate) struct Access {
    pub actor: Actor,
    pub is_owner: bool,
    pub sections: Sections,
}

/// Whether somebody may do that. Everything that the pages send goes through this.
pub(crate) fn check(
    admin: &Admin,
    scope: &RequestScope,
    need: Need,
) -> Result<Access, ClientError> {
    let Some(actor) = scope.actor.clone().filter(|actor| !actor.is_nil()) else {
        let problem = Problem::new("unauthenticated", "sign in first");
        return Err(ClientError::new(Status::Unauthenticated, problem));
    };
    let actor = Actor(actor);
    let forbidden =
        |code, message: &str| Err(ClientError::new(Status::Forbidden, Problem::new(code, message)));
    if !admin.allow.as_ref().is_some_and(|allow| allow(&actor)) {
        return forbidden("not_staff", "this account can not use these pages");
    }
    let is_owner = is_owner(admin, &actor);
    let sections = match is_owner {
        true => admin.available(),
        false => {
            let person = Person::of(admin, &actor);
            // Without owners, nobody could have given anything.
            let given =
                person.filter(|_| admin.owner.is_some()).map(|person| stored(admin, &person));
            let given = given.transpose().map_err(unavailable)?.flatten();
            sections_of(admin, &actor, given.as_ref())
        }
    };
    let access = Access { actor, is_owner, sections };
    match need {
        Need::Section(section) if !access.sections.contains(&section) => {
            forbidden("no_section", "this account has no access to this section")
        }
        Need::Owner if !is_owner => forbidden("not_owner", "only owners can do that"),
        _ => Ok(access),
    }
}
pub(crate) fn unavailable(error: AshError) -> ClientError {
    let message = format!("the permissions of the admin pages can not be read: {error}");
    ash::config::log(ash::config::LogLevel::Error, &message);
    let message = "the permissions can not be read";
    ClientError::new(Status::Unavailable, Problem::new("unavailable", message))
}
pub(crate) fn is_owner(admin: &Admin, actor: &Actor) -> bool {
    admin.owner.as_ref().is_some_and(|owner| owner(actor))
}
/// Whether the code of the application gives them the section for developers, whatever an owner says.
pub(crate) fn is_developer(admin: &Admin, actor: &Actor) -> bool {
    admin.developers.as_ref().is_some_and(|developers| developers(actor))
        && admin.available().contains(&Section::Developer)
}
/// What somebody has who is no owner: what they were given, or else the default.
pub(crate) fn sections_of(admin: &Admin, actor: &Actor, given: Option<&Given>) -> Sections {
    let mut sections = given.map_or_else(|| admin.defaults(), |given| given.sections.clone());
    if is_developer(admin, actor) {
        sections.insert(Section::Developer);
    }
    let available = admin.available();
    sections.retain(|section| available.contains(section));
    sections
}

/// Who somebody is, as it is stored.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Person {
    pub resource: String,
    pub key: String,
}
impl Person {
    pub fn of(admin: &Admin, actor: &Actor) -> Option<Person> {
        if let Some(record) = actor.record() {
            return Some(Person::of_record(record));
        }
        // What is known from a token, for example. It is about the same people when it has their key.
        let resource = admin.people.as_ref()?.resource;
        let map = actor.value().as_map()?;
        let pair = |name: &Atom| {
            let value = map.get_name(*name).filter(|value| !value.is_nil())?;
            Some((Value::Atom(*name), value.clone()))
        };
        let key: Option<Map> = resource.primary_key().iter().map(pair).collect();
        Some(Person { resource: resource.name().to_string(), key: key_text(&key?) })
    }
    pub fn of_record(record: &Record) -> Person {
        let resource = record.resource.name().to_string();
        Person { resource, key: key_text(&record.primary_key()) }
    }
}
/// The primary key as a text. When it has several attributes, it is a JSON object.
fn key_text(key: &Map) -> String {
    let mut values = key.values();
    match (values.next(), values.next()) {
        (Some(value), None) => value.to_string(),
        _ => Value::map(key.clone()).to_json().to_string(),
    }
}

/// What an owner has given to somebody.
#[derive(Clone, Debug)]
pub(crate) struct Given {
    pub sections: Sections,
    pub by: Option<String>,
    pub at: Value,
}
fn system() -> Opts {
    opts! { authorize: false }
}
/// Where it is stored: in the database, or in memory.
fn resource(admin: &Admin) -> Resource {
    #[cfg(feature = "postgres")]
    if !admin.permissions_in_memory {
        return crate::permission::Permission::resource();
    }
    let _ = admin;
    MemoryPermission::resource()
}
fn record_of(admin: &Admin, person: &Person) -> ash::Result<Option<Record>> {
    let query = Query::new(resource(admin)).filter(map! {
        person_resource: person.resource.as_str(), person_key: person.key.as_str(),
    });
    ash::read_one(query, system())
}
pub(crate) fn stored(admin: &Admin, person: &Person) -> ash::Result<Option<Given>> {
    let record = record_of(admin, person)?;
    Ok(record.map(|record| {
        let sections = record.value("sections");
        // A section that this program does not know was given by a newer one.
        let sections = sections.as_list().unwrap_or_default().iter();
        Given {
            sections: sections.filter_map(|name| Section::parse(name.as_text()?)).collect(),
            by: record.value("given_by_name").as_text().map(str::to_owned),
            at: record.value("given_at"),
        }
    }))
}
/// Gives these sections and no others, or what everybody has.
pub(crate) fn give(
    admin: &Admin,
    person: &Person,
    sections: Option<&Sections>,
    by: &Actor,
) -> ash::Result<()> {
    let Some(sections) = sections else {
        if let Some(record) = record_of(admin, person)? {
            let changeset = Changeset::for_destroy(&record, "take_back", Map::new(), system());
            ash::destroy(changeset, system())?;
        }
        return Ok(());
    };
    let giver = Person::of(admin, by);
    let names = Value::list(sections.iter().map(|section| Value::from(section.as_str())));
    let input = map! {
        person_resource: person.resource.as_str(),
        person_key: person.key.as_str(),
        sections: names,
        given_by_resource: giver.as_ref().map(|giver| giver.resource.clone()),
        given_by_key: giver.map(|giver| giver.key),
        given_by_name: by.name().map(str::to_owned),
        given_at: Value::from(UtcDateTime::now()),
    };
    ash::create_input(resource(admin), input, system().action("give")).map(|_| ())
}
