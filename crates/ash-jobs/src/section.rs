//! The section `jobs` of a resource.

use crate::call::Call;
use crate::cron::{Cron, timezone};
use crate::describe;
use crate::entry::DEFAULT_ATTEMPTS;
use crate::run_later::changes_of;
use ash::describe::ActionDescription;
use ash::prelude::*;
use ash::resource::verifiers::Verifier;
use ash::resource::{ActionType, DslEntity, EntitySpec, Extension, SectionSpec};
use ash::types::{ConstraintKind, ConstraintSpec};
use jiff::tz::TimeZone;

/// The extension for resources whose actions run at certain times. Its section `jobs` has:
///
/// * `schedule :action`: runs a generic action, a create or a read at the times of a `cron`.
/// * `trigger :action`: runs an update or destroy for each record that a condition is true for.
///
/// See the [crate documentation](crate) for an example.
#[derive(Clone, Copy, Debug)]
pub struct Jobs;
impl Extension for Jobs {
    fn name(&self) -> Atom {
        atom!("Ash.Jobs")
    }
    fn section_specs(&self) -> Vec<SectionSpec> {
        let option = ConstraintSpec::new;
        let entity = |name: &str, action: &'static str| {
            EntitySpec::new(name, &["action"])
                .option(option("action", ConstraintKind::Atom, action).required())
                .option(
                    option("cron", ConstraintKind::String, "When, as in `0 3 1 * *`").required(),
                )
                .option(option("timezone", ConstraintKind::String, "Such as `Asia/Seoul`"))
                .option(option("name", ConstraintKind::Atom, "Defaults to the action"))
                .option(option("max_attempts", ConstraintKind::PosInteger, "How often it is tried"))
        };
        let schedule = entity("schedule", "The action to run")
            .option(option("input", ConstraintKind::Any, "The input of the action"))
            .option(
                option("overlap?", ConstraintKind::Bool, "Start while the last run still goes on")
                    .default(false),
            );
        let trigger = entity("trigger", "The update or destroy to run")
            .option(option("where", ConstraintKind::Any, "Which records need it").required());
        vec![SectionSpec::new("jobs").entity(schedule).entity(trigger)]
    }
    fn verifiers(&self) -> Vec<&'static dyn Verifier> {
        vec![&JobsAreValid]
    }
    fn describe_action(&self, resource: Resource, action: &Action) -> ActionDescription {
        describe::action(resource, action)
    }
}
struct JobsAreValid;
impl Verifier for JobsAreValid {
    fn verify(&self, resource: Resource) -> Result<()> {
        check(resource)
    }
}
/// Checks the schedules, triggers and `run_later` changes of a resource.
pub(crate) fn check(resource: Resource) -> Result<()> {
    plans(resource)?;
    for action in resource.actions() {
        changes_of(resource, action)
            .iter()
            .try_for_each(|change| change.check(resource, action))?;
    }
    Ok(())
}

/// A schedule or trigger.
#[derive(Clone)]
pub(crate) struct Plan {
    pub resource: Resource,
    pub action: Atom,
    /// Unique for the action.
    pub name: Atom,
    pub cron: Cron,
    pub timezone_name: String,
    pub timezone: TimeZone,
    pub max_attempts: u32,
    pub kind: PlanKind,
}
#[derive(Clone)]
pub(crate) enum PlanKind {
    Schedule { input: Map, overlap: bool },
    Trigger { condition: Expr },
}
impl Plan {
    /// What the keys of all its jobs begin with.
    pub fn key(&self) -> String {
        format!("{}.{}:{}", self.resource.name(), self.action, self.name)
    }
}

/// The schedules and triggers of a resource, or what is wrong with them.
pub(crate) fn plans(resource: Resource) -> Result<Vec<Plan>> {
    let Some(section) = resource.section("jobs") else { return Ok(vec![]) };
    let mut plans: Vec<Plan> = vec![];
    for entity in &section.entities {
        let plan = plan(resource, entity).map_err(|problem| {
            let action = entity.options.get_atom("action").unwrap_or(atom!("action"));
            resource.error(&["jobs", &entity.name, &action], problem)
        })?;
        if plans.iter().any(|other| other.action == plan.action && other.name == plan.name) {
            let problem = format!("`{}` is there twice: give each of them a `name:`", plan.name);
            return Err(resource.error(&["jobs", &entity.name, &plan.action], problem));
        }
        plans.push(plan);
    }
    Ok(plans)
}
fn plan(resource: Resource, entity: &DslEntity) -> Result<Plan, String> {
    let option = |name: &str| entity.option(name).filter(|value| !value.is_nil());
    let text = |name: &str| option(name).and_then(Value::as_text);
    let name = entity.options.get_atom("action").unwrap_or(atom!(""));
    let action = resource.action(name).ok_or("there is no such action")?;
    let is_schedule = entity.name == "schedule";
    let for_records = matches!(action.type_, ActionType::Update | ActionType::Destroy);
    let kind = match is_schedule {
        true if for_records => {
            return Err("an update or destroy needs a record: use a `trigger` with `where:`".into());
        }
        false if !for_records => {
            return Err("only an update or destroy can have a trigger: use a `schedule`".into());
        }
        true => {
            let input = match option("input") {
                Some(input) => {
                    input.to_keyword().ok_or("`input` has to be like `[name: value]`")?
                }
                None => Keyword::new(),
            };
            let input = Map::from(input);
            if let Some(problem) = problem_of_input(resource, action, &input) {
                return Err(problem);
            }
            PlanKind::Schedule { input, overlap: option("overlap?") == Some(&Value::Bool(true)) }
        }
        false => {
            if resource.primary_action(ActionType::Read).is_none() {
                return Err("a trigger needs a primary read action to find the records".into());
            }
            if let Some(problem) = problem_of_input(resource, action, &Map::new()) {
                return Err(problem);
            }
            let condition = option("where").cloned().unwrap_or(Value::Bool(true));
            PlanKind::Trigger { condition: Expr::from(condition) }
        }
    };
    let message = |error: AshError| error.message_text();
    let timezone_name = text("timezone").unwrap_or("UTC").to_owned();
    let attempts = option("max_attempts").and_then(Value::as_int);
    Ok(Plan {
        resource,
        action: name,
        name: entity.options.get_atom("name").unwrap_or(name),
        cron: Cron::parse(text("cron").unwrap_or_default()).map_err(message)?,
        timezone: timezone(&timezone_name).map_err(message)?,
        timezone_name,
        max_attempts: attempts.and_then(|n| u32::try_from(n).ok()).unwrap_or(DEFAULT_ATTEMPTS),
        kind,
    })
}
/// What is wrong with the input that a definition gives to an action.
pub(crate) fn problem_of_input(resource: Resource, action: &Action, input: &Map) -> Option<String> {
    let missing = action.arguments.iter().find(|argument| {
        !argument.allow_nil && argument.default.is_none() && !input.has_name(argument.name)
    });
    if let Some(argument) = missing {
        return Some(format!("`{}` needs the input `{}`", action.name, argument.name));
    }
    let call = Call { input: input.clone(), key: Some(Map::new()), ..Call::default() };
    call.encode(resource, action).err().map(|error| error.message_text())
}
