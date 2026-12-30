//! Checks all definitions.

use super::args::Args;
use super::{Tasks, definition_error};
use crate::resource::verifiers::Report;
use crate::{AshError, Resource, Result};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

pub(super) fn verify(tasks: &mut Tasks, _args: &Args) -> Result<()> {
    let domains = tasks.domains()?;
    let mut found = Report::default();
    let mut resources: Vec<Resource> = vec![];
    for domain in &domains {
        let mut is_valid = true;
        for reference in &domain.dsl.resources {
            match valid(|| reference.resource.get()) {
                Ok(resource) => resources.push(resource),
                Err(error) => {
                    is_valid = false;
                    found.error(error);
                }
            }
        }
        if is_valid {
            found.add(domain.verification());
        }
    }
    resources.sort();
    resources.dedup();
    for resource in &resources {
        match valid(|| resource.verification()) {
            Ok(report) => found.add(report),
            // It refers to an invalid definition, which may be a known one
            Err(error) => {
                if !found.errors.iter().any(|known| known.to_string() == error.to_string()) {
                    found.error(error);
                }
            }
        }
    }

    for error in &found.errors {
        tasks.say(format!("error: {error}\n"));
    }
    for warning in &found.warnings {
        tasks.say(format!("warning: {warning}\n"));
    }
    let count = |count: usize, what: &str| match count {
        1 => format!("1 {what}"),
        _ => format!("{count} {what}s"),
    };
    let warnings = count(found.warnings.len(), "warning");
    if !found.errors.is_empty() {
        let errors = count(found.errors.len(), "error");
        return Err(AshError::framework(format!("Found {errors} and {warnings}.")));
    }
    let problems = if found.warnings.is_empty() { "no problems" } else { &warnings };
    let checked = (count(domains.len(), "domain"), count(resources.len(), "resource"));
    tasks.say(format!("Verified {} with {}: {problems}.", checked.0, checked.1));
    Ok(())
}
impl Report {
    fn add(&mut self, other: &Report) {
        self.errors.extend(other.errors.iter().cloned());
        self.warnings.extend(other.warnings.iter().cloned());
    }
}

/// Using an invalid definition panics. Turns that into an error, to report all of them.
fn valid<T>(f: impl FnOnce() -> T) -> Result<T> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|panic| match definition_error(&*panic) {
        Some(message) => AshError::framework(message),
        None => resume_unwind(panic),
    })
}
