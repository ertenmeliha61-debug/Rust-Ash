//! Authorizers whose callbacks do what a case says, like `Diff.Scripted` in
//! `tools/differential/policies/support.exs`.

use super::build::{World, items, text};
use ash::authorizer::{
    Authorizer, AuthorizerContext, AuthorizerState, CheckResult, FieldAccess, ForbiddenReason,
    StrictCheckResult, forbidden_error,
};
use ash::load::LoadStatement;
use ash::prelude::*;
use ash::sort::Sort;
use ash::value::{ForbiddenField, NotLoadedType};
use ash::{AshError, Filter, Record, Resource, Subject, Value};
use serde_json::{Value as Json, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

thread_local! {
    static EVENTS: RefCell<Vec<Json>> = const { RefCell::new(vec![]) };
}
/// The callbacks that ran since the last call, in this thread.
pub fn take_events() -> Json {
    EVENTS.take().into()
}

/// What an authorizer does for a resource.
pub struct Scripted {
    name: &'static str,
    strict: HashMap<String, Strict>,
    script: Json,
    alter_filter: Option<Expr>,
}
enum Strict {
    Authorized,
    Continue,
    Forbidden,
    Error,
    Filter(Expr),
    FilterAndContinue(Expr),
}
#[derive(Clone)]
struct State {
    action: Atom,
    type_: String,
    step: usize,
}

impl Scripted {
    /// Lives as long as the resources of the case, which are never forgotten either.
    pub fn leak(name: &str, script: &Json, world: &World<'_>) -> &'static dyn Authorizer {
        let strict = |json: &Json| match json.as_str() {
            Some("continue") => Strict::Continue,
            Some("forbidden") => Strict::Forbidden,
            Some("error") => Strict::Error,
            Some(_) => Strict::Authorized,
            None if text(&json[0]) == "filter" => Strict::Filter(world.expr(&json[1])),
            None => Strict::FilterAndContinue(world.expr(&json[1])),
        };
        let given = script["strict"].as_object().into_iter().flatten();
        Box::leak(Box::new(Scripted {
            name: if name == "first" { "Diff.First" } else { "Diff.Second" },
            strict: given.map(|(type_, json)| (type_.clone(), strict(json))).collect(),
            alter_filter: script["alter_filter"]
                .is_array()
                .then(|| world.expr(&script["alter_filter"])),
            script: script.clone(),
        }))
    }
    /// Only the second one implements the optional callbacks.
    fn is_second(&self) -> bool {
        self.name == "Diff.Second"
    }
    fn note(&self, event: Json) {
        EVENTS.with_borrow_mut(|events| events.push(json!([self.name, event])));
    }
    fn failure(&self, what: &str) -> AshError {
        AshError::from(format!("{what} of {}", self.name))
    }
    fn hidden(&self) -> Result<Option<Atom>> {
        match self.script["hides"].as_str() {
            Some("error") => Err(self.failure("fields")),
            field => Ok(field.map(Atom::new)),
        }
    }
}
fn state(state: &AuthorizerState) -> &State {
    state.downcast_ref().expect("the state of this authorizer")
}
fn kind(subject: &Subject) -> &'static str {
    match subject {
        Subject::Query(_) => "Ash.Query",
        Subject::Changeset(_) => "Ash.Changeset",
        Subject::ActionInput(_) => "Ash.ActionInput",
    }
}

impl Authorizer for Scripted {
    fn name(&self) -> Atom {
        Atom::new(self.name)
    }
    fn initial_state(
        &self,
        actor: &Value,
        _: Resource,
        action: &Arc<ash::Action>,
        domain: Option<Domain>,
    ) -> AuthorizerState {
        let domain = domain.map_or("nil".to_owned(), |domain| format!("{domain:?}"));
        self.note(json!(["initial_state", action.name.as_str(), actor.is_nil(), domain]));
        let type_ = action.type_.as_atom().to_string();
        Arc::new(State { action: action.name, type_, step: 0 })
    }
    fn strict_check(&self, own: AuthorizerState, context: &AuthorizerContext) -> StrictCheckResult {
        self.note(json!(["strict_check", kind(context.subject.as_ref().unwrap())]));
        let state = State { step: state(&own).step + 1, ..state(&own).clone() };
        let type_ = state.type_.clone();
        let state: AuthorizerState = Arc::new(state);
        match self.strict.get(&type_).unwrap_or(&Strict::Authorized) {
            Strict::Authorized => StrictCheckResult::Authorized(state),
            Strict::Continue => StrictCheckResult::Continue(state),
            Strict::Forbidden => StrictCheckResult::Error(self.forbid(&state)),
            Strict::Error => StrictCheckResult::Error(self.failure("strict check")),
            Strict::Filter(filter) => StrictCheckResult::Filter(filter.clone(), state),
            Strict::FilterAndContinue(filter) => {
                StrictCheckResult::FilterAndContinue(filter.clone(), state)
            }
        }
    }
    fn check(&self, own: &AuthorizerState, context: &AuthorizerContext) -> CheckResult {
        let data = context.data.clone().unwrap_or_default();
        let mut ids: Vec<Option<i128>> = data.iter().map(|r| r.value("id").as_int()).collect();
        ids.sort();
        let ids: Vec<Option<i64>> = ids.into_iter().map(|id| id.map(|id| id as i64)).collect();
        let is_query = matches!(context.subject.as_deref(), Some(Subject::Query(_)));
        let is_changeset = context.changeset.is_some()
            || matches!(context.subject.as_deref(), Some(Subject::Changeset(_)));
        let state = state(own);
        self.note(json!(["check", state.step, ids, is_query, is_changeset]));
        let check = &self.script["check"];
        match check.as_str() {
            Some("forbidden") => {
                CheckResult::Forbidden(Arc::new(State { step: state.step + 10, ..state.clone() }))
            }
            Some("error") => CheckResult::Error(self.failure("check")),
            None if check.is_array() => {
                let (field, min) = (text(&check[1]), check[2].as_i64().unwrap() as i128);
                // What is not loaded is greater than every number in Elixir.
                let sees = |record: &Record| match record.value(field) {
                    value if value.is_nil() => 0 >= min,
                    value => value.as_int().is_none_or(|value| value >= min),
                };
                CheckResult::Data(data.into_iter().filter(sees).collect())
            }
            _ => CheckResult::Authorized,
        }
    }
    fn alter_filter(
        &self,
        filter: Option<Filter>,
        _: &AuthorizerState,
        context: &AuthorizerContext,
    ) -> Result<Option<Filter>> {
        if !self.is_second() {
            return Ok(filter);
        }
        self.note(json!([
            "alter_filter",
            filter.as_ref().is_none_or(|filter| filter.expression.is_none())
        ]));
        if self.script["alter_filter"] == "error" {
            return Err(self.failure("filter"));
        }
        let Some(own) = &self.alter_filter else { return Ok(filter) };
        let resource = context.subject.as_ref().unwrap().as_ref().as_ref().resource();
        let own = Filter::parse(resource, own.clone())?;
        Ok(Some(match (filter.and_then(|filter| filter.expression), own.expression) {
            (Some(left), Some(right)) => Filter { resource, expression: Some(left.and(right)) },
            (left, right) => Filter { resource, expression: left.or(right) },
        }))
    }
    fn alter_sort(&self, sort: Sort, _: &AuthorizerState, _: &AuthorizerContext) -> Result<Sort> {
        if !self.is_second() {
            return Ok(sort);
        }
        self.note(json!(["alter_sort", sort.len()]));
        match self.script["alter_sort"].as_str() {
            Some("error") => Err(self.failure("sort")),
            Some(_) => Ok(ash::sort::reverse(&sort)),
            None => Ok(sort),
        }
    }
    fn add_calculations(
        &self,
        subject: Subject,
        state: AuthorizerState,
        _: &AuthorizerContext,
    ) -> Result<(Subject, AuthorizerState)> {
        if !self.is_second() {
            return Ok((subject, state));
        }
        self.note(json!(["add_calculations", kind(&subject)]));
        let load = match self.script["add_calculations"].as_str() {
            Some("error") => return Err(self.failure("calculations")),
            None => return Ok((subject, state)),
            Some(name) => LoadStatement::from(name),
        };
        let subject = match subject {
            Subject::Query(query) => query.load(load).into(),
            Subject::Changeset(changeset) => changeset.load(load).into(),
            subject => subject,
        };
        Ok((subject, state))
    }
    fn apply_field_level_auth(
        &self,
        _: Resource,
        mut records: Vec<Record>,
        _: &Opts,
    ) -> Result<Vec<Record>> {
        if !self.is_second() {
            return Ok(records);
        }
        self.note(json!(["apply_field_level_auth", records.len()]));
        if let Some(field) = self.hidden()? {
            let kind = NotLoadedType::Attribute;
            let hidden = Arc::new(ForbiddenField { field, kind, original_value: Value::Nil });
            let hide = |record: &mut Record| {
                record.put(field, Value::ForbiddenField(hidden.clone()));
            };
            records.iter_mut().for_each(hide);
        }
        Ok(records)
    }
    fn evaluate_field_policies(
        &self,
        _: &Subject,
        fields: &[Atom],
        _: &Value,
        _: Option<Domain>,
    ) -> Result<Vec<(Atom, FieldAccess)>> {
        if self.is_second() {
            let names: Vec<&str> = fields.iter().map(Atom::as_str).collect();
            self.note(json!(["evaluate_field_policies", names]));
        }
        let hidden = if self.is_second() { self.hidden()? } else { None };
        Ok(fields.iter().map(|f| (*f, FieldAccess::Allowed(Some(*f) != hidden))).collect())
    }
    fn protected_fields(&self, _: Resource) -> Vec<Atom> {
        self.hidden().ok().flatten().filter(|_| self.is_second()).into_iter().collect()
    }
    fn exception(&self, reason: ForbiddenReason, own: &AuthorizerState) -> AshError {
        if !self.is_second() {
            return match reason {
                ForbiddenReason::MustPassStrictCheck => {
                    AshError::new(ErrorKind::MustPassStrictCheck)
                }
                _ => forbidden_error(vec![]),
            };
        }
        let reason = match reason {
            ForbiddenReason::Forbidden => ":forbidden",
            ForbiddenReason::MustPassStrictCheck => ":must_pass_strict_check",
            ForbiddenReason::ChangesetDoesntMatchFilter(_) => "{:changeset_doesnt_match_filte",
        };
        self.note(json!(["exception", reason, state(own).step]));
        self.forbid(own)
    }
}
impl Scripted {
    fn forbid(&self, own: &AuthorizerState) -> AshError {
        let text = format!("{} forbids {}", self.name, state(own).action);
        let error = AshError::new(ErrorKind::DomainRequiresActor).with("domain", text);
        forbidden_error(vec![error])
    }
}

/// The authorizers of a resource, in their order.
pub fn authorizers(r: &Json, world: &World<'_>) -> Vec<&'static dyn Authorizer> {
    let of = |name: &Json| match text(name) {
        "policies" => &ash::policy::PolicyAuthorizer as &'static dyn Authorizer,
        name => Scripted::leak(name, &r["scripts"][name], world),
    };
    items(&r["authorizers"]).iter().map(of).collect()
}
