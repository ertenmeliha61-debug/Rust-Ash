//! Transformers for signal listeners.

use super::super::*;
use crate::Result;

/// Fills in what a listener leaves out, based on the action it runs. Options that do not apply to
/// the type of the action are kept, so that a verifier can report them.
pub(super) fn resolve_listeners(dsl: &mut ResourceDsl) -> Result<()> {
    let primary_read =
        dsl.actions.iter().find(|a| a.type_ == ActionType::Read && a.primary).map(|a| a.name);
    for listener in &mut dsl.signal_listeners {
        listener.resource = dsl.name;
        listener.action_type =
            dsl.actions.iter().find(|a| a.name == listener.action).map(|a| a.type_);
        match listener.action_type {
            Some(ActionType::Action) => {
                let default = if listener.batch { "signals" } else { "signal" };
                listener.argument.get_or_insert_with(|| Atom::new(default));
            }
            Some(ActionType::Update | ActionType::Destroy) => {
                listener.read_action = listener.read_action.or(primary_read);
            }
            _ => {}
        }
    }
    Ok(())
}
