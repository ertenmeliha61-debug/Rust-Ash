//! The policy authorizer.

use super::check::{CheckRef, CheckType};
use super::formula::{FactKey, Facts, PolicySet, Scenario, Solution};
use super::info;
use super::report::{PolicyBreakdown, ReportOptions};
use super::{
    AccessType, CustomError, Decision, ErrorMessage, ErrorMessageContext, Policy, PrivateFields,
};
use crate::actions::helpers::{data_layer_result, field_visibility_key};
use crate::actions::read::scope::{CalcScope, add_calc_context_to_query};
use crate::authorizer::{
    Authorizer, AuthorizerContext, AuthorizerState, CheckResult, FieldAccess, ForbiddenReason,
    StrictCheckResult, forbidden_error,
};
use crate::config::LogLevel;
use crate::expr::function::Evaluated;
use crate::expr::{EvalOpts, Exists, Expr, Ref, RefField, eval_hydrated};
use crate::filter::{
    Filter, HydrateContext, calculation_expr, hydrate_refs, move_expr_to_relationship_path,
};
use crate::load::LoadStatement;
use crate::query::{Aggregate, QueryCalculation};
use crate::resource::info::Field;
use crate::resource::{ActionType, MultitenancyMode};
use crate::sort::{Sort, SortItem};
use crate::tracer::TracerRef;
use crate::value::{ForbiddenField, NotLoadedType};
use crate::{
    Action, ActionInput, AshError, Atom, Changeset, Domain, Keyword, Map, Opts, Query, Record,
    Resource, Result, Subject, SubjectRef, TypeRef, Value, atom,
};
use ash_sat::Expression;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Authorizes requests with the `policies` of a resource. Add it to `authorizers`.
pub struct PolicyAuthorizer;

/// What the authorizer knows about a request. Given to checks.
#[derive(Clone)]
pub struct PolicyState {
    /// `nil` when there is none.
    pub actor: Value,
    pub resource: Resource,
    pub action: Arc<Action>,
    pub domain: Option<Domain>,
    /// The context of the request, without the part that Ash manages. For that part, see
    /// [`SubjectRef::private`] of the [`PolicyState::subject`].
    pub context: Map,
    subject: Option<Arc<Subject>>,
    /// The changeset that is applied to the records of a query, when `subject` is that query.
    atomic_changeset: Option<Arc<Changeset>>,
    /// The records that are checked, for runtime checks.
    pub data: Option<Vec<Record>>,
    /// The policies that have to be satisfied.
    pub policies: Arc<PolicySet>,
    /// The outcome of the checks that ran.
    pub facts: Facts,
    /// The ways to satisfy the policies that are still open.
    pub scenarios: Vec<Scenario>,
    /// Set while field policies are evaluated.
    pub for_fields: Option<Vec<Atom>>,
    /// What remained of the policies after the strict checks.
    pub(super) solver_statement: Option<Expression<CheckRef>>,
    /// The results of the checks that ran on `data`.
    data_facts: HashMap<FactKey, RecordFacts>,
    /// The primary keys of records for which a filter check can not be decided.
    undecidable: HashSet<Map>,
    /// The scenarios behind [`StrictCheckResult::FilterAndCheck`]: every record that is checked
    /// matches the filter of at least one of them.
    matched: Vec<Scenario>,
    /// Whether the outcome was [`StrictCheckResult::FilterAndCheck`].
    checks_manually: bool,
}

impl PolicyState {
    pub fn new(
        actor: Value,
        resource: Resource,
        action: Arc<Action>,
        domain: Option<Domain>,
    ) -> Self {
        let policies = info::policies_for_action(domain, resource, &action);
        PolicyState {
            actor,
            resource,
            action,
            domain,
            context: Map::new(),
            subject: None,
            atomic_changeset: None,
            data: None,
            policies,
            facts: Facts::default(),
            scenarios: vec![],
            for_fields: None,
            solver_statement: None,
            data_facts: HashMap::new(),
            undecidable: HashSet::new(),
            matched: vec![],
            checks_manually: false,
        }
    }
    pub fn with_subject(mut self, subject: impl Into<Subject>) -> Self {
        self.set_subject(Some(Arc::new(subject.into())));
        self
    }
    /// Solves other policies than the ones of the resource.
    pub fn with_policies(mut self, policies: PolicySet) -> Self {
        self.policies = Arc::new(policies);
        self
    }
    /// The state that was used for a request, to describe its checks.
    pub(super) fn for_description(of: &PolicyBreakdown, subject: Option<Arc<Subject>>) -> Self {
        let mut state = PolicyState {
            actor: of.actor.clone(),
            resource: of.resource,
            action: of.action.clone(),
            domain: of.domain,
            context: Map::new(),
            subject: None,
            atomic_changeset: None,
            data: None,
            policies: of.policies.clone(),
            facts: Facts::default(),
            scenarios: vec![],
            for_fields: of.for_fields.clone(),
            solver_statement: None,
            data_facts: HashMap::new(),
            undecidable: HashSet::new(),
            matched: vec![],
            checks_manually: false,
        };
        state.set_subject(subject);
        state
    }

    /// The query, changeset or action input that is authorized.
    pub fn subject(&self) -> Option<&Subject> {
        self.subject.as_deref()
    }
    pub(super) fn shared_subject(&self) -> Option<Arc<Subject>> {
        self.subject.clone()
    }
    pub fn query(&self) -> Option<&Query> {
        self.subject()?.as_ref().as_query()
    }
    /// The changeset, also when it is about to be applied to all records of a query.
    pub fn changeset(&self) -> Option<&Changeset> {
        self.atomic_changeset.as_deref().or_else(|| self.subject()?.as_ref().as_changeset())
    }
    pub fn action_input(&self) -> Option<&ActionInput> {
        self.subject()?.as_ref().as_action_input()
    }
    /// The arguments of the changeset, query or action input.
    pub fn arguments(&self) -> Map {
        let arguments = match (self.changeset(), self.query(), self.action_input()) {
            (Some(changeset), ..) => &changeset.arguments,
            (_, Some(query), _) => &query.arguments,
            (.., Some(input)) => &input.arguments,
            _ => return Map::new(),
        };
        Map::from(arguments)
    }

    fn set_subject(&mut self, subject: Option<Arc<Subject>>) {
        self.context =
            subject.as_ref().map(|s| s.as_ref().as_ref().context().clone()).unwrap_or_default();
        self.subject = subject;
    }
    fn apply_context(&mut self, context: &AuthorizerContext) {
        self.set_subject(context.subject.clone());
        self.atomic_changeset = context.changeset.clone();
        if context.domain != self.domain {
            self.domain = context.domain;
            self.policies = info::policies_for_action(self.domain, self.resource, &self.action);
        }
    }
    pub(super) fn match_source(&self) -> MatchSource<'_> {
        MatchSource {
            resource: self.resource,
            domain: self.domain,
            actor: &self.actor,
            subject: self.subject().map(Subject::as_ref),
            action: Some(&self.action),
            tracer: vec![],
        }
    }
    fn private_authorizer_log(&self) -> bool {
        self.subject().is_some_and(|s| s.as_ref().private().authorizer_log)
    }

    /// Logs how a request was authorized, when that is asked for.
    fn log_success(&self, filter: Option<&Expr>) {
        let level = crate::config::get()
            .log_successful_policy_breakdowns
            .or_else(|| self.private_authorizer_log().then_some(LogLevel::Info));
        let Some(level) = level else { return };
        crate::config::log_with(level, || {
            let breakdown = PolicyBreakdown {
                filter: filter.cloned(),
                solver_statement: None,
                ..PolicyBreakdown::new(self)
            };
            let explanation = breakdown.explain(&ReportOptions { success: true, help_text: false });
            let name = self.action.name;
            format!("Successful authorization: {:?}.{name}\n{explanation}", self.resource)
        });
    }

    /// The error for a request that the policies do not allow. A policy with an `error_message`
    /// can replace it.
    fn exception(&self, breakdown: PolicyBreakdown) -> AshError {
        let responsible = self.policies.responsible_for_forbidden(&self.facts);
        let message = responsible.and_then(|(policy, _)| policy.error_message.as_ref());
        let custom = match (message, self.subject()) {
            (Some(ErrorMessage::Text(text)), _) => CustomError::Message(text.clone()),
            (Some(ErrorMessage::Function(function)), Some(subject)) => function(
                subject,
                &ErrorMessageContext {
                    resource: self.resource,
                    action: Some(self.action.clone()),
                    actor: Some(self.actor.clone()).filter(|actor| !actor.is_nil()),
                    domain: self.domain,
                    tenant: subject.as_ref().tenant().cloned(),
                },
            ),
            _ => return breakdown.into_error(),
        };
        match custom {
            CustomError::Error(error) => error,
            CustomError::Message(message) => {
                PolicyBreakdown { custom_message: Some(message), ..breakdown }.into_error()
            }
        }
    }
}

// --------------------------------------------------------------------------------- Strict check

/// The outcome of solving policies without data.
enum Strict {
    Authorized,
    Filter(Expr),
    FilterAndContinue(Expr),
    /// The records that match still have to pass the manual checks of policies with the access type
    /// [`AccessType::Filter`].
    FilterAndCheck(Expr),
    Continue,
    Forbidden(AshError),
}

impl PolicyState {
    /// Solves the policies. `purpose` describes what field policies are evaluated for.
    fn strict_check(&mut self, purpose: Option<&'static str>) -> Result<Strict> {
        let scenarios = match self.solve()? {
            Solution::Decided(true) => return Ok(Strict::Authorized),
            Solution::Decided(false) => vec![],
            Solution::Scenarios(scenarios) => {
                scenarios.into_iter().filter(|s| self.is_possible(s)).collect()
            }
        };
        if scenarios.is_empty() {
            return self.forbid(purpose);
        }
        let decided = |scenario: &Scenario| {
            scenario.iter().all(|(check, wanted)| self.facts.get(check) == Some(*wanted))
        };
        if scenarios.iter().any(decided) {
            return Ok(Strict::Authorized);
        }
        self.scenarios = scenarios;
        self.strict_filter()
    }

    /// Solves the field policies of fields that share them.
    fn check_fields(
        &mut self,
        policies: &Arc<PolicySet>,
        fields: &[Atom],
        purpose: &'static str,
    ) -> Result<FieldAccess> {
        let own_policies = std::mem::replace(&mut self.policies, policies.clone());
        self.for_fields = Some(fields.to_vec());
        let outcome = self.strict_check(Some(purpose));
        if matches!(outcome, Ok(Strict::Authorized | Strict::Filter(_))) {
            self.log_success(None);
        }
        self.policies = own_policies;
        self.for_fields = None;
        match outcome? {
            Strict::Authorized => Ok(FieldAccess::Allowed(true)),
            Strict::Forbidden(_) => Ok(FieldAccess::Allowed(false)),
            Strict::Filter(filter) => Ok(FieldAccess::Filter(filter)),
            Strict::Continue | Strict::FilterAndContinue(_) | Strict::FilterAndCheck(_) => {
                Err(forbidden_error(vec![AshError::framework(format!(
                    "Field policies must currently use only filter checks or simple checks. The \
                     field policies of {:?} for {fields:?} need a runtime check.",
                    self.resource
                ))]))
            }
        }
    }

    /// Whether nothing in a scenario is known to be different, or can not be found out any more.
    fn is_possible(&self, scenario: &Scenario) -> bool {
        scenario.iter().all(|(check, wanted)| match self.facts.get(check) {
            Some(value) => value == *wanted,
            None => check.access_type != Some(AccessType::Strict),
        })
    }

    fn forbid(&mut self, purpose: Option<&'static str>) -> Result<Strict> {
        let is_read = self.action.type_ == ActionType::Read;
        // The checks that this runs are not the reason, so breakdowns do not show their outcome.
        if is_read && !self.policies.is_empty() && !self.clone().is_forbidden_by_strict_policy()? {
            return Ok(Strict::Filter(false.into()));
        }
        let mut breakdown = PolicyBreakdown::new(self);
        breakdown.scenarios = vec![];
        breakdown.context_description = purpose;
        Ok(Strict::Forbidden(self.exception(breakdown)))
    }

    /// Whether a read that can not return anything is an error. Unless configured otherwise, it
    /// always is.
    fn is_forbidden_by_strict_policy(&mut self) -> Result<bool> {
        if crate::config::get().no_filter_static_forbidden_reads || self.for_fields.is_some() {
            return Ok(true);
        }
        let policies = self.policies.clone();
        let mut any_applies = false;
        for policy in policies.iter() {
            let mut applies = true;
            for check in &policy.condition {
                applies = applies && self.decide(check)? == Some(true);
            }
            any_applies |= applies;
            if applies
                && policy.access_type == Some(AccessType::Strict)
                && !self.is_authorized_strictly(policy)?
            {
                return Ok(true);
            }
        }
        Ok(!any_applies)
    }
    /// Whether the checks of a policy authorize without any that depends on data coming first.
    fn is_authorized_strictly(&mut self, policy: &Policy) -> Result<bool> {
        for check in &policy.checks {
            let outcome = self.decide(&check.check)?;
            match check.effect.decide(outcome) {
                Decision::Unknown if outcome.is_some() => {}
                decision => return Ok(decision == Decision::Authorized),
            }
        }
        Ok(false)
    }

    /// Turns the open scenarios into a filter. What can not be decided that way is left for
    /// runtime checks.
    fn strict_filter(&mut self) -> Result<Strict> {
        let as_filter = |check: &CheckRef| {
            check.access_type == Some(AccessType::Filter) || self.facts.get(check).is_some()
        };
        let (filterable, mut remaining): (Vec<Scenario>, Vec<Scenario>) = self
            .scenarios
            .iter()
            .cloned()
            .partition(|scenario| scenario.iter().all(|(check, _)| as_filter(check)));

        let mut filters: Vec<Expr> = vec![];
        let mut matched: Vec<Scenario> = vec![];
        for scenario in filterable {
            match self.scenario_filter(&scenario)? {
                Some(filter) => {
                    if !filter.is_false() {
                        matched.push(scenario);
                    }
                    filters.push(filter);
                }
                None => remaining.push(scenario),
            }
        }
        if remaining.is_empty() {
            let filter = match filters.into_iter().reduce(Expr::or) {
                None => return Ok(Strict::Authorized),
                Some(filter) => self.parse_filter(filter)?,
            };
            let decides = matched.iter().all(|scenario| self.filter_decides(scenario));
            return if decides { Ok(filter) } else { self.check_manually(filter, matched) };
        }

        // Some records need a runtime check. What every scenario requires is a filter anyway.
        let (required, open) = self.required_filters(self.scenarios.clone())?;
        let Some(filter) = required.into_iter().reduce(Expr::and) else {
            return Ok(Strict::Continue);
        };
        // One scenario is enough, so when nothing is left of one of them, the filter decides.
        let filter_decides =
            self.action.type_ == ActionType::Read && open.iter().any(Vec::is_empty);
        // A manual read may ignore the filter, so its records are checked against all of it.
        if !self.action.is_manual() {
            self.scenarios = open;
        }
        match self.parse_filter(filter)? {
            Strict::Filter(filter) if !filter_decides => Ok(Strict::FilterAndContinue(filter)),
            Strict::Authorized if !filter_decides => Ok(Strict::Continue),
            decided => Ok(decided),
        }
    }

    /// Whether nothing remains to be checked on the records that match the filter of a scenario.
    /// Manual checks have no filter, so they do remain, unless the policies are satisfied whatever
    /// their outcome is.
    fn filter_decides(&self, scenario: &Scenario) -> bool {
        let is_open = |check: &CheckRef| {
            check.check_type() != CheckType::Filter && self.facts.get(check).is_none()
        };
        if !scenario.iter().any(|(check, _)| is_open(check)) {
            return true;
        }
        let outcome = |check: &CheckRef| {
            let required = || scenario.iter().find(|(other, _)| other == check);
            self.facts.get(check).or_else(|| Some(required().filter(|(c, _)| !is_open(c))?.1))
        };
        self.policies.expression().partial_eval(&outcome) == Some(true)
    }
    /// Leaves the manual checks for the records that match the filter.
    fn check_manually(&mut self, filter: Strict, matched: Vec<Scenario>) -> Result<Strict> {
        if crate::config::get().ignore_undecided_manual_checks {
            return Ok(filter);
        }
        self.checks_manually = true;
        // Checks that say that they are simple can not look at records.
        let can_run = |(check, _): &(CheckRef, bool)| {
            check.check_type() != CheckType::Simple || self.facts.get(check).is_some()
        };
        let scenarios: Vec<Scenario> = self
            .scenarios
            .iter()
            .filter(|scenario| scenario.iter().all(can_run))
            .cloned()
            .collect();
        // A manual read may ignore the filter, which otherwise ensures what every scenario requires.
        self.scenarios = if self.action.is_manual() {
            scenarios
        } else {
            if matched.iter().flatten().all(can_run) {
                self.matched = matched;
            }
            self.required_filters(scenarios)?.1
        };
        Ok(match filter {
            Strict::Authorized => Strict::FilterAndCheck(true.into()),
            Strict::Filter(filter) => Strict::FilterAndCheck(filter),
            other => other,
        })
    }
    fn parse_filter(&self, filter: Expr) -> Result<Strict> {
        Ok(match Filter::parse(self.resource, filter)?.expression {
            Some(filter) => Strict::Filter(filter),
            None => Strict::Authorized,
        })
    }

    /// The filter for a scenario. `None` when one of its checks has no filter.
    fn scenario_filter(&self, scenario: &Scenario) -> Result<Option<Expr>> {
        let mut filter: Option<Expr> = None;
        for (check, wanted) in scenario {
            if check.check_type() != CheckType::Filter
                || !matches!(check.access_type, Some(AccessType::Filter | AccessType::Runtime))
                || self.facts.get(check) == Some(*wanted)
            {
                continue;
            }
            let Some(own) = self.auto_filter(check, *wanted)? else { return Ok(None) };
            filter = Some(match filter {
                Some(filter) => filter.and(own),
                None => own,
            });
        }
        let is_open = |check: &CheckRef| {
            check.check_type() != CheckType::Filter && self.facts.get(check).is_none()
        };
        let Some((open, _)) = scenario.iter().find(|(check, _)| is_open(check)) else {
            return Ok(Some(filter.unwrap_or_else(|| false.into())));
        };
        let is_ignored = crate::config::get().ignore_undecided_manual_checks;
        let looks_at_record =
            !is_ignored && self.action.type_ != ActionType::Read && self.for_fields.is_none();
        let consequence = match &filter {
            Some(_) if is_ignored => "is ignored",
            // What is written is checked. A read would have to look at everything there is.
            None if looks_at_record => return Ok(Some(true.into())),
            None => "does not allow anything on its own",
            Some(_) => return Ok(filter),
        };
        crate::config::log_with(LogLevel::Warn, || {
            format!(
                "The check `{}` of a policy for {:?} can not be decided without data, so it \
                 {consequence}. Use `access_type :runtime` for policies with such checks.",
                open.describe(),
                self.resource
            )
        });
        Ok(Some(filter.unwrap_or_else(|| false.into())))
    }
    fn auto_filter(&self, check: &CheckRef, wanted: bool) -> Result<Option<Expr>> {
        let filter = if wanted {
            check.auto_filter(&self.actor, self)
        } else {
            check.auto_filter_not(&self.actor, self)
        };
        let filter = filter.map_err(|error| {
            error.bread_crumb(format!(
                "Creating filter for check: {} on resource: {:?}",
                check.describe(),
                self.resource
            ))
        })?;
        // Filters that are `nil` do not match anything.
        Ok(filter.map(|filter| if filter.is_nil() { false.into() } else { filter }))
    }

    /// The filters that every scenario requires, and the scenarios without them.
    fn required_filters(&self, mut scenarios: Vec<Scenario>) -> Result<(Vec<Expr>, Vec<Scenario>)> {
        let mut filters = vec![];
        loop {
            let required = scenarios
                .first()
                .into_iter()
                .flatten()
                .find(|item| {
                    item.0.check_type() == CheckType::Filter
                        && scenarios.iter().all(|scenario| scenario.contains(item))
                })
                .cloned();
            let Some((check, wanted)) = required else { break };
            let Some(filter) = self.auto_filter(&check, wanted)? else { break };
            filters.push(filter);
            for scenario in &mut scenarios {
                scenario.retain(|(other, _)| *other != check);
            }
        }
        Ok((filters, scenarios))
    }
}

// -------------------------------------------------------------------------------- Runtime check

impl PolicyState {
    /// The records that satisfy the policies, or `None` when all of them do.
    fn check_data(&mut self) -> Result<Option<Vec<Record>>> {
        let records = self.data.clone().unwrap_or_default();
        let mut allowed = Vec::with_capacity(records.len());
        for record in &records {
            if self.check_record(&record.primary_key())? {
                allowed.push(record.clone());
            }
        }
        if !self.checks_manually {
            self.log_success(None);
        }
        Ok((allowed.len() != records.len()).then_some(allowed))
    }

    /// Whether the manual checks allow every scenario that the record can have been found with. Then
    /// its filters do not have to be decided again to find out with which one it was.
    fn passes_manual_checks(&mut self, key: &Map) -> Result<bool> {
        for (check, wanted) in self.matched.clone().into_iter().flatten() {
            if check.check_type() == CheckType::Filter {
                continue;
            }
            if self.holds_for(&check, wanted, key).is_none() {
                self.run_check(&check)?;
            }
            if self.holds_for(&check, wanted, key) != Some(true) {
                return Ok(false);
            }
        }
        Ok(!self.matched.is_empty())
    }

    /// Runs checks until a scenario applies to the record, or none can any more.
    fn check_record(&mut self, key: &Map) -> Result<bool> {
        if self.passes_manual_checks(key)? {
            return Ok(true);
        }
        loop {
            if self.undecidable.contains(key) {
                return Ok(false);
            }
            let mut next = None;
            let mut authorized = false;
            for scenario in &self.scenarios {
                let mut open = None;
                let mut possible = true;
                for (check, wanted) in scenario {
                    match self.holds_for(check, *wanted, key) {
                        Some(true) => {}
                        Some(false) => possible = false,
                        None => open = open.or(Some(check)),
                    }
                }
                match open {
                    _ if !possible => {}
                    None => authorized = true,
                    Some(check) => next = next.or(Some(check.clone())),
                }
            }
            match next {
                _ if authorized => return Ok(true),
                None => return Ok(false),
                Some(check) => self.run_check(&check)?,
            }
        }
    }
    /// Whether a check has the wanted result for a record. `None` when it did not run yet.
    fn holds_for(&self, check: &CheckRef, wanted: bool, key: &Map) -> Option<bool> {
        self.facts.get(check).map(|result| result == wanted).or_else(|| {
            let facts = self.data_facts.get(&FactKey::new(check))?;
            Some(if wanted { &facts.passed } else { &facts.failed }.contains(key))
        })
    }

    /// Runs a check on all records.
    fn run_check(&mut self, check: &CheckRef) -> Result<()> {
        if check.check_type() == CheckType::Simple {
            return Err(AshError::framework(format!(
                "`{}` has to be decided without looking at data",
                check.describe()
            )));
        }
        // The filters of a policy are decided at the same time as its manual checks.
        let safe = self.action.type_ == ActionType::Read
            || self.checks_manually
            || crate::data_layer::in_transaction(self.resource);
        if !safe {
            return Err(AshError::framework(
                "Attempted to use a `check/4` function on a non-read action with a resource who's \
                 data layer does\nnot support transactions or is not currently in a transaction. \
                 This means that you have a policy\nset to `access_type :runtime` that is unsafe \
                 to be set as such. Authorization over\ncreate/update/destroy actions for \
                 resources that don't support transactions must only be done with\nfilter and/or \
                 strict checks.\n",
            ));
        }
        let records = self.records_for_check()?;
        let passed =
            primary_keys(&check.check(&self.actor, records.clone(), &self.context, self)?);
        let others: Vec<Record> =
            records.into_iter().filter(|record| !passed.contains(&record.primary_key())).collect();
        let failed = match check.check_type() {
            CheckType::Filter if !others.is_empty() => self.failing_filter(check, &others)?,
            _ => primary_keys(&others),
        };
        self.data_facts.insert(FactKey::new(check), RecordFacts { passed, failed });
        Ok(())
    }
    /// The records that a filter check fails for, of the ones that it does not pass for.
    fn failing_filter(&mut self, check: &CheckRef, records: &[Record]) -> Result<HashSet<Map>> {
        let outside = self.out_of_scope(records)?;
        // A check that has no filter has looked at the records itself.
        if !outside.is_empty()
            && let Some(filter) = check.auto_filter(&self.actor, self)?
        {
            let filter = hydrate_refs(&filter, &HydrateContext::new(self.resource))?;
            let undecidable =
                outside.iter().filter(|record| self.matches(record, &filter) != Some(false));
            self.undecidable.extend(primary_keys(undecidable));
        }
        let key = FactKey::new(check);
        let is_filter = |(other, _): &(CheckRef, bool)| {
            other.access_type == Some(AccessType::Filter) && FactKey::new(other) == key
        };
        let is_filter = self.checks_manually && self.scenarios.iter().flatten().any(is_filter);
        let negated = if is_filter { self.auto_filter(check, false)? } else { None };
        let Some(negated) = negated else { return Ok(primary_keys(records)) };
        // As in a filter, a check that is `nil` neither passes nor fails.
        let mut failed = primary_keys(&records_matching(records, &negated, &self.match_source())?);
        let negated = hydrate_refs(&negated, &HydrateContext::new(self.resource))?;
        let failing = outside.iter().filter(|record| self.matches(record, &negated) == Some(true));
        failed.extend(primary_keys(failing));
        Ok(failed)
    }
    /// A filter never finds records outside of the tenant and of the `base_filter` of the resource,
    /// which does not mean that they do not match it.
    fn out_of_scope(&self, records: &[Record]) -> Result<Vec<Record>> {
        if self.resource.base_filter().is_none() && self.resource.multitenancy_strategy().is_none()
        {
            return Ok(vec![]);
        }
        let found = records_matching(records, &true.into(), &self.match_source())?;
        let found = primary_keys(&found);
        Ok(records.iter().filter(|r| !found.contains(&r.primary_key())).cloned().collect())
    }
    /// Whether a record matches a filter, as far as its own values tell.
    fn matches(&self, record: &Record, filter: &Expr) -> Option<bool> {
        let opts = EvalOpts {
            record: Some(record.clone()),
            resource: Some(self.resource),
            actor: Some(self.actor.clone()),
            unknown_on_unknown_refs: true,
            ..EvalOpts::default()
        };
        match eval_hydrated(filter, &opts) {
            Ok(Evaluated::Known(value)) => Some(value.is_truthy()),
            _ => None,
        }
    }

    /// Checks read the attributes of the records, so they get all of them, also when the read
    /// selected fewer.
    fn records_for_check(&self) -> Result<Vec<Record>> {
        let data = self.data.clone().unwrap_or_default();
        let missing: Vec<Atom> = self
            .resource
            .attribute_names()
            .into_iter()
            .filter(|name| data.iter().any(|r| r.get(*name).is_some_and(Value::is_not_loaded)))
            .collect();
        if missing.is_empty() {
            return Ok(data);
        }
        let source = self.match_source();
        let mut query = Query::new(self.resource);
        query.domain = self.domain;
        query.select = Some(vec![]);
        // Made by the authorizer, so it is allowed when the domain requires authorization, and it
        // sees the same tenants as the action.
        query.private.internal = true;
        query.private.multitenancy = source.multitenancy();
        let opts = Opts {
            reuse_values: Some(true),
            authorize: Some(false),
            domain: self.domain,
            tenant: source.tenant(),
            as_of: source.as_of(),
            ..Opts::default()
        };
        crate::load_query(data, query.load(missing), opts)
    }
}

/// The primary keys of the records that a check has a result for.
#[derive(Clone, Debug)]
struct RecordFacts {
    passed: HashSet<Map>,
    failed: HashSet<Map>,
}
fn primary_keys<'a>(records: impl IntoIterator<Item = &'a Record>) -> HashSet<Map> {
    records.into_iter().map(Record::primary_key).collect()
}

/// What [`records_matching`] needs to know about the action.
#[derive(Clone)]
pub(crate) struct MatchSource<'a> {
    pub resource: Resource,
    pub domain: Option<Domain>,
    pub actor: &'a Value,
    pub subject: Option<SubjectRef<'a>>,
    pub action: Option<&'a Action>,
    pub tracer: Vec<TracerRef>,
}
impl MatchSource<'_> {
    fn tenant(&self) -> Option<Value> {
        self.subject.and_then(|subject| subject.tenant().cloned())
    }
    /// The instant that is read or written.
    fn as_of(&self) -> Option<crate::AsOf> {
        match self.subject? {
            SubjectRef::Query(query) => query.as_of.clone(),
            SubjectRef::Changeset(changeset) => {
                changeset.as_of.as_ref()?.write_instant().map(crate::AsOf::from)
            }
            SubjectRef::ActionInput(_) => None,
        }
    }
    fn multitenancy(&self) -> Option<MultitenancyMode> {
        use crate::actions::helpers::shared_multitenancy;
        let own = match self.subject {
            Some(SubjectRef::Query(query)) => shared_multitenancy(query),
            Some(SubjectRef::Changeset(changeset)) => shared_multitenancy(changeset),
            Some(SubjectRef::ActionInput(input)) => shared_multitenancy(input),
            None => None,
        };
        own.or_else(|| self.action.map(|action| action.multitenancy))
    }
}

/// The records that a filter is true for, decided by the data layer like the action would decide
/// it: for its actor, in its tenant, with its context, and at its point in time. The filters and
/// preparations of read actions do not apply.
pub(crate) fn records_matching(
    records: &[Record],
    filter: &Expr,
    source: &MatchSource<'_>,
) -> Result<Vec<Record>> {
    let resource = source.resource;
    let source_context = source.subject.map(|s| s.context().clone()).unwrap_or_default();
    let parent_stack = match source.subject {
        Some(SubjectRef::Query(query)) => crate::actions::read::scope::parent_stack(query),
        _ => vec![],
    };
    let mut query = Query::new(resource).set_tenant(source.tenant());
    query.domain = source.domain;
    query.as_of = source.as_of();
    query.private.actor = Some(source.actor.clone());
    query.private.internal = true;
    query.private.multitenancy = source.multitenancy();
    let query = query
        .filter(crate::can::pkey_filter(records, resource.primary_key()))
        .filter(filter.clone());
    if let Some(error) = query.to_error() {
        return Err(error);
    }
    let query = crate::actions::read::handle_multitenancy(query)?;
    let scope = CalcScope {
        actor: Some(source.actor.clone()),
        authorize: true,
        tenant: source.tenant(),
        tracer: source.tracer.clone(),
        domain: source.domain,
        parent_stack,
        source_context,
        ..CalcScope::default()
    };
    let query = add_calc_context_to_query(query, &scope.expand())?.data_layer_query()?;
    data_layer_result(crate::data_layer::run_query(query, resource))
}

// ------------------------------------------------------------------------------- Field policies

/// Evaluates expressions for records: with their loaded values when that is possible, and
/// otherwise in the data layer. Returns the result for each expression and record.
pub(crate) fn evaluate_on_records(
    records: Vec<Record>,
    expressions: &[Expr],
    opts: &Opts,
) -> Result<(Vec<Record>, Vec<Vec<bool>>)> {
    let key = |index: usize| {
        Value::tuple([Value::Atom(atom!("__ash_field_auth_check__")), Value::from(index)])
    };
    let calculations = expressions
        .iter()
        .enumerate()
        .map(|(index, expression)| boolean_calculation(key(index), expression.clone(), opts))
        .collect::<Result<Vec<_>>>()?;
    let load_opts = Opts { authorize: Some(false), reuse_values: Some(true), ..opts.clone() };
    let Some(resource) = records.first().map(|record| record.resource) else {
        return Ok((records, vec![vec![]; expressions.len()]));
    };
    let mut query = Query::new(resource).select(&[]).load(LoadStatement::from(calculations));
    query.private.internal = true;
    let mut records = crate::load_query(records, query, load_opts)?;
    let results = (0..expressions.len())
        .map(|index| {
            let key = key(index);
            let truthy =
                |r: &mut Record| r.calculations.remove(&key).is_some_and(|v| v.is_truthy());
            records.iter_mut().map(truthy).collect()
        })
        .collect();
    Ok((records, results))
}
fn boolean_calculation(name: Value, expr: Expr, opts: &Opts) -> Result<QueryCalculation> {
    let type_ = Some(TypeRef::from("boolean"));
    let mut calculation = QueryCalculation::from_expr(name, expr, type_, Keyword::new())?;
    calculation.context.base.actor = opts.actor.clone();
    calculation.context.base.tenant = opts.tenant.clone();
    calculation.context.base.source_context = opts.context.clone().unwrap_or_default();
    Ok(calculation)
}

/// Groups fields by the field policies that they share. Primary keys are always visible, so they
/// are left out.
fn group_by_policies(
    resource: Resource,
    fields: &[Atom],
) -> Vec<(Option<Arc<PolicySet>>, Vec<Atom>)> {
    let mut groups: Vec<(Option<Arc<PolicySet>>, Vec<Atom>)> = vec![];
    for field in fields.iter().filter(|field| !resource.primary_key().contains(field)) {
        let policies = info::field_policies_for_field(resource, *field);
        let same = |group: &Option<Arc<PolicySet>>| match (group, &policies) {
            (Some(left), Some(right)) => Arc::ptr_eq(left, right),
            (left, right) => left.is_none() && right.is_none(),
        };
        match groups.iter_mut().find(|(group, _)| same(group)) {
            Some((_, fields)) => fields.push(*field),
            None => groups.push((policies, vec![*field])),
        }
    }
    groups
}
/// The visibility of private fields that have no field policies.
fn private_fields_visible(resource: Resource) -> bool {
    info::private_fields_policy(resource) == PrivateFields::Show
}
/// The attributes, calculations and aggregates that field policies can apply to.
fn authorized_fields(resource: Resource) -> impl Iterator<Item = Atom> {
    let only_public = private_fields_visible(resource);
    resource
        .fields()
        .into_iter()
        .filter(move |field| {
            !matches!(field, Field::Relationship(_)) && (!only_public || field.is_public())
        })
        .map(|field| field.name())
}

fn hide(record: &mut Record, fields: &[Atom]) {
    for field in fields {
        let kind = match record.resource.field(*field) {
            Some(Field::Aggregate(_)) => NotLoadedType::Aggregate,
            Some(Field::Calculation(_)) => NotLoadedType::Calculation,
            _ => NotLoadedType::Attribute,
        };
        let forbidden = ForbiddenField { field: *field, kind, original_value: Value::Nil };
        record.put(*field, Value::ForbiddenField(Arc::new(forbidden)));
    }
}

/// Where a ref in a filter is, while the refs are rewritten.
#[derive(Clone)]
struct Scope {
    resource: Resource,
    action: Arc<Action>,
    domain: Option<Domain>,
    accessing_from: Option<(Resource, Atom)>,
}
/// Rewrites the refs of user input in filters and sorts, so that fields that the actor may not see
/// are `nil`.
struct FieldRewriter<'a> {
    actor: &'a Value,
    tenant: Option<Value>,
    /// The innermost scope comes last.
    stack: Vec<Scope>,
    /// One state for each way that a resource is reached.
    states: Vec<((Resource, Atom, Option<(Resource, Atom)>), PolicyState)>,
}
impl<'a> FieldRewriter<'a> {
    fn new(state: &'a PolicyState) -> Self {
        let query = state.query();
        let action = query.and_then(|q| q.action.clone()).unwrap_or_else(|| state.action.clone());
        let key = (state.resource, action.name, None);
        let domain = query.and_then(|q| q.domain).or(state.domain);
        FieldRewriter {
            actor: &state.actor,
            tenant: query.and_then(|q| q.tenant.clone()),
            stack: vec![Scope { resource: state.resource, action, domain, accessing_from: None }],
            states: vec![(key, state.clone())],
        }
    }
    fn within<T>(&mut self, scope: Scope, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.stack.push(scope);
        let result = f(self);
        self.stack.pop();
        result
    }
    fn scope(&self) -> &Scope {
        self.stack.last().expect("there is always the scope of the query")
    }

    fn rewrite(&mut self, expr: &Expr) -> Result<Expr> {
        crate::process::with_stack(|| self.rewrite_parts(expr))
    }
    fn rewrite_parts(&mut self, expr: &Expr) -> Result<Expr> {
        match expr {
            Expr::Bool(op, left, right) => {
                let left = self.rewrite(left)?;
                Ok(crate::filter::optimized(*op, left, self.rewrite(right)?))
            }
            Expr::Parent(inner) => {
                let current = if self.stack.len() > 1 { self.stack.pop() } else { None };
                let inner = self.rewrite(inner);
                self.stack.extend(current);
                Ok(Expr::Parent(Arc::new(inner?)))
            }
            Expr::Exists(exists) => {
                let scope = self.exists_scope(exists)?;
                let expr = self.within(scope, |this| this.rewrite(&exists.expr))?;
                Ok(Expr::Exists(Arc::new(Exists { expr, ..(**exists).clone() })))
            }
            Expr::Ref(reference) if reference.input => self.rewrite_ref(reference),
            other => other.try_map_children(&mut |child| self.rewrite(child)),
        }
    }
    fn exists_scope(&self, exists: &Exists) -> Result<Scope> {
        let current = self.scope();
        if let Some(resource) = &exists.resource {
            let resource = resource.get();
            return Ok(Scope {
                resource,
                action: resource.require_primary_action(ActionType::Read)?.clone(),
                domain: resource.domain().or(current.domain),
                accessing_from: None,
            });
        }
        let path = [&exists.at_path[..], &exists.path].concat();
        self.related_scope(&path)
    }
    /// The scope at the end of a path of relationships.
    fn related_scope(&self, path: &[Atom]) -> Result<Scope> {
        let current = self.scope();
        if path.is_empty() {
            return Ok(current.clone());
        }
        let relationship = current.resource.relationship_at(path).ok_or_else(|| {
            AshError::framework(format!("no relationship {path:?} on {:?}", current.resource))
        })?;
        let resource = relationship.destination();
        let action = match relationship.read_action.and_then(|name| resource.action(name)) {
            Some(action) => action,
            None => resource.require_primary_action(ActionType::Read)?,
        };
        Ok(Scope {
            resource,
            action: action.clone(),
            domain: current.domain,
            // A longer path may be an expanded `through`. Using its last relationship would reveal
            // fields that loading the `through` hides.
            accessing_from: (path.len() == 1).then(|| (current.resource, relationship.name)),
        })
    }

    fn rewrite_ref(&mut self, reference: &Arc<Ref>) -> Result<Expr> {
        let unchanged = || Expr::Ref(reference.clone());
        let Some(name) = resource_field(&reference.field) else {
            return Ok(match &reference.field {
                RefField::Aggregate(aggregate) => {
                    let aggregate = self.rewrite_aggregate(reference, aggregate)?;
                    let field = RefField::Aggregate(Arc::new(aggregate));
                    Expr::reference(Ref { field, ..Ref::clone(reference) })
                }
                _ => unchanged(),
            });
        };
        let scope = self.related_scope(&reference.relationship_path)?;
        Ok(match self.condition(&scope, name)? {
            None => unchanged(),
            Some(condition) => {
                let condition =
                    move_expr_to_relationship_path(&condition, &reference.relationship_path);
                if_visible(condition, unchanged())
            }
        })
    }

    /// Aggregates only what is visible, since the result shows the values.
    fn rewrite_aggregate(&mut self, reference: &Ref, aggregate: &Aggregate) -> Result<Aggregate> {
        let mut aggregate = aggregate.clone();
        let query = aggregate.query.as_deref();
        let mut scope = if aggregate.related {
            let path = [&reference.relationship_path[..], &aggregate.relationship_path].concat();
            self.related_scope(&path)?
        } else {
            let resource = query.map_or(aggregate.resource, |query| query.resource);
            Scope {
                resource,
                action: resource.require_primary_action(ActionType::Read)?.clone(),
                domain: resource.domain().or(self.scope().domain),
                accessing_from: None,
            }
        };
        if let Some(action) = query.and_then(|query| query.action.clone()) {
            scope.action = action;
        }
        if let Some(field) = aggregate.field.take() {
            aggregate.field = Some(self.visible_field(&scope, field)?);
        }
        if let Some(query) = &mut aggregate.query {
            let sort = std::mem::take(&mut query.sort).into_iter();
            let item = |item: SortItem| {
                Ok(SortItem { field: self.visible_field(&scope, item.field)?, ..item })
            };
            query.sort = sort.map(item).collect::<Result<_>>()?;
        }
        Ok(aggregate)
    }
    /// A field that is `nil` on the records on which it is hidden.
    fn visible_field(&mut self, scope: &Scope, field: RefField) -> Result<RefField> {
        let condition = match (resource_field(&field), &field) {
            (Some(name), _) => self.condition(scope, name)?,
            (None, RefField::Calculation(calculation)) => {
                return self.visible_calculation(scope, calculation);
            }
            (None, _) => None,
        };
        match condition {
            Some(condition) => field_if_visible(scope.resource, &field, condition),
            None => Ok(field),
        }
    }

    /// The expression of an ad hoc calculation, with what is hidden as `nil`.
    fn visible_calculation(
        &mut self,
        scope: &Scope,
        calculation: &Arc<QueryCalculation>,
    ) -> Result<RefField> {
        let Some(expr) = calculation_expr(calculation, Some(scope.resource)) else {
            return Ok(RefField::Calculation(calculation.clone()));
        };
        let expr = expr.map(&mut |e| match e {
            Expr::Ref(reference) => {
                Some(Expr::reference(Ref { input: true, ..Ref::clone(reference) }))
            }
            _ => None,
        });
        let expr = self.within(scope.clone(), |this| this.rewrite(&expr))?;
        let (type_, constraints) = (calculation.type_.clone(), calculation.constraints.clone());
        let visible =
            QueryCalculation::from_expr(calculation.name.clone(), expr, type_, constraints)?;
        Ok(RefField::Calculation(Arc::new(visible)))
    }

    /// The filter for the records on which a field is visible. `None` when it always is.
    fn condition(&mut self, scope: &Scope, field: Atom) -> Result<Option<Expr>> {
        let resource = scope.resource;
        if !info::authorizes_fields(resource) || resource.primary_key().contains(&field) {
            return Ok(None);
        }
        let Some(policies) = info::field_policies_for_field(resource, field) else {
            return Ok((!private_fields_visible(resource)).then(|| false.into()));
        };
        let key = (resource, scope.action.name, scope.accessing_from);
        let index = match self.states.iter().position(|(other, _)| *other == key) {
            Some(index) => index,
            None => {
                let mut query = Query::new(resource);
                query.private.accessing_from = scope.accessing_from;
                let opts = Opts {
                    actor: Some(self.actor.clone()),
                    tenant: self.tenant.clone(),
                    ..Opts::default()
                };
                let mut query = query.for_read(scope.action.name, Map::new(), opts);
                query.domain = scope.domain;
                let state = PolicyState::new(
                    self.actor.clone(),
                    resource,
                    scope.action.clone(),
                    scope.domain,
                );
                self.states.push((key, state.with_subject(query)));
                self.states.len() - 1
            }
        };
        let state = &mut self.states[index].1;
        Ok(match state.check_fields(&policies, &[field], "accessing field in filter")? {
            FieldAccess::Allowed(true) => None,
            FieldAccess::Allowed(false) => Some(false.into()),
            FieldAccess::Filter(filter) => Some(filter),
        })
    }
}
/// The name of a field of the resource, unlike ad hoc calculations and aggregates.
fn resource_field(field: &RefField) -> Option<Atom> {
    match field {
        RefField::Calculation(calculation) => calculation.calc_name,
        RefField::Aggregate(aggregate) => aggregate.agg_name,
        field => Some(field.name()),
    }
}
fn if_visible(condition: Expr, value: Expr) -> Expr {
    Expr::call("if", vec![condition, value, Expr::Value(Value::Nil)])
}

// ----------------------------------------------------------------------------- The authorizer

fn policy_state(state: &AuthorizerState) -> &PolicyState {
    state.downcast_ref().expect("the state was created by the policy authorizer")
}

/// `extensions: [PolicyAuthorizer]` is the same as `authorizers: [PolicyAuthorizer]`.
impl crate::resource::Extension for PolicyAuthorizer {
    fn name(&self) -> Atom {
        Authorizer::name(self)
    }
    fn authorizer(&self) -> Option<&'static dyn Authorizer> {
        Some(&PolicyAuthorizer)
    }
    fn has_task(&self, _: crate::tasks::ExtensionTask) -> bool {
        false
    }
}
impl Authorizer for PolicyAuthorizer {
    fn name(&self) -> Atom {
        atom!("Ash.Policy.Authorizer")
    }
    fn initial_state(
        &self,
        actor: &Value,
        resource: Resource,
        action: &Arc<Action>,
        domain: Option<Domain>,
    ) -> AuthorizerState {
        Arc::new(PolicyState::new(actor.clone(), resource, action.clone(), domain))
    }

    fn checks_records(&self, resource: Resource, domain: Option<Domain>) -> bool {
        let is_manual = |check: &CheckRef| check.check_type() == CheckType::Manual;
        info::policies(domain, resource).iter().any(|policy| {
            policy.condition.iter().any(is_manual)
                || policy.checks.iter().any(|check| is_manual(&check.check))
        })
    }

    fn strict_check(
        &self,
        state: AuthorizerState,
        context: &AuthorizerContext,
    ) -> StrictCheckResult {
        let mut state = policy_state(&state).clone();
        state.apply_context(context);
        match state.strict_check(None) {
            Err(error) | Ok(Strict::Forbidden(error)) => StrictCheckResult::Error(error),
            Ok(Strict::Authorized) => {
                state.log_success(None);
                StrictCheckResult::Authorized(Arc::new(state))
            }
            Ok(Strict::Filter(filter)) => {
                state.log_success(Some(&filter));
                StrictCheckResult::Filter(filter, Arc::new(state))
            }
            Ok(Strict::FilterAndContinue(filter)) => {
                state.log_success(Some(&filter));
                StrictCheckResult::FilterAndContinue(filter, Arc::new(state))
            }
            Ok(Strict::FilterAndCheck(filter)) => {
                state.log_success(Some(&filter));
                StrictCheckResult::FilterAndCheck(filter, Arc::new(state))
            }
            Ok(Strict::Continue) => StrictCheckResult::Continue(Arc::new(state)),
        }
    }

    fn check(&self, state: &AuthorizerState, context: &AuthorizerContext) -> CheckResult {
        let mut state = policy_state(state).clone();
        state.data = context.data.clone();
        match state.check_data() {
            Ok(None) => CheckResult::Authorized,
            Ok(Some(records)) => CheckResult::Data(records),
            Err(error) => CheckResult::Error(error),
        }
    }

    fn alter_filter(
        &self,
        filter: Option<Filter>,
        state: &AuthorizerState,
        context: &AuthorizerContext,
    ) -> Result<Option<Filter>> {
        let Some(filter) = filter else { return Ok(None) };
        let expression = match &filter.expression {
            Some(expression) if expression.any(&mut is_input) => {
                let mut state = policy_state(state).clone();
                state.apply_context(context);
                Some(FieldRewriter::new(&state).rewrite(expression)?)
            }
            expression => expression.clone(),
        };
        Ok(Some(Filter { expression, ..filter }))
    }

    fn alter_sort(
        &self,
        sort: Sort,
        state: &AuthorizerState,
        context: &AuthorizerContext,
    ) -> Result<Sort> {
        let resource = policy_state(state).resource;
        let Some(Subject::Query(query)) = context.subject.as_deref() else { return Ok(sort) };
        if !info::has_field_policies(resource) || query.sort_input_indices.is_empty() {
            return Ok(sort);
        }
        let mut state = policy_state(state).clone();
        state.apply_context(context);
        let mut rewriter = FieldRewriter::new(&state);
        let scope = rewriter.scope().clone();
        let mut altered = Vec::with_capacity(sort.len());
        for (index, item) in sort.into_iter().enumerate() {
            let name = resource_field(&item.field);
            // Sorts on related fields are calculations that authorize themselves.
            let condition = match name {
                Some(name) if query.sort_input_indices.contains(&index) => {
                    rewriter.condition(&scope, name)?
                }
                _ => None,
            };
            altered.push(match condition {
                Some(condition) => {
                    SortItem { field: field_if_visible(resource, &item.field, condition)?, ..item }
                }
                None => item,
            });
        }
        Ok(altered)
    }

    fn add_calculations(
        &self,
        subject: Subject,
        state: AuthorizerState,
        context: &AuthorizerContext,
    ) -> Result<(Subject, AuthorizerState)> {
        let resource = subject.as_ref().resource();
        if !info::has_field_policies(resource) {
            return Ok((subject, state));
        }
        let mut state = policy_state(&state).clone();
        state.apply_context(context);
        // Which fields are loaded is a question for a query, also for changesets.
        let loads = match &subject {
            Subject::Query(query) => (**query).clone(),
            Subject::Changeset(changeset) => {
                let mut query = Query::new(resource).load(changeset.load.clone());
                query.select = changeset.select.clone();
                query
            }
            Subject::ActionInput(_) => return Ok((subject, Arc::new(state))),
        };
        let accessed: Vec<Atom> =
            authorized_fields(resource).filter(|field| loads.loading(&[field.as_str()])).collect();
        let mut calculations = vec![];
        for (policies, fields) in group_by_policies(resource, &accessed) {
            let access = match policies {
                Some(policies) => {
                    state.check_fields(&policies, &fields, "selecting or loading fields")?
                }
                None => FieldAccess::Allowed(private_fields_visible(resource)),
            };
            let visible = match access {
                FieldAccess::Allowed(visible) => visible.into(),
                FieldAccess::Filter(filter) => {
                    hydrate_refs(&filter, &HydrateContext::new(resource))?
                }
            };
            let key = field_visibility_key(&fields);
            calculations.push(boolean_calculation(key, visible, &Opts::default())?);
        }
        let subject = match subject {
            Subject::Query(query) => query.load(calculations).into(),
            Subject::Changeset(changeset) => changeset.load(calculations).into(),
            other => other,
        };
        Ok((subject, Arc::new(state)))
    }

    fn apply_field_level_auth(
        &self,
        resource: Resource,
        mut records: Vec<Record>,
        opts: &Opts,
    ) -> Result<Vec<Record>> {
        if records.is_empty() || !info::has_field_policies(resource) {
            return Ok(records);
        }
        let actor = opts.actor.clone().unwrap_or(Value::Nil);
        let domain = opts.domain.or_else(|| resource.domain());
        // Not run, only what the policies are evaluated for.
        let mut query = Query::new(resource)
            .set_tenant(opts.tenant.clone())
            .set_context(opts.context.clone().unwrap_or_default());
        query.domain = domain;
        query.private.actor = Some(actor.clone());
        let action = resource.require_primary_action(ActionType::Read)?;
        let mut state =
            PolicyState::new(actor.clone(), resource, action.clone(), domain).with_subject(query);

        let is_present = |field: &Atom| {
            records.iter().any(|r| crate::actions::helpers::is_selected(r, *field, false))
        };
        let wanted = |field: &Atom| opts.for_fields.as_ref().is_none_or(|f| f.contains(field));
        let fields: Vec<Atom> = authorized_fields(resource)
            .filter(|field| wanted(field) && is_present(field))
            .collect();
        let mut filters: Vec<(Expr, Vec<Atom>)> = vec![];
        for (policies, fields) in group_by_policies(resource, &fields) {
            let access = match policies {
                Some(policies) => {
                    state.check_fields(&policies, &fields, "applying field-level auth")?
                }
                None => FieldAccess::Allowed(private_fields_visible(resource)),
            };
            match access {
                FieldAccess::Allowed(true) => {}
                FieldAccess::Allowed(false) => records.iter_mut().for_each(|r| hide(r, &fields)),
                FieldAccess::Filter(filter) => filters.push((filter, fields)),
            }
        }
        if filters.is_empty() {
            return Ok(records);
        }
        let expressions: Vec<Expr> = filters.iter().map(|(filter, _)| filter.clone()).collect();
        let load_opts = Opts {
            actor: Some(actor),
            tenant: opts.tenant.clone(),
            domain,
            context: opts.context.clone(),
            ..Opts::default()
        };
        let (mut records, results) = evaluate_on_records(records, &expressions, &load_opts)?;
        for ((_, fields), visible) in filters.iter().zip(results) {
            for (record, _) in records.iter_mut().zip(visible).filter(|(_, visible)| !visible) {
                hide(record, fields);
            }
        }
        Ok(records)
    }

    fn evaluate_field_policies(
        &self,
        subject: &Subject,
        fields: &[Atom],
        actor: &Value,
        domain: Option<Domain>,
    ) -> Result<Vec<(Atom, FieldAccess)>> {
        let resource = subject.as_ref().resource();
        let mut results: Vec<(Atom, FieldAccess)> =
            fields.iter().map(|f| (*f, FieldAccess::Allowed(true))).collect();
        if !info::has_field_policies(resource) {
            return Ok(results);
        }
        let Some(action) = subject.as_ref().action() else {
            return Err(AshError::framework("field policies are evaluated for an action"));
        };
        let domain = domain.or_else(|| resource.domain());
        let mut state = PolicyState::new(actor.clone(), resource, action.clone(), domain)
            .with_subject(subject.clone());
        for (policies, group) in group_by_policies(resource, fields) {
            let access = match policies {
                Some(policies) => {
                    state.check_fields(&policies, &group, "evaluating field policies")?
                }
                None => FieldAccess::Allowed(private_fields_visible(resource)),
            };
            for (_, result) in results.iter_mut().filter(|(field, _)| group.contains(field)) {
                *result = access.clone();
            }
        }
        Ok(results)
    }

    fn protected_fields(&self, resource: Resource) -> Vec<Atom> {
        let protected = |field: &Atom| {
            info::field_policies_for_field(resource, *field)
                .is_some_and(|policies| !policies.expression().is_true())
        };
        resource.fields().iter().map(Field::name).filter(protected).collect()
    }

    fn exception(&self, reason: ForbiddenReason, state: &AuthorizerState) -> AshError {
        let state = policy_state(state);
        state.exception(PolicyBreakdown::new(state).with_reason(reason))
    }
}

fn is_input(expr: &Expr) -> bool {
    matches!(expr, Expr::Ref(reference) if reference.input)
}

/// The field on the records on which it is visible, and `nil` on the others.
fn field_if_visible(resource: Resource, field: &RefField, condition: Expr) -> Result<RefField> {
    let (field, type_, constraints) = match field {
        RefField::Calculation(calculation) => {
            (field.clone(), calculation.type_.clone(), calculation.constraints.clone())
        }
        RefField::Aggregate(aggregate) => {
            (field.clone(), aggregate.type_.clone(), aggregate.constraints.clone())
        }
        field => match resource.field(field.name()) {
            Some(Field::Attribute(attribute)) => {
                let (type_, constraints) = (attribute.type_.clone(), attribute.constraints.clone());
                (RefField::Attribute(attribute), Some(type_), constraints)
            }
            Some(Field::Calculation(calculation)) => {
                (field.clone(), Some(calculation.type_.clone()), calculation.constraints.clone())
            }
            Some(Field::Aggregate(aggregate)) => {
                let (type_, constraints) = resource.aggregate_type(&aggregate)?;
                (field.clone(), Some(type_), constraints)
            }
            _ => (field.clone(), None, Keyword::new()),
        },
    };
    let mut reference = Ref::new(field, vec![]);
    reference.resource = Some(resource);
    let expr = if_visible(condition, Expr::reference(reference));
    let expr = hydrate_refs(&expr, &HydrateContext::new(resource))?;
    let calculation = QueryCalculation::from_expr("__calc__", expr, type_, constraints)?;
    Ok(RefField::Calculation(Arc::new(calculation)))
}
