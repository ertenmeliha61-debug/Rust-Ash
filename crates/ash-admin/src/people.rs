//! The page "Permissions": who has which section. Only owners get here, so the people are read as the system.

use crate::access::{self, Access, Person, Section, Sections};
use crate::{Actor, Admin, Pages, records};
use ash::Map;
use ash::filter::Filter;
use ash::http::RequestScope;
use ash::prelude::*;
use ash_api::{ClientError, Problem, Status};
use serde::Deserialize;
use serde_json::{Map as JsonMap, Value as Json, json};

#[derive(Deserialize)]
pub(crate) struct PeopleWanted {
    search: Option<String>,
    #[serde(default)]
    page: usize,
    size: Option<usize>,
}
#[derive(Deserialize)]
pub(crate) struct Gift {
    key: JsonMap<String, Json>,
    /// `null` for what everybody has.
    sections: Option<Vec<String>>,
}

fn system(scope: &RequestScope) -> Opts {
    let opts = opts! { authorize: false };
    match &scope.tenant {
        Some(tenant) => opts.tenant(tenant.clone()),
        None => opts,
    }
}
/// The attribute with the name of the people, if it is no secret.
fn name_of(resource: Resource) -> Option<Atom> {
    let mut names = Actor::NAMES.iter().filter_map(|name| resource.attribute(*name));
    names.find(|attribute| !resource.is_sensitive(attribute.name)).map(|attribute| attribute.name)
}

pub(crate) fn list(
    pages: &Pages,
    scope: RequestScope,
    _: Access,
    wanted: PeopleWanted,
) -> Result<Json, ClientError> {
    let admin = &pages.admin;
    let Some(people) = &admin.people else {
        return Ok(json!({"people": [], "count": 0, "known": false}));
    };
    let mut query = people.clone();
    let name = name_of(query.resource);
    if let Some(name) = name {
        let search = wanted.search.as_deref().map(str::trim).filter(|search| !search.is_empty());
        if let Some(search) = search {
            let any = records::written(search)
                .into_iter()
                .map(|text| Value::from(Map::new().with(name, map! { contains: text })));
            query = query.filter(map! { or: Value::list(any) });
        }
        query = query.sort(name);
    }
    let size = wanted.size.unwrap_or(25).clamp(1, 100);
    let read = || {
        let count = ash::count(query.clone(), system(&scope))?;
        let page = query.clone().limit(size).offset(wanted.page.saturating_mul(size));
        Ok((count, ash::read(page, system(&scope))?.into_records()))
    };
    let (count, found) = read().map_err(access::unavailable)?;
    let shown: Result<Vec<Json>, _> = found.iter().map(|person| shown(admin, person)).collect();
    Ok(json!({"people": shown?, "count": count, "known": true}))
}
fn names(sections: &Sections) -> Vec<&'static str> {
    sections.iter().map(|section| section.as_str()).collect()
}
fn shown(admin: &Admin, record: &Record) -> Result<Json, ClientError> {
    let person = Person::of_record(record);
    let actor = Actor(record.clone().into());
    let is_owner = access::is_owner(admin, &actor);
    let given = access::stored(admin, &person).map_err(access::unavailable)?;
    let given = given.filter(|_| !is_owner);
    let sections = match is_owner {
        true => admin.available(),
        false => access::sections_of(admin, &actor, given.as_ref()),
    };
    let key = record.primary_key();
    let key = key.iter().map(|(name, value)| (name.to_string(), value.to_json()));
    let name = name_of(record.resource).map(|name| record.value(name));
    Ok(json!({
        "key": key.collect::<JsonMap<_, _>>(),
        "name": name.as_ref().and_then(Value::as_text).unwrap_or(&person.key),
        "owner": is_owner,
        "sections": names(&sections),
        "stored": given.is_some(),
        // What the code of the application gives, nobody can take away here.
        "fixed": if access::is_developer(admin, &actor) { vec!["developer"] } else { vec![] },
        "given_by": given.as_ref().and_then(|given| given.by.clone()),
        "given_at": given.map(|given| given.at.to_json()),
    }))
}

pub(crate) fn give(
    pages: &Pages,
    scope: RequestScope,
    by: Access,
    gift: Gift,
) -> Result<Json, ClientError> {
    let admin = &pages.admin;
    let people = admin.people.as_ref().ok_or_else(ClientError::not_found)?;
    let sections = gift.sections.map(|names| sections(admin, &names)).transpose()?;
    // Only one of the people, whatever key somebody sends.
    let key = records::key_from(people.resource.primary_key(), &gift.key)?;
    let filter = Filter::parse(people.resource, key).map_err(|_| ClientError::not_found())?;
    let found = ash::read_one(people.clone().filter(filter), system(&scope));
    let record = found.map_err(access::unavailable)?.ok_or_else(ClientError::not_found)?;
    if access::is_owner(admin, &Actor(record.clone().into())) {
        let problem = Problem::new("is_owner", "an owner always has all sections");
        return Err(ClientError::new(Status::Conflict, problem));
    }
    let person = Person::of_record(&record);
    let given = access::give(admin, &person, sections.as_ref(), &by.actor);
    given.map_err(access::unavailable)?;
    Ok(json!({"person": shown(admin, &record)?}))
}
fn sections(admin: &Admin, names: &[String]) -> Result<Sections, ClientError> {
    let available = admin.available();
    let section = |name: &String| {
        let known = Section::parse(name).filter(|section| available.contains(section));
        known.ok_or_else(|| {
            let problem = Problem::new("invalid", format!("there is no section `{name}`"));
            ClientError::invalid(problem.field("sections"))
        })
    };
    names.iter().map(section).collect()
}
