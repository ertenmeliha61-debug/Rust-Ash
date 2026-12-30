//! Deciding checks that are expressed as filters (`Ash.Policy.FilterCheck`).

use super::authorizer::{PolicyState, records_matching};
use super::check::{Check, CheckOutcome, CheckRef, CheckType, FilterCheck, negation};
use crate::actions::read::scope::{CalcScope, add_calc_context_to_expr};
use crate::expr::function::Evaluated;
use crate::expr::{EvalOpts, Expr, TemplateOpts, eval_hydrated, fill_placeholders, fill_template};
use crate::filter::{HydrateContext, hydrate_refs};
use crate::resource::ActionType;
use crate::{Atom, Keyword, Map, Record, Resource, Result, Subject, Value};
use ash_sat::Expression;
use std::any::Any;
use std::collections::HashSet;

pub(super) struct FilterCheckAdapter<T>(pub T);

impl<T: FilterCheck> Check for FilterCheckAdapter<T> {
    fn name(&self) -> Atom {
        self.0.name()
    }
    fn opts(&self) -> Keyword {
        self.0.opts()
    }
    fn init(&self) -> Result<()> {
        self.0.init()
    }
    fn check_type(&self) -> CheckType {
        CheckType::Filter
    }
    fn describe(&self) -> String {
        self.0.describe().unwrap_or_else(|| self.0.name().to_string())
    }
    fn strict_check(&self, actor: &Value, state: &PolicyState) -> Result<CheckOutcome> {
        let filter = self.0.filter(actor, state)?;
        if let Expr::Value(Value::Bool(value)) = filter {
            return Ok(value.into());
        }
        // `^atomic_ref(..)` is only filled in when the changeset is evaluated.
        let filter = fill(&filter, actor, state, false)?;
        let filter = hydrate_refs(&filter, &HydrateContext::new(state.resource))?;
        let filter = add_calc_context_to_expr(&filter, Some(state.resource), &scope(actor, state))?;
        match filter {
            Expr::Value(Value::Bool(value)) => return Ok(value.into()),
            _ if applies_as_filter(&filter, state) => return Ok(CheckOutcome::Unknown),
            Expr::Value(Value::Nil) => return Ok(CheckOutcome::False),
            _ => {}
        }
        // What can not be evaluated is decided by the data layer.
        Ok(match evaluate(&filter, actor, state) {
            Ok(Evaluated::Known(Value::Bool(value))) => value.into(),
            Ok(Evaluated::Known(Value::Nil)) => CheckOutcome::False,
            _ => CheckOutcome::Unknown,
        })
    }
    fn auto_filter(&self, actor: &Value, state: &PolicyState) -> Result<Option<Expr>> {
        fill(&self.0.filter(actor, state)?, actor, state, true).map(Some)
    }
    fn auto_filter_not(&self, actor: &Value, state: &PolicyState) -> Result<Option<Expr>> {
        if let Some(filter) = self.0.reject(actor, state)? {
            return fill(&filter, actor, state, true).map(Some);
        }
        let filter = fill(&self.0.filter(actor, state)?, actor, state, true)?;
        negation(filter, state).map(Some)
    }
    fn check(
        &self,
        actor: &Value,
        records: Vec<Record>,
        _context: &Map,
        state: &PolicyState,
    ) -> Result<Vec<Record>> {
        let filter = fill(&self.0.filter(actor, state)?, actor, state, true)?;
        let matching: HashSet<Map> = records_matching(&records, &filter, &state.match_source())
            .map_err(crate::error::to_error_class)?
            .iter()
            .map(Record::primary_key)
            .collect();
        Ok(records.into_iter().filter(|r| matching.contains(&r.primary_key())).collect())
    }
    fn expand_description(&self, actor: &Value, state: &PolicyState) -> Option<String> {
        let filter = self.0.filter(actor, state).ok()?;
        let filled = fill_with(fill_placeholders, &filter, actor, state, true);
        filled.ok().map(|filter| format!("{filter:?}"))
    }
    fn prefer_expanded_description(&self) -> bool {
        self.0.prefer_expanded_description()
    }
    fn requires_original_data(&self, state: &PolicyState) -> bool {
        self.0.requires_original_data(state)
    }
    fn simplify(&self, this: &CheckRef, resource: Resource) -> Expression<CheckRef> {
        self.0.simplify(this, resource)
    }
    fn implies(&self, this: &CheckRef, other: &CheckRef, resource: Resource) -> bool {
        self.0.implies(this, other, resource)
    }
    fn conflicts(&self, this: &CheckRef, other: &CheckRef, resource: Resource) -> bool {
        self.0.conflicts(this, other, resource)
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(&self.0)
    }
}

/// Replaces the templates in a filter, with the new values of the changeset for `^atomic_ref(..)`
/// when `atomic_refs` is set.
fn fill(expr: &Expr, actor: &Value, state: &PolicyState, atomic_refs: bool) -> Result<Expr> {
    fill_with(fill_template, expr, actor, state, atomic_refs)
}
fn fill_with(
    fill: fn(&Expr, &TemplateOpts<'_>) -> Result<Expr>,
    expr: &Expr,
    actor: &Value,
    state: &PolicyState,
    atomic_refs: bool,
) -> Result<Expr> {
    let arguments = state.arguments();
    let subject = state.subject();
    let nil = Value::Nil;
    fill(
        expr,
        &TemplateOpts {
            actor: Some(actor),
            tenant: Some(subject.and_then(to_tenant).unwrap_or(&nil)),
            args: Some(&arguments),
            context: Some(&state.context),
            private: subject.map(|subject| subject.as_ref().private()),
            changeset: match subject {
                Some(Subject::Changeset(changeset)) if atomic_refs => Some(changeset),
                _ => None,
            },
            as_of: None,
        },
    )
}
fn to_tenant(subject: &Subject) -> Option<&Value> {
    match subject {
        Subject::Query(query) => query.to_tenant.as_ref(),
        Subject::Changeset(changeset) => changeset.to_tenant.as_ref(),
        Subject::ActionInput(input) => input.to_tenant.as_ref(),
    }
}
fn scope(actor: &Value, state: &PolicyState) -> CalcScope {
    let subject = state.subject().map(Subject::as_ref);
    CalcScope {
        actor: Some(actor.clone()),
        authorize: true,
        tenant: subject.and_then(|s| s.tenant().cloned()),
        tracer: subject.map(|s| s.private().tracer.clone()).unwrap_or_default(),
        domain: state.domain,
        source_context: state.context.clone(),
        ..CalcScope::default()
    }
}

/// Whether a filter must be left to the data layer, even when it could be evaluated right away.
fn applies_as_filter(filter: &Expr, state: &PolicyState) -> bool {
    if state.action.type_ != ActionType::Read {
        return false;
    }
    // `now()` has to refer to the instant that is read, which only the data layer query knows.
    let time_travel = state.query().is_some_and(|query| query.as_of.is_some());
    if time_travel && filter.any(&mut is_relative_time) {
        return true;
    }
    let pre_flight = state.subject().is_some_and(|s| s.as_ref().private().pre_flight_authorization);
    !(crate::config::get().no_filter_static_forbidden_reads
        || state.for_fields.is_some()
        || pre_flight)
}
fn is_relative_time(expr: &Expr) -> bool {
    let name = match expr {
        Expr::Function(function) => function.func.name(),
        Expr::Call(call) => call.name,
        _ => return false,
    };
    matches!(name.as_str(), "now" | "today" | "ago" | "from_now")
}

/// Evaluates a filter against what is known about the request.
fn evaluate(filter: &Expr, actor: &Value, state: &PolicyState) -> Result<Evaluated> {
    let mut opts = EvalOpts {
        resource: Some(state.resource),
        actor: Some(actor.clone()),
        unknown_on_unknown_refs: true,
        ..EvalOpts::default()
    };
    let mut filter = filter.clone();
    if let Some(input) = state.action_input() {
        filter = fill(&filter, actor, state, false)?;
        opts.tenant = input.tenant.clone();
    } else if let Some(query) = state.query() {
        opts.tenant = query.tenant.clone();
    } else if let Some(changeset) = state.changeset() {
        filter = fill(&filter, actor, state, true)?;
        opts.tenant = changeset.tenant.clone();
        // The data may be outdated, which is fine to find out whether something *will* be allowed,
        // but not to allow it.
        if changeset.action_type != ActionType::Create && changeset.private.pre_flight_authorization
        {
            opts.record = changeset.data_record().cloned();
        }
    }
    eval_hydrated(&hydrate_refs(&filter, &HydrateContext::new(state.resource))?, &opts)
}
