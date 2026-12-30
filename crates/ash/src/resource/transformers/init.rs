//! Lets changes, validations, preparations, calculations and policies validate their options.

use super::super::validation::Validation;
use super::super::*;
use crate::{AshError, Result};

pub(super) fn check_options(dsl: &mut ResourceDsl) -> Result<()> {
    let dsl = &*dsl;
    for def in &dsl.changes {
        init(dsl, &["changes"], def.change.name(), def.change.init())?;
        init_all(dsl, &["changes"], &def.where_)?;
    }
    for def in &dsl.validations {
        init(dsl, &["validations"], def.validation.name(), def.validation.init())?;
        init_all(dsl, &["validations"], &def.where_)?;
    }
    for def in &dsl.preparations {
        init(dsl, &["preparations"], def.preparation.name(), def.preparation.init())?;
        init_all(dsl, &["preparations"], &def.where_)?;
    }
    for action in &dsl.actions {
        init_steps(dsl, &["actions", action.type_.as_str(), &action.name], &action.steps)?;
    }
    for pipeline in &dsl.pipelines {
        init_steps(dsl, &["pipelines", &pipeline.name], &pipeline.steps)?;
    }
    for def in &dsl.calculations {
        let path = ["calculations", "calculate", &def.name];
        init(dsl, &path, def.calculation.name(), def.calculation.init())?;
    }
    match dsl.policies.problems().into_iter().next() {
        Some((path, problem)) => Err(dsl.error(path, problem)),
        None => Ok(()),
    }
}

fn init(dsl: &ResourceDsl, path: &[&str], name: Atom, result: Result<()>) -> Result<()> {
    result.map_err(|error: AshError| {
        dsl.error(path, format!("invalid options for `{name}`: {}", error.message_text()))
    })
}
fn init_all(dsl: &ResourceDsl, path: &[&str], validations: &[Arc<dyn Validation>]) -> Result<()> {
    validations.iter().try_for_each(|v| init(dsl, path, v.name(), v.init()))
}

fn init_steps(dsl: &ResourceDsl, path: &[&str], steps: &[ActionStep]) -> Result<()> {
    for step in steps {
        let (name, result, where_) = match step {
            ActionStep::Change(def) => (def.change.name(), def.change.init(), &def.where_),
            ActionStep::Validation(def) => {
                (def.validation.name(), def.validation.init(), &def.where_)
            }
            ActionStep::Preparation(def) => {
                (def.preparation.name(), def.preparation.init(), &def.where_)
            }
            ActionStep::PipeThrough(_) | ActionStep::Emit(_) => continue,
        };
        init(dsl, path, name, result)?;
        init_all(dsl, path, where_)?;
    }
    Ok(())
}
