//! Generators for the sections of extensions: `cargo ash gen schedule`, `cache`, `limit`, `lock` and
//! `states`.

use crate::definition::{Entry, Kind, compact};
use crate::labels::Labels;
use crate::{Error, Name, Project, Result, extend, resource};
use proc_macro2::TokenStream;

/// The resource with this name, which has to exist.
fn find_resource(project: &Project, name: &str) -> Result<Name> {
    let name = Name::parse_nested(name, &project.crate_name)?;
    if project.definition(&name, &[Kind::Resource])?.is_none() {
        return Err(Error::new(format!(
            "There is no resource `{name}`. Create it with `cargo ash gen resource {name}`."
        )));
    }
    Ok(name)
}
/// `:open`
fn atom(name: &str) -> Result<String> {
    let name = name.trim().trim_start_matches(':');
    match crate::generate::is_valid_name(name) {
        true => Ok(format!(":{name}")),
        false => Err(Error::new(format!("`{name}` is not a name. Use one like `close_old`."))),
    }
}
/// `:open`, or `[:open, :closed]` for several.
fn atoms(names: &[impl AsRef<str>]) -> Result<String> {
    let names: Vec<String> = names.iter().map(|name| atom(name.as_ref())).collect::<Result<_>>()?;
    Ok(match &names[..] {
        [name] => name.clone(),
        names => format!("[{}]", names.join(", ")),
    })
}
/// An action can also come from an extension, so a missing one is no error here.
fn notice_missing_action(project: &mut Project, name: &Name, action: &str) -> Result<()> {
    if !resource::defines_action(project, name, action)? {
        project.notice(format!(
            "The source of {name} has no action `{action}`. If no extension adds it either, \
             `cargo ash verify` fails."
        ));
    }
    Ok(())
}
/// An entry without whitespace, to compare it.
fn compact_code(code: &str) -> Result<String> {
    let tokens = code.parse().map(|tokens: TokenStream| compact(tokens));
    tokens.map_err(|_| Error::new(format!("This is no valid code: {code}")))
}
fn compact_entry(entry: &Entry) -> String {
    entry.keyword.clone() + &compact(entry.tokens.clone())
}
/// Adds an entry to a section, and the extension that knows the section. An entry that is there
/// already is not added again.
fn add_entry(
    project: &mut Project,
    name: &Name,
    extension: &str,
    section: &str,
    code: &str,
) -> Result<()> {
    let wanted = compact_code(code)?;
    extend::extend(project, std::slice::from_ref(name), &[extension.to_owned()], None)?;
    project.edit(name, &[Kind::Resource], |text, resource| {
        match resource.all_entries(section).iter().any(|entry| compact_entry(entry) == wanted) {
            true => text.to_owned(),
            false => resource.add_to_section(text, section, code),
        }
    })
}
/// Fails when an action has another entry like this one, and there can only be one of them.
fn assert_only(
    project: &Project,
    name: &Name,
    section: &str,
    keyword: &str,
    action: &str,
    code: &str,
) -> Result<()> {
    let definition = project.definition(name, &[Kind::Resource])?;
    let entries = definition.map(|definition| definition.entries(section, &[keyword]));
    let mut entries = entries.unwrap_or_default().into_iter();
    let wanted = compact_code(code)?;
    let of_action = entries.find(|entry| entry.name().as_deref() == Some(action));
    if of_action.is_some_and(|entry| compact_entry(&entry) != wanted) {
        return Err(Error::new(format!(
            "`{action}` has another `{keyword}` already. Change it in the section `{section}` of \
             {name}."
        )));
    }
    Ok(())
}

// Schedules

#[derive(Clone, Debug, Default, clap::Args)]
pub struct ScheduleOptions {
    /// When it runs: minute, hour, day of the month, month and day of the week, or `@daily`
    #[arg(long, value_name = "TIMES")]
    pub cron: String,
    /// The timezone of the times, such as `Asia/Seoul`. Defaults to UTC
    #[arg(long)]
    pub timezone: Option<String>,
    /// Tells apart several schedules of the same action
    #[arg(long, value_name = "NAME")]
    pub name: Option<String>,
    /// What people call the action, if it is a new one: `ko=..,ja=..,en=..,zh_TW=..,zh_CN=..`.
    /// Defaults to an English name made from its name
    #[arg(long)]
    pub labels: Option<String>,
}
/// Runs an action at certain times. When there is none with this name, a generic one is created.
pub fn schedule(
    project: &mut Project,
    resource: &str,
    action: &str,
    options: &ScheduleOptions,
) -> Result<()> {
    let name = find_resource(project, resource)?;
    let action_code = atom(action)?;
    let action = &action_code[1..];
    let type_ = resource::type_of_action(project, &name, action)?;
    if let Some(type_ @ ("update" | "destroy")) = type_.as_deref() {
        return Err(Error::new(format!(
            "`{action}` is an action of the type `{type_}`, which needs a record. Use a trigger, \
             which runs it for all records that need it: \
             `jobs {{ trigger :{action}, where: expr(..), cron: {:?} }}`",
            options.cron
        )));
    }
    let labels = new_action_labels(options.labels.as_deref(), action, type_.is_none())?;
    let cron = options.cron.trim();
    if !cron.starts_with('@') && ![5, 6].contains(&cron.split_whitespace().count()) {
        return Err(Error::new(format!(
            "`{cron}` is no time. Use five fields, for minute, hour, day of the month, month and \
             day of the week, such as `0 3 * * *` for every day at 03:00."
        )));
    }
    let mut code = format!("schedule {action_code}, cron: {cron:?}");
    if let Some(timezone) = &options.timezone {
        code += &format!(", timezone: {timezone:?}");
    }
    if let Some(name) = &options.name {
        code += &format!(", name: {}", atom(name)?);
    }

    if options.name.is_none() {
        assert_only(project, &name, "jobs", "schedule", action, &code).map_err(|error| {
            Error::new(format!("{error} Or give the new one a name, with `--name <NAME>`."))
        })?;
    }

    if type_.is_none() {
        let code = format!(
            "action {action_code} {{\n    {}\n    run |_input, _context| {{\n        \
             // What happens at these times\n        Ok(())\n    }}\n}}",
            labels.code()
        );
        resource::add_new_action(project, &name, action, &code)?;
    }
    add_entry(project, &name, "jobs", "jobs", &code)?;
    project.notice(
        "Schedules only run in a program with a worker, such as \
         `ash_jobs::Worker::new([..]).start()?`. See docs/jobs.md.",
    );
    Ok(())
}
/// The names of an action that is created. There is nothing to name when it exists.
fn new_action_labels(given: Option<&str>, action: &str, is_new: bool) -> Result<Labels> {
    if given.is_some() && !is_new {
        return Err(Error::new(format!(
            "`{action}` exists already, and `--labels` are for a new action. Write them into its \
             definition: `labels [..]`."
        )));
    }
    Labels::or_name(given, action)
}

// Caches, limits and locks

#[derive(Clone, Debug, Default, clap::Args)]
pub struct CacheOptions {
    /// After how many seconds it is read again at the latest, up to 86400
    #[arg(long, value_name = "SECONDS", value_parser = clap::value_parser!(u32).range(1..=86400))]
    pub ttl: u32,
}
/// Keeps the results of a read action.
pub fn cache(
    project: &mut Project,
    resource: &str,
    action: &str,
    options: &CacheOptions,
) -> Result<()> {
    let name = find_resource(project, resource)?;
    let action_code = atom(action)?;
    let action = &action_code[1..];
    match resource::type_of_action(project, &name, action)?.as_deref() {
        None | Some("read") => {}
        Some(type_) => {
            return Err(Error::new(format!(
                "`{action}` is an action of the type `{type_}`. Only reads can have a cache."
            )));
        }
    }
    let code = format!("action {action_code}, ttl: {}", options.ttl);
    assert_only(project, &name, "cache", "action", action, &code)?;
    notice_missing_action(project, &name, action)?;
    add_entry(project, &name, "cache", "cache", &code)
}

#[derive(Clone, Debug, Default, clap::Args)]
pub struct LimitOptions {
    /// How many calls
    #[arg(long, value_name = "CALLS", value_parser = clap::value_parser!(u32).range(1..))]
    pub to: u32,
    /// In how many seconds
    #[arg(long, value_name = "SECONDS", value_parser = clap::value_parser!(u32).range(1..))]
    pub per: u32,
    /// Who is counted on their own: `actor`, `client_ip`, `tenant`, or the names of arguments and
    /// attributes, separated by commas. Defaults to everybody together
    #[arg(long, value_name = "NAMES", value_delimiter = ',')]
    pub by: Vec<String>,
}
/// Limits how often an action can be called.
pub fn limit(
    project: &mut Project,
    resource: &str,
    action: &str,
    options: &LimitOptions,
) -> Result<()> {
    let name = find_resource(project, resource)?;
    let action = atom(action)?;
    let mut code = format!("limit {action}, to: {}, per: {}", options.to, options.per);
    if !options.by.is_empty() {
        code += &format!(", by: {}", atoms(&options.by)?);
    }
    notice_missing_action(project, &name, &action[1..])?;
    add_entry(project, &name, "limits", "limits", &code)
}

#[derive(Clone, Debug, Default, clap::Args)]
pub struct LockOptions {
    /// Calls with different values run at the same time: `actor`, `client_ip`, `tenant`, or the
    /// names of arguments and attributes, separated by commas. Defaults to one call at a time
    #[arg(long, value_name = "NAMES", value_delimiter = ',')]
    pub by: Vec<String>,
    /// How many seconds the lock stays when the server that has it dies. Defaults to 60
    #[arg(long = "for", value_name = "SECONDS", value_parser = clap::value_parser!(u32).range(1..))]
    pub for_: Option<u32>,
    /// How many seconds other calls wait before they are refused. Defaults to 0
    #[arg(long, value_name = "SECONDS")]
    pub wait: Option<u32>,
}
/// Lets an action run only once at a time.
pub fn lock(
    project: &mut Project,
    resource: &str,
    action: &str,
    options: &LockOptions,
) -> Result<()> {
    let name = find_resource(project, resource)?;
    let action = atom(action)?;
    let mut code = format!("lock {action}");
    if !options.by.is_empty() {
        code += &format!(", by: {}", atoms(&options.by)?);
    }
    if let Some(seconds) = options.for_ {
        code += &format!(", for: {seconds}");
    }
    if let Some(seconds) = options.wait {
        code += &format!(", wait: {seconds}");
    }
    assert_only(project, &name, "limits", "lock", &action[1..], &code)?;
    notice_missing_action(project, &name, &action[1..])?;
    add_entry(project, &name, "limits", "limits", &code)
}

// States

#[derive(Clone, Debug, Default, clap::Args)]
pub struct StateOptions {
    /// The attribute with the state. It is added when it does not exist
    #[arg(long, default_value = "status")]
    pub field: String,
    /// The state of new records. Defaults to the first one of the first transition
    #[arg(long, value_name = "STATE")]
    pub initial: Option<String>,
    /// What leads from one state to another, as `action:from->to`, separated by commas:
    /// `close:open->closed`. Several states are written as `cancel:open|paid->cancelled`, and any
    /// state as `cancel:*->cancelled`
    #[arg(long, value_name = "TRANSITIONS", value_delimiter = ',', required = true)]
    pub transition: Vec<String>,
    /// What people call the action, if a single one is new: `ko=..,ja=..,en=..,zh_TW=..,zh_CN=..`.
    /// Defaults to an English name made from its name
    #[arg(long)]
    pub labels: Option<String>,
}
struct Transition {
    action: String,
    from: Vec<String>,
    to: Vec<String>,
}
impl Transition {
    fn parse(text: &str) -> Result<Transition> {
        let invalid = || {
            Error::new(format!(
                "Invalid transition format: {text}. Please use the format `action:from->to` for \
                 each transition, such as `close:open->closed`."
            ))
        };
        let (action, states) = text.split_once(':').ok_or_else(invalid)?;
        let (from, to) = states.split_once("->").ok_or_else(invalid)?;
        let names = |text: &str| -> Result<Vec<String>> {
            text.split('|').map(|name| Ok(atom(name)?[1..].to_owned())).collect()
        };
        let from = if from.trim() == "*" { vec![] } else { names(from)? };
        Ok(Transition { action: atom(action)?[1..].to_owned(), from, to: names(to)? })
    }
    fn code(&self) -> Result<String> {
        let from = if self.from.is_empty() { ":*".to_owned() } else { atoms(&self.from)? };
        Ok(format!("transition :{}, from: {from}, to: {}", self.action, atoms(&self.to)?))
    }
}
/// Lets only certain actions change an attribute, from one state to the next.
pub fn states(project: &mut Project, resource: &str, options: &StateOptions) -> Result<()> {
    let name = find_resource(project, resource)?;
    let field = atom(&options.field)?;
    let transitions: Vec<Transition> =
        options.transition.iter().map(|text| Transition::parse(text)).collect::<Result<_>>()?;
    let initial =
        options.initial.as_ref().or_else(|| transitions.iter().find_map(|t| t.from.first()));
    let mut new_actions: Vec<&str> = vec![];
    for transition in &transitions {
        match resource::type_of_action(project, &name, &transition.action)?.as_deref() {
            None if new_actions.contains(&transition.action.as_str()) => {}
            None => new_actions.push(&transition.action),
            Some("update" | "destroy") => {}
            Some(type_) => {
                return Err(Error::new(format!(
                    "`{}` is an action of the type `{type_}`. Only an update or destroy can lead \
                     from one state to another.",
                    transition.action
                )));
            }
        }
    }
    if options.labels.is_some() && new_actions.len() != 1 {
        return Err(Error::new(
            "`--labels` are for one new action. Add the transitions one after the other.",
        ));
    }
    let labels: Vec<Labels> = new_actions
        .iter()
        .map(|action| Labels::or_name(options.labels.as_deref(), action))
        .collect::<Result<_>>()?;
    let has_section = project
        .definition(&name, &[Kind::Resource])?
        .is_some_and(|d| d.section("states").is_some());
    let start = match (has_section, initial) {
        (true, _) => None,
        (false, Some(initial)) => Some(format!("field {field}\ninitial {}", atom(initial)?)),
        (false, None) => {
            return Err(Error::new("Say which state new records have, with `--initial <STATE>`."));
        }
    };
    let codes: Vec<String> = transitions.iter().map(Transition::code).collect::<Result<_>>()?;

    for (action, labels) in new_actions.iter().zip(labels) {
        let code = format!("update :{action} {{\n    {}\n    accept []\n}}", labels.code());
        resource::add_new_action(project, &name, action, &code)?;
    }
    if let Some(start) = start {
        resource::add_block(project, &name, "states", &start)?;
    }
    for code in codes {
        add_entry(project, &name, "states", "states", &code)?;
    }
    Ok(())
}
