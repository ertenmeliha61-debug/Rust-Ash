//! Checks what has to be right before an application goes into production.

mod background;
mod clients;
mod environment;
mod labels;

use super::args::Args;
use super::verify::{Checked, count, valid};
use super::{Tasks, verify};
use crate::tracer::panic_message;
use crate::{AshError, Domain, Resource, Result};
use parking_lot::RwLock;
use serde_json::json;
use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

/// How bad a [`Finding`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Something is wrong, and `cargo ash doctor` fails.
    Error,
    /// Something is probably wrong. Only fails with `--strict`.
    Warning,
    /// Something to think about, which never fails.
    Hint,
}
impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Hint => "hint",
        }
    }
}

/// Something that a check of `cargo ash doctor` has found, see [`add_check`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub severity: Severity,
    /// What it is about, such as the name of a resource.
    pub subject: Option<String>,
    /// What is wrong. Never put the value of a secret here.
    pub problem: String,
    /// What to do about it.
    pub help: String,
}
impl Finding {
    pub fn error(problem: impl Into<String>, help: impl Into<String>) -> Finding {
        Finding::new(Severity::Error, problem, help)
    }
    pub fn warning(problem: impl Into<String>, help: impl Into<String>) -> Finding {
        Finding::new(Severity::Warning, problem, help)
    }
    pub fn hint(problem: impl Into<String>, help: impl Into<String>) -> Finding {
        Finding::new(Severity::Hint, problem, help)
    }
    pub fn new(severity: Severity, problem: impl Into<String>, help: impl Into<String>) -> Finding {
        Finding { severity, subject: None, problem: problem.into(), help: help.into() }
    }
    pub fn about(mut self, subject: impl Into<String>) -> Finding {
        self.subject = Some(subject.into());
        self
    }
}

type Check = Arc<dyn Fn() -> Vec<Finding> + Send + Sync>;
static CHECKS: RwLock<Vec<(String, Check)>> = RwLock::new(vec![]);

/// Adds a check to `cargo ash doctor`, such as whether the database can be reached. A check with the
/// same name is replaced. Call it where Ash is configured, since the `ash` binary runs only that.
///
/// ```
/// use ash::tasks::{Finding, add_check};
///
/// fn mail() -> Vec<Finding> {
///     match std::env::var_os("SMTP_URL") {
///         Some(_) => vec![],
///         None => vec![Finding::error("Mails can not be sent.", "Set SMTP_URL.")],
///     }
/// }
/// add_check("mail", mail);
/// ```
pub fn add_check(
    name: impl Into<String>,
    check: impl Fn() -> Vec<Finding> + Send + Sync + 'static,
) {
    let (name, check): (String, Check) = (name.into(), Arc::new(check));
    let mut checks = CHECKS.write();
    match checks.iter_mut().find(|(known, _)| *known == name) {
        Some((_, known)) => *known = check,
        None => checks.push((name, check)),
    }
}

/// Findings with the name of the check that made them.
type Found = Vec<(String, Finding)>;

pub(super) fn doctor(tasks: &mut Tasks, args: &Args) -> Result<()> {
    let domains = tasks.domains()?;
    let checks = CHECKS.read().clone();
    let wanted: Vec<&str> = args.values("check").collect();
    check_names(&wanted, &checks)?;
    let checked = verify::check(&domains);
    let mut found: Found = vec![];
    let mut add = |name: &str, check: &dyn Fn() -> Vec<Finding>| {
        if wanted.is_empty() || wanted.contains(&name) {
            found.extend(check().into_iter().map(|finding| (name.to_owned(), finding)));
        }
    };
    add(DEFINITIONS, &|| definitions(&checked));
    let resources = &checked.resources;
    for (name, check) in BUILT_IN {
        // An invalid definition that is in the way was found above
        add(name, &|| valid(|| check(resources)).unwrap_or_default());
    }
    let get = |name: &str| std::env::var_os(name).map(|value| value.to_string_lossy().into_owned());
    add(ENVIRONMENT, &|| environment::check(resources, get));
    for (name, check) in &checks {
        add(name, &|| run(&**check));
    }
    found.sort_by_key(|(_, finding)| finding.severity);

    let has = |severity| found.iter().any(|(_, finding)| finding.severity == severity);
    let fails = has(Severity::Error) || args.has("strict") && has(Severity::Warning);
    let summary = summary(&found);
    if args.has("json") {
        tasks.say(to_json(&found, &domains, resources, !fails));
    } else {
        tasks.say(to_text(&found));
        let checked = (count(domains.len(), "domain"), count(resources.len(), "resource"));
        tasks.say(format!("Checked {} with {}: {summary}.", checked.0, checked.1));
    }
    match fails {
        true => Err(AshError::framework(format!("Found {summary}."))),
        false => Ok(()),
    }
}

const DEFINITIONS: &str = "definitions";
const ENVIRONMENT: &str = "environment";
/// A check that nobody has must not look like one that has found nothing.
fn check_names(wanted: &[&str], added: &[(String, Check)]) -> Result<()> {
    let mut known = vec![DEFINITIONS, ENVIRONMENT];
    known.extend(BUILT_IN.iter().map(|(name, _)| *name));
    known.extend(added.iter().map(|(name, _)| name.as_str()));
    let Some(name) = wanted.iter().find(|name| !known.contains(name)) else { return Ok(()) };
    Err(AshError::framework(match *name {
        "logic" => "There is no check `logic`. Call `ash_studio::add_check` in `src/bin/ash.rs`, see docs/studio.md.".into(),
        _ => format!("There is no check `{name}`. There are {}.", known.join(", ")),
    }))
}

/// A check of all resources.
type BuiltIn = fn(&[Resource]) -> Vec<Finding>;
const BUILT_IN: &[(&str, BuiltIn)] = &[
    ("access", clients::access),
    ("pages", clients::pages),
    ("secrets", clients::secrets),
    ("jobs", background::jobs),
    ("store", background::store),
    ("labels", labels::check),
];

/// What `verify` finds.
fn definitions(checked: &Checked) -> Vec<Finding> {
    let errors = checked.report.errors.iter().map(|error| {
        Finding::error(
            error.to_string(),
            "Correct this definition first: it can hide other findings.",
        )
    });
    let warnings = checked.report.warnings.iter().map(|warning| {
        Finding::warning(warning.to_string(), "Change the definition so that it says what it does.")
    });
    errors.chain(warnings).collect()
}
/// A check that panics is a finding, and does not keep the others from running.
fn run(check: &dyn Fn() -> Vec<Finding>) -> Vec<Finding> {
    catch_unwind(AssertUnwindSafe(check)).unwrap_or_else(|panic| {
        let problem = format!("The check itself has failed: {}", panic_message(&*panic));
        vec![Finding::error(problem, "Correct the function that was given to `add_check`.")]
    })
}

/// `1 error and 2 hints`
fn summary(found: &Found) -> String {
    let parts: Vec<String> = [Severity::Error, Severity::Warning, Severity::Hint]
        .into_iter()
        .map(|severity| (severity, found.iter().filter(|(_, f)| f.severity == severity).count()))
        .filter(|(_, number)| *number > 0)
        .map(|(severity, number)| count(number, severity.as_str()))
        .collect();
    match &parts[..] {
        [] => "no problems".into(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}
fn to_text(found: &Found) -> String {
    let mut out = String::new();
    for (_, Finding { severity, subject, problem, help }) in found {
        let subject = subject.as_ref().map_or(String::new(), |subject| format!("{subject}: "));
        let problem = problem.trim_end();
        _ = writeln!(out, "{}: {subject}{problem}\n  {help}\n", severity.as_str());
    }
    out.trim_end_matches('\n').to_owned() + if out.is_empty() { "" } else { "\n" }
}
fn to_json(found: &Found, domains: &[Domain], resources: &[Resource], ok: bool) -> String {
    let findings: Vec<_> = found
        .iter()
        .map(|(check, finding)| {
            json!({
                "check": check,
                "severity": finding.severity.as_str(),
                "subject": finding.subject,
                "problem": finding.problem,
                "help": finding.help,
            })
        })
        .collect();
    let report = json!({
        "ok": ok,
        "domains": domains.len(),
        "resources": resources.len(),
        "findings": findings,
    });
    format!("{report:#}")
}

/// The first few of many names: `a, b, c and 4 more`.
fn few(names: &[String]) -> String {
    const SHOWN: usize = 5;
    let shown = names[..names.len().min(SHOWN)].join(", ");
    match names.len().saturating_sub(SHOWN) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}
/// `Ticket.open`
fn member(resource: Resource, name: impl std::fmt::Display) -> String {
    format!("{}.{name}", short(resource))
}
/// The last part of the name of a resource.
fn short(resource: Resource) -> String {
    resource.name().rsplit("::").next().unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn findings_are_summed_up() {
        let hint = |name: &str| (name.to_owned(), Finding::hint("a", "b"));
        let error = ("x".to_owned(), Finding::error("a", "b").about("Post"));
        assert_eq!(summary(&vec![]), "no problems");
        assert_eq!(summary(&vec![error.clone(), hint("y")]), "1 error and 1 hint");
        assert_eq!(to_text(&vec![error, hint("y")]), "error: Post: a\n  b\n\nhint: a\n  b\n");
    }
    #[test]
    fn long_lists_are_cut() {
        let names: Vec<String> = ('a'..='g').map(String::from).collect();
        assert_eq!(few(&names[..5]), "a, b, c, d, e");
        assert_eq!(few(&names), "a, b, c, d, e and 2 more");
    }
}
