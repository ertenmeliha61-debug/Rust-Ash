//! Policy breakdowns: explanations of why a request was forbidden (`Ash.Error.Forbidden.Policy`).

use super::authorizer::PolicyState;
use super::check::{CheckRef, CheckType};
use super::formula::{Decision, Facts, PolicySet, Scenario, debug_expression};
use super::{AccessType, Effect, Policy, PolicyCheck};
use crate::authorizer::ForbiddenReason;
use crate::config::LogLevel;
use crate::{Action, AshError, Atom, Domain, ErrorKind, Expr, Resource, Subject, Value};
use ash_sat::Expression;
use std::sync::Arc;

const HELP_TEXT: &str = "
A check status of `?` implies that the solver did not need to determine that check.
Some checks may look like they failed when in reality there was no need to check them.
Look for policies with `✘` and `✓` in check statuses.

A check with a `⬇` means that it didn't determine if the policy was authorized or forbidden, and so moved on to the next check.
`🌟` and `⛔` mean that the check was responsible for producing an authorized or forbidden (respectively) status.

When viewing successful authorization breakdowns, a `🔎` means that the policy or check was enforced via a filter.

If no check results in a status (they all have `⬇`) then the policy is assumed to have failed. In some cases, however, the policy
may have just been ignored, as described above.
";

/// How the policies of a request were evaluated. Attached to errors of kind
/// [`ErrorKind::Policy`]; see [`breakdown`].
#[derive(Clone)]
pub struct PolicyBreakdown {
    pub resource: Resource,
    pub action: Arc<Action>,
    pub domain: Option<Domain>,
    pub actor: Value,
    pub subject: Option<Arc<Subject>>,
    pub policies: Arc<PolicySet>,
    pub facts: Facts,
    pub scenarios: Vec<Scenario>,
    pub solver_statement: Option<Expression<CheckRef>>,
    /// The filter that the policies turned into.
    pub filter: Option<Expr>,
    /// Set when the policies were the field policies of these fields.
    pub for_fields: Option<Vec<Atom>>,
    /// What the field policies were evaluated for.
    pub context_description: Option<&'static str>,
    pub must_pass_strict_check: bool,
    pub changeset_doesnt_match_filter: bool,
    /// The `error_message` of the responsible policy.
    pub custom_message: Option<String>,
    /// Whether the message of the error includes the breakdown.
    pub show: bool,
}
impl std::fmt::Debug for PolicyBreakdown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.report(false))
    }
}

/// The breakdown of an error of kind [`ErrorKind::Policy`].
pub fn breakdown(error: &AshError) -> Option<&PolicyBreakdown> {
    error.source_as()
}

/// Explains every policy error in an error (`Ash.Error.Forbidden.Policy.report/1`).
pub fn report(error: &AshError) -> String {
    let reports: Vec<String> = error
        .leaves()
        .into_iter()
        .filter_map(breakdown)
        .map(|breakdown| breakdown.report(true))
        .collect();
    if reports.is_empty() { "No policy errors".into() } else { reports.join("\n\n") }
}

/// The message of a policy error.
pub(crate) fn message(error: &AshError) -> String {
    let Some(breakdown) = breakdown(error) else {
        return error.get_message().unwrap_or("forbidden").to_owned();
    };
    let details = || breakdown.report(false);
    match (&breakdown.custom_message, breakdown.show) {
        (Some(message), true) => format!("{message}\n\n{}", details()),
        (Some(message), false) => message.clone(),
        (None, true) => format!("forbidden:\n\n{}", details()),
        (None, false) => "forbidden".into(),
    }
}

impl PolicyBreakdown {
    pub(super) fn new(state: &PolicyState) -> Self {
        PolicyBreakdown {
            resource: state.resource,
            action: state.action.clone(),
            domain: state.domain,
            actor: state.actor.clone(),
            subject: state.shared_subject(),
            policies: state.policies.clone(),
            facts: state.facts.clone(),
            scenarios: state.scenarios.clone(),
            solver_statement: state.solver_statement.clone(),
            filter: None,
            for_fields: state.for_fields.clone(),
            context_description: None,
            must_pass_strict_check: false,
            changeset_doesnt_match_filter: false,
            custom_message: None,
            show: crate::config::get().show_policy_breakdowns,
        }
    }
    pub(super) fn with_reason(mut self, reason: ForbiddenReason) -> Self {
        match reason {
            ForbiddenReason::Forbidden => {}
            ForbiddenReason::MustPassStrictCheck => self.must_pass_strict_check = true,
            ForbiddenReason::ChangesetDoesntMatchFilter(filter) => {
                self.changeset_doesnt_match_filter = true;
                self.filter = Some(filter);
            }
        }
        self
    }
    /// The error, which is logged when the configuration or the request asks for it.
    pub(super) fn into_error(self) -> AshError {
        let config = crate::config::get();
        let private = self.subject.as_deref().map(|subject| subject.as_ref().private());
        let configured = if self.for_fields.is_some() {
            config.log_successful_policy_breakdowns
        } else {
            config.log_policy_breakdowns
        };
        let requested = private.and_then(|p| p.log_policy_breakdown);
        let level = match requested {
            Some(false) => None,
            requested => configured.or_else(|| {
                let wanted = requested == Some(true) || private.is_some_and(|p| p.authorizer_log);
                wanted.then_some(LogLevel::Info)
            }),
        };
        if let Some(level) = level {
            crate::config::log_with(level, || self.report(false));
        }
        AshError::new(ErrorKind::Policy)
            .resource(self.resource)
            .with("action", self.action.name)
            .with("domain", self.domain)
            .with("for_fields", self.for_fields.clone().map(Value::list))
            .with("must_pass_strict_check?", self.must_pass_strict_check)
            .source(self)
    }

    /// The explanation, with the name of the action. `help_text` adds a legend.
    pub fn report(&self, help_text: bool) -> String {
        let text = format!(
            "{:?}.{}\n{}",
            self.resource,
            self.action.name,
            self.explain(&ReportOptions { help_text, success: false })
        );
        text.trim().to_owned()
    }

    /// The explanation of the policies (`get_breakdown/4`).
    pub fn explain(&self, options: &ReportOptions) -> String {
        let mut parts: Vec<String> = vec![];
        parts.push(self.strict_check_note(options.help_text));
        parts.push(match &self.filter {
            Some(filter) => format!("Generated Filter:\n{filter:?}"),
            None => String::new(),
        });
        parts.push(self.explain_policies(options));
        let statement = self.solver_statement.as_ref().filter(|s| s.as_bool().is_none());
        parts.push(
            statement.map(|s| debug_expression(s, "SAT Solver statement")).unwrap_or_default(),
        );
        parts.join("\n")
    }

    fn strict_check_note(&self, help_text: bool) -> String {
        let runtime = |policy: &Policy| policy.access_type == Some(AccessType::Runtime);
        if !self.must_pass_strict_check || !self.policies.iter().any(runtime) {
            return String::new();
        }
        let mut note = "\nScenario must pass strict check only, meaning `runtime` policies cannot \
                        be checked.\n"
            .to_owned();
        if help_text {
            note.push_str(
                "\n\nThis requirement is generally used for filtering on related resources, when \
                 we can't fetch those\nrelated resources to run `runtime` policies. For this \
                 reason, you generally want your primary read\nactions on your resources to have \
                 standard policies which can be checked statically (like \
                 `actor_attribute_equals`)\nin addition to filter policies, like `expr(foo == \
                 :bar)`.\n",
            );
        }
        note
    }

    fn explain_policies(&self, options: &ReportOptions) -> String {
        let context = match (&self.for_fields, self.context_description) {
            (Some(fields), Some(description)) => format!(" for {description} fields: {fields:?} "),
            (Some(fields), None) => format!(" for fields: {fields:?} "),
            (None, Some(description)) => format!(" for {description}:"),
            (None, None) => String::new(),
        };
        let mut title = format!("Policy Breakdown{context}");
        if options.help_text {
            title.push_str(HELP_TEXT);
        }
        let relevant: Vec<&Policy> =
            self.policies.iter().filter(|policy| policy.may_apply(&self.facts)).collect();
        if relevant.is_empty() {
            title = if self.policies.is_empty() {
                let reason = match self.domain {
                    Some(domain) => format!(
                        "No policies defined on `{domain:?}` or `{:?}` that applied.\nFor safety, \
                         at least one policy must apply to all requests.\n",
                        self.resource
                    ),
                    None => "No policies defined.\n".to_owned(),
                };
                format!("{title}{reason}")
            } else {
                "No policy conditions applied to this request.\nFor safety, at least one policy \
                 must apply to all requests.\n"
                    .to_owned()
            };
        }
        // Expanded descriptions show the values that checks were evaluated with.
        let state = self.subject.as_ref().map(|subject| {
            let subject = Some(subject.clone());
            PolicyState::for_description(self, subject)
        });
        let policies: Vec<String> = relevant
            .into_iter()
            .map(|policy| self.explain_policy(policy, options.success, state.as_ref()))
            .collect();
        format!("{title}\n{}\n\n{}", self.describe_actor(), policies.join("\n"))
    }

    fn describe_actor(&self) -> String {
        match &self.actor {
            Value::Nil => "unknown actor".into(),
            Value::Record(record) if !record.resource.primary_key().is_empty() => {
                format!("  {}: {:?}", record.resource.short_name(), record.primary_key())
            }
            actor => format!("  Actor: {actor:?}"),
        }
    }

    fn explain_policy(
        &self,
        policy: &Policy,
        success: bool,
        state: Option<&PolicyState>,
    ) -> String {
        let mut applies = Some(true);
        let mut conditions = String::new();
        for condition in &policy.condition {
            applies = match applies {
                Some(true) => self.facts.get(condition),
                _ => Some(false),
            };
            let description = self.describe(condition, state);
            conditions.push_str(&format!("    condition: {description}\n"));
        }
        let name = policy.description.as_deref().unwrap_or("Policy");
        let bypass = if policy.bypass { "Bypass: " } else { "" };
        let title = |tag: &str| format!("  {bypass}{name} | {tag}:\n");
        if applies != Some(true) {
            let tag = if applies == Some(false) { "⬇️" } else { "?" };
            return title(tag) + &conditions;
        }
        let (checks, decision) = self.explain_checks(&policy.checks, success, state);
        let all_known = policy.checks.iter().all(|check| self.facts.get(&check.check).is_some());
        let tag = match decision {
            // None of the checks decided, which is the same as forbidden.
            Decision::Unknown if all_known => "⛔",
            // The request was filtered, or something else decided about it.
            Decision::Unknown => "🔎",
            Decision::Authorized => "🌟",
            Decision::Forbidden => "⛔",
        };
        format!("{}\n{conditions}\n{checks}\n", title(tag))
    }

    fn explain_checks(
        &self,
        checks: &[PolicyCheck],
        success: bool,
        state: Option<&PolicyState>,
    ) -> (String, Decision) {
        let mut decision = Decision::Unknown;
        let mut lines = vec![];
        for PolicyCheck { effect, check, name } in checks {
            let fact = self.facts.get(check);
            let filter = check.check_type() == CheckType::Filter;
            let tag = if decision == Decision::Unknown {
                decision = effect.decide(fact);
                match decision {
                    Decision::Authorized => "🌟",
                    Decision::Forbidden => "⛔",
                    Decision::Unknown if filter => "🔎",
                    Decision::Unknown => "⬇",
                }
            } else {
                ""
            };
            let status = match fact {
                Some(true) => "✓",
                Some(false) => "✘",
                None if success && filter => "✓",
                None => "?",
            };
            let effect = match effect {
                Effect::AuthorizeIf => "authorize if",
                Effect::AuthorizeUnless => "authorize unless",
                Effect::ForbidIf => "forbid if",
                Effect::ForbidUnless => "forbid unless",
            };
            let description = name.clone().unwrap_or_else(|| self.describe(check, state));
            lines.push(format!("    {effect}: {description} | {status} | {tag}"));
        }
        // Lines are separated by an indented line break, like the text of the original.
        (lines.join("    \n"), decision)
    }

    fn describe(&self, check: &CheckRef, state: Option<&PolicyState>) -> String {
        let description = check.describe();
        match state.and_then(|state| check.expand_description(&self.actor, state)) {
            Some(expanded) if check.prefer_expanded_description() => expanded,
            Some(expanded) => format!("{description} | {expanded}"),
            None => description,
        }
    }
}

/// Options of [`PolicyBreakdown::explain`].
#[derive(Clone, Copy, Debug, Default)]
pub struct ReportOptions {
    /// Adds an explanation of the symbols.
    pub help_text: bool,
    /// The request was authorized.
    pub success: bool,
}
