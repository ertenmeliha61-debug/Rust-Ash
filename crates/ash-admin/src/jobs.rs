//! The jobs in the background, and the schedules that add them.
//!
//! When they are in a database, all of them can be shown. A queue in memory only tells which ones were given up, and how
//! many others there are.

use crate::{Admin, Pages};
use ash::UtcDateTime;
use ash::describe::{self, Runs, Said, TriggerKind};
use ash::http::RequestScope;
use ash::later::{Later, has_queue};
use ash::prelude::*;
use ash_api::{ClientError, Problem, Status};
use serde::Deserialize;
use serde_json::{Map as JsonMap, Value as Json, json};

/// A schedule or trigger of a resource.
pub(crate) struct Plan {
    resource: Resource,
    action: Atom,
    described: describe::Trigger,
    /// Schedules only. A trigger looks for its records itself.
    input: Option<Map>,
}
pub(crate) fn plans(admin: &Admin) -> Vec<Plan> {
    let mut plans = vec![];
    for resource in admin.domains.iter().flat_map(|domain| domain.resources().iter().copied()) {
        for action in resource.actions() {
            for described in ash_jobs::describe_action(resource, action).triggers {
                let input = input_of(resource, action.name, &described);
                plans.push(Plan { resource, action: action.name, described, input });
            }
        }
    }
    plans
}
/// What a schedule calls its action with. `None` when it can not be started by hand: a trigger, or a schedule that runs
/// once for each tenant.
fn input_of(resource: Resource, action: Atom, described: &describe::Trigger) -> Option<Map> {
    if described.kind != TriggerKind::Schedule || resource.multitenancy().is_some() {
        return None;
    }
    let section = resource.section("jobs")?;
    let entity = section.entities.iter().find(|entity| {
        let name = |name: &str| entity.option(name).and_then(Value::as_atom);
        entity.name == "schedule"
            && name("action") == Some(action)
            && name("name").unwrap_or(action) == described.name
    })?;
    let input = entity.option("input").and_then(Value::to_keyword);
    Some(input.map(Map::from).unwrap_or_default())
}

#[derive(Deserialize)]
pub(crate) struct ListWanted {
    state: String,
    #[serde(default)]
    page: usize,
    size: Option<usize>,
}
#[derive(Deserialize)]
pub(crate) struct OneWanted {
    id: String,
}
#[derive(Deserialize)]
pub(crate) struct ScheduleWanted {
    resource: String,
    action: String,
    name: String,
}

pub(crate) fn list(
    pages: &Pages,
    _: RequestScope,
    wanted: ListWanted,
) -> Result<Json, ClientError> {
    let runs = match describe::runs() {
        None => vec![],
        Some(runs) => runs.map_err(unavailable)?,
    };
    let runs: Vec<Runs> = runs.into_iter().filter(|r| is_known(pages, &r.resource)).collect();
    let size = wanted.size.unwrap_or(25).clamp(1, 100);
    let state = Some(wanted.state.as_str());
    let (is_complete, jobs) = match in_table(pages, state, None, wanted.page, size) {
        Some(jobs) => (true, jobs),
        None => (false, given_up(pages, &wanted.state, wanted.page, size)?),
    };
    let more = jobs.len() > size;
    let sum = |state: &str, count: fn(&Runs) -> usize| {
        let table = is_complete.then(|| count_in_table(pages, state)).flatten();
        table.unwrap_or_else(|| runs.iter().map(count).sum())
    };
    let groups = runs.iter().filter(|runs| runs.waiting + runs.running > 0);
    let schedules = pages.plans.iter().map(|plan| {
        let is_it = |runs: &&Runs| {
            runs.resource == plan.resource
                && runs.action == plan.action
                && runs.trigger == Some(plan.described.name)
        };
        schedule(pages, plan, runs.iter().find(is_it), is_complete)
    });
    Ok(json!({
        "queue": has_queue() || is_complete,
        "complete": is_complete,
        "counts": {
            "waiting": sum("waiting", |runs| runs.waiting),
            "running": sum("running", |runs| runs.running),
            "dead": sum("dead", |runs| runs.failed),
        },
        "jobs": jobs.iter().take(size).map(shown).collect::<Vec<_>>(),
        "more": more,
        // For a queue that does not say more about the jobs that wait.
        "groups": groups.map(group).collect::<Vec<_>>(),
        "schedules": schedules.collect::<Vec<_>>(),
    }))
}
fn is_known(pages: &Pages, resource: &Resource) -> bool {
    pages.admin.domains.iter().any(|domain| domain.resources().contains(resource))
}
fn unavailable(error: AshError) -> ClientError {
    ash::config::log(ash::config::LogLevel::Error, &format!("the jobs can not be read: {error}"));
    ClientError::new(Status::Unavailable, Problem::new("unavailable", "the jobs can not be read"))
}

/// One job, from the table or from memory.
struct Shown {
    id: String,
    resource: Resource,
    action: Atom,
    trigger: Option<String>,
    state: String,
    attempts: Json,
    max_attempts: Json,
    error: Option<String>,
    run_at: Json,
    inserted_at: Json,
    started_at: Json,
    finished_at: Json,
    /// What it was called with, when that is known.
    call: Option<Json>,
}
fn shown(job: &Shown) -> Json {
    let action = job.resource.action(job.action);
    json!({
        "id": job.id,
        "resource": job.resource.name().as_str(),
        "resource_labels": job.resource.dsl.labels.to_json(),
        "action": job.action.as_str(),
        "action_labels": action.map(|a| a.labels.or_usual_action(&a.name).to_json()),
        "trigger": job.trigger,
        "state": job.state,
        "attempts": job.attempts,
        "max_attempts": job.max_attempts,
        "error": job.error,
        "run_at": job.run_at,
        "inserted_at": job.inserted_at,
        "started_at": job.started_at,
        "finished_at": job.finished_at,
        "key": job.call.as_ref().map(|call| call["key"].clone()),
    })
}
/// The table of the jobs, when this program was built with it, and those of the resources of these pages.
fn table_query(pages: &Pages) -> Option<Query> {
    let is_table = |resource: &Resource| {
        let table = resource.section_option("postgres", "table");
        table.and_then(Value::as_text) == Some("ash_jobs")
    };
    let table = Resource::all().into_iter().find(is_table)?;
    let known = pages.admin.domains.iter().flat_map(|domain| domain.resources());
    let known = Value::list(known.map(|resource| Value::from(resource.name().as_str())));
    Some(Query::new(table).filter(map! { resource: map! { in: known } }))
}
fn count_in_table(pages: &Pages, state: &str) -> Option<usize> {
    let query = table_query(pages)?.filter(map! { state: state });
    ash::count(query, opts! { authorize: false }).ok()
}
/// How the last run of a schedule went, when no worker runs in this process that could tell.
fn last_in_table(pages: &Pages, plan: &Plan) -> Option<Shown> {
    let query = table_query(pages)?.filter(map! {
        resource: plan.resource.name().as_str(),
        action: plan.action.as_str(),
        trigger: plan.described.name.as_str(),
        started_at: map! { is_nil: false },
    });
    let query = query.sort_input("-started_at").limit(1);
    let records = ash::read(query, opts! { authorize: false }).ok()?.into_records();
    records.first().and_then(from_record)
}
/// The jobs in the table. `None` when it can not be read, which is so for a queue in memory.
fn in_table(
    pages: &Pages,
    state: Option<&str>,
    id: Option<&str>,
    page: usize,
    size: usize,
) -> Option<Vec<Shown>> {
    let mut query = table_query(pages)?;
    if let Some(id) = id {
        query = query.filter(map! { id: id });
    }
    if let Some(state) = state {
        query = query.filter(map! { state: state });
        // The next one that runs is the first one, and otherwise the latest.
        let sort = if state == "waiting" { "run_at,id" } else { "-inserted_at,-id" };
        query = query.sort_input(sort);
    }
    let query = query.limit(size + 1).offset(page.saturating_mul(size));
    let records = ash::read(query, opts! { authorize: false }).ok()?.into_records();
    Some(records.iter().filter_map(from_record).collect())
}
fn from_record(record: &Record) -> Option<Shown> {
    let text = |name: &str| record.value(name).as_text().map(str::to_owned);
    let json = |name: &str| record.value(name).to_json();
    Some(Shown {
        id: json("id").as_str()?.to_owned(),
        resource: Resource::lookup(text("resource")?.as_str())?,
        action: Atom::new(&text("action")?),
        trigger: text("trigger"),
        state: text("state")?,
        attempts: json("attempts"),
        max_attempts: json("max_attempts"),
        error: text("error"),
        run_at: json("run_at"),
        inserted_at: json("inserted_at"),
        started_at: json("started_at"),
        finished_at: json("finished_at"),
        call: Some(json("call")),
    })
}
fn given_up(
    pages: &Pages,
    state: &str,
    page: usize,
    size: usize,
) -> Result<Vec<Shown>, ClientError> {
    if state != "dead" || !has_queue() {
        return Ok(vec![]);
    }
    let jobs = ash_jobs::dead().map_err(unavailable)?.into_iter().filter_map(from_entry);
    let jobs = jobs.filter(|job| is_known(pages, &job.resource));
    Ok(jobs.skip(page.saturating_mul(size)).take(size + 1).collect())
}
fn from_entry(entry: ash_jobs::Entry) -> Option<Shown> {
    let time = |time: Option<UtcDateTime>| time.map(|time| time.to_string()).into();
    Some(Shown {
        resource: Resource::lookup(entry.resource)?,
        action: entry.action,
        trigger: entry.trigger.map(|name| name.to_string()),
        state: entry.state.as_str().to_owned(),
        attempts: entry.attempts.into(),
        max_attempts: entry.max_attempts.into(),
        run_at: time(Some(entry.run_at)),
        inserted_at: time(Some(entry.inserted_at)),
        started_at: time(entry.started_at),
        finished_at: time(entry.finished_at),
        id: entry.id,
        error: entry.error,
        call: None,
    })
}
fn find(pages: &Pages, id: &str) -> Result<Shown, ClientError> {
    let found = match in_table(pages, None, Some(id), 0, 1) {
        Some(jobs) => jobs.into_iter().next(),
        None => given_up(pages, "dead", 0, usize::MAX - 1)?.into_iter().find(|job| job.id == id),
    };
    found.ok_or_else(ClientError::not_found)
}

pub(crate) fn details(
    pages: &Pages,
    _: RequestScope,
    wanted: OneWanted,
) -> Result<Json, ClientError> {
    let job = find(pages, &wanted.id)?;
    let mut document = shown(&job);
    let input = job.call.as_ref().and_then(|call| call["input"].as_object());
    let input = input.filter(|input| !input.is_empty());
    document["input"] = match input {
        Some(input) if is_open(&job, input) => Json::Object(input.clone()),
        _ => Json::Null,
    };
    document["hidden_input"] = input.is_some_and(|input| !is_open(&job, input)).into();
    Ok(json!({"job": document}))
}
/// Whether nothing of the input is sensitive.
fn is_open(job: &Shown, input: &JsonMap<String, Json>) -> bool {
    let Some(action) = job.resource.action(job.action) else { return false };
    let mut names = input.keys();
    names.all(|name| {
        let argument = action.arguments.iter().find(|argument| argument.name == name.as_str());
        match argument {
            Some(argument) => !argument.sensitive,
            None => {
                let attribute = job.resource.attribute(name.as_str());
                attribute.is_some_and(|a| !a.sensitive && !job.resource.is_sensitive(a.name))
            }
        }
    })
}

pub(crate) fn retry(
    pages: &Pages,
    _: RequestScope,
    wanted: OneWanted,
) -> Result<Json, ClientError> {
    let job = find(pages, &wanted.id)?;
    if job.state != "dead" {
        return Err(too_late("only a job that was given up can be tried again"));
    }
    ash_jobs::retry(&job.id).map_err(|_| too_late("it is tried again already"))?;
    Ok(json!({}))
}
pub(crate) fn cancel(
    pages: &Pages,
    _: RequestScope,
    wanted: OneWanted,
) -> Result<Json, ClientError> {
    let job = find(pages, &wanted.id)?;
    ash_jobs::cancel(&job.id).map_err(|_| too_late("it has started already"))?;
    Ok(json!({}))
}
fn too_late(message: &str) -> ClientError {
    ClientError::new(Status::Conflict, Problem::new("too_late", message))
}

/// Adds the job of a schedule now. Like at its own times, it runs without an actor and with the input of the schedule.
pub(crate) fn run_now(
    pages: &Pages,
    _: RequestScope,
    wanted: ScheduleWanted,
) -> Result<Json, ClientError> {
    let plan = pages.plans.iter().find(|plan| {
        plan.resource.name() == wanted.resource.as_str()
            && plan.action == wanted.action.as_str()
            && plan.described.name == wanted.name.as_str()
    });
    let (plan, input) = plan
        .and_then(|plan| Some((plan, plan.input.clone()?)))
        .ok_or_else(ClientError::not_found)?;
    if !has_queue() {
        let message = "this server has no queue for jobs";
        return Err(ClientError::new(Status::Unavailable, Problem::new("no_queue", message)));
    }
    let key = format!("ash-admin:{}.{}:{}", wanted.resource, wanted.action, wanted.name);
    // Whoever clicks twice only gets one.
    let id = Later::new(plan.resource, plan.action).input(input).unique(key).add()?;
    Ok(json!({"id": id}))
}

fn said(said: &Said) -> Json {
    let languages = ["ko", "ja", "en", "zh-TW", "zh-CN"];
    let texts = languages.map(|language| (language.to_owned(), Json::from(said.text(language))));
    Json::Object(texts.into_iter().collect())
}
fn group(runs: &Runs) -> Json {
    let action = runs.resource.action(runs.action);
    json!({
        "resource": runs.resource.name().as_str(),
        "resource_labels": runs.resource.dsl.labels.to_json(),
        "action": runs.action.as_str(),
        "action_labels": action.map(|a| a.labels.or_usual_action(&a.name).to_json()),
        "trigger": runs.trigger.map(|name| name.to_string()),
        "waiting": runs.waiting,
        "running": runs.running,
        "next": runs.next.map(|time| time.to_string()),
    })
}
fn schedule(pages: &Pages, plan: &Plan, runs: Option<&Runs>, has_table: bool) -> Json {
    let action = plan.resource.action(plan.action);
    let (next, last) = (next(plan), runs.is_none() && has_table);
    let last = last.then(|| last_in_table(pages, plan)).flatten();
    let time = |time: Option<UtcDateTime>| time.map(|time| time.to_string());
    json!({
        "resource": plan.resource.name().as_str(),
        "resource_labels": plan.resource.dsl.labels.to_json(),
        "action": plan.action.as_str(),
        "action_labels": action.map(|a| a.labels.or_usual_action(&a.name).to_json()),
        "name": plan.described.name.as_str(),
        "kind": plan.described.kind.as_str(),
        "title": said(&plan.described.title),
        "timezone": plan.described.timezone,
        "can_run": plan.input.is_some(),
        "next": time(runs.and_then(|runs| runs.next).or(next)),
        "last": match &last {
            Some(last) => last.started_at.clone(),
            None => time(runs.and_then(|runs| runs.last)).into(),
        },
        "worked": match &last {
            Some(last) => (last.state != "running").then_some(last.error.is_none()),
            None => runs.and_then(|runs| runs.worked),
        },
        "error": match last {
            Some(last) => last.error,
            None => runs.and_then(|runs| runs.error.clone()),
        },
    })
}
/// The next time in the cron, for a process without a worker.
fn next(plan: &Plan) -> Option<UtcDateTime> {
    let cron = ash_jobs::Cron::parse(plan.described.code.as_deref()?).ok()?;
    let timezone =
        jiff::tz::TimeZone::get(plan.described.timezone.as_deref().unwrap_or("UTC")).ok()?;
    cron.next(UtcDateTime::now(), &timezone)
}
