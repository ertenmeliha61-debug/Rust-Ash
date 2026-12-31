//! Transformers that replace `pipe_through` and `emit` in actions.

use super::super::validation::SubjectKind;
use super::super::*;
use crate::Result;
use crate::signals::emitter;

/// Replaces `pipe_through` with the entities of the pipelines.
pub(super) fn resolve_pipelines(dsl: &mut ResourceDsl) -> Result<()> {
    let mut actions = std::mem::take(&mut dsl.actions);
    let result = actions.iter_mut().try_for_each(|action| {
        if !action.steps.iter().any(|step| matches!(step, ActionStep::PipeThrough(_))) {
            return Ok(());
        }
        let mut steps = vec![];
        for step in std::mem::take(&mut action.steps) {
            match step {
                ActionStep::PipeThrough(pipe) => {
                    for name in &pipe.names {
                        let pipeline = find_pipeline(dsl, action, *name)?;
                        steps.extend(expand(dsl, pipeline, action.type_, &pipe.where_)?);
                    }
                }
                other => steps.push(other),
            }
        }
        action.steps = steps;
        Ok(())
    });
    dsl.actions = actions;
    result
}

fn find_pipeline<'a>(dsl: &'a ResourceDsl, action: &Action, name: Atom) -> Result<&'a Pipeline> {
    dsl.pipelines.iter().find(|p| p.name == name).ok_or_else(|| {
        dsl.error(
            &["actions", action.type_.as_str()],
            format!(
                "Action `{}` references pipeline `{name}` via `pipe_through`, but no pipeline \
                 named `{name}` exists.",
                action.name
            ),
        )
    })
}

/// The steps of a pipeline that apply to a type of action: changes or preparations, and then
/// validations.
fn expand(
    dsl: &ResourceDsl,
    pipeline: &Pipeline,
    type_: ActionType,
    where_: &[Arc<dyn validation::Validation>],
) -> Result<Vec<ActionStep>> {
    let subject = match type_ {
        ActionType::Create | ActionType::Update | ActionType::Destroy => SubjectKind::Changeset,
        ActionType::Read => SubjectKind::Query,
        ActionType::Action => SubjectKind::ActionInput,
    };
    let check = |label: &str, name: Atom, supported: Vec<SubjectKind>| {
        if supported.contains(&subject) {
            return Ok(());
        }
        let supported: Vec<&str> = supported.iter().map(|s| s.as_str()).collect();
        Err(dsl.error(
            &["pipelines", &pipeline.name],
            format!(
                "{label} `{name}` in pipeline `{}` does not support `{}` (supported: [{}])",
                pipeline.name,
                subject.as_str(),
                supported.join(", ")
            ),
        ))
    };
    let guarded = |own: &[Arc<dyn validation::Validation>]| [where_, own].concat();

    let mut steps = vec![];
    for step in &pipeline.steps {
        match step {
            ActionStep::Change(change) if subject == SubjectKind::Changeset => {
                steps.push(ActionStep::Change(ChangeDef {
                    where_: guarded(&change.where_),
                    ..change.clone()
                }));
            }
            ActionStep::Preparation(def) if subject != SubjectKind::Changeset => {
                check("Preparation", def.preparation.name(), def.preparation.supports())?;
                steps.push(ActionStep::Preparation(PreparationDef {
                    where_: guarded(&def.where_),
                    ..def.clone()
                }));
            }
            _ => {}
        }
    }
    for step in &pipeline.steps {
        if let ActionStep::Validation(def) = step {
            check("Validation", def.validation.name(), def.validation.supports())?;
            steps.push(ActionStep::Validation(ValidationDef {
                where_: guarded(&def.where_),
                ..def.clone()
            }));
        }
    }
    Ok(steps)
}

/// Replaces `emit` with the change or preparation that emits the signal, unless it is `dynamic?`,
/// and collects every one in the `emits` of the action.
pub(super) fn resolve_emits(dsl: &mut ResourceDsl) -> Result<()> {
    for (name, emit) in std::mem::take(&mut dsl.signals_out) {
        match dsl.actions.iter_mut().find(|a| a.name == name) {
            Some(action) => action.steps.push(ActionStep::Emit(emit)),
            None => {
                return Err(dsl.error(&["signals_out", "emit"], format!("No such action {name:?}")));
            }
        }
    }
    for action in &mut dsl.actions {
        let mut emits = vec![];
        let listed = std::mem::take(&mut action.emits).into_iter().map(ActionStep::Emit);
        let steps = std::mem::take(&mut action.steps).into_iter().chain(listed);
        action.steps = steps
            .filter_map(|step| match step {
                ActionStep::Emit(emit) => {
                    let step = (!emit.dynamic).then(|| emitter_step(action.type_, &emit));
                    emits.push(emit);
                    step
                }
                other => Some(other),
            })
            .collect();
        action.emits = emits;
    }
    Ok(())
}

fn emitter_step(type_: ActionType, emit: &Emit) -> ActionStep {
    let where_ = emit.where_.clone();
    match type_ {
        ActionType::Action | ActionType::Read => {
            let preparation = PreparationDef::new(emitter::preparation(emit));
            ActionStep::Preparation(PreparationDef {
                where_,
                location: emit.location,
                ..preparation
            })
        }
        _ => ActionStep::Change(ChangeDef {
            where_,
            description: emit.description.clone(),
            location: emit.location,
            ..ChangeDef::new(emitter::change(emit))
        }),
    }
}
