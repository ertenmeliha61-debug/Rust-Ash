//! Signals: who emits them, and who listens.

use crate::blueprint::{Listener, Signal, SignalArgument};
use crate::known::{Known, action_id};
use crate::text;
use ash::signals::graph::Entry;

pub(crate) fn signal(known: &Known, entry: &Entry) -> Signal {
    let signal = &entry.signal;
    let is_shown = |resource| known.resources.contains(resource);
    let emitters = entry.emitters.iter().filter(|emitter| is_shown(&emitter.resource));
    let mut emitted_by: Vec<String> =
        emitters.map(|emitter| action_id(emitter.resource, emitter.action)).collect();
    emitted_by.sort();
    emitted_by.dedup();
    let listener = |listener: &std::sync::Arc<ash::resource::SignalListener>| {
        let resource = known.resources.iter().find(|r| r.name() == listener.resource)?;
        Some(Listener {
            listener: listener.name.to_string(),
            action: action_id(*resource, listener.action),
        })
    };
    let mut heard_by: Vec<Listener> = entry.listeners.iter().filter_map(listener).collect();
    heard_by.sort_by(|a, b| (&a.action, &a.listener).cmp(&(&b.action, &b.listener)));
    Signal {
        id: format!("{}.{}", entry.signal_module, signal.name),
        name: signal.name.to_string(),
        group: text::last_segment(&entry.signal_module).to_owned(),
        phase: signal.phase.as_str(),
        description: signal.description.clone(),
        arguments: signal
            .arguments
            .iter()
            .map(|argument| SignalArgument {
                name: argument.name.to_string(),
                type_: text::type_name(&argument.type_, &argument.constraints),
                required: !argument.allow_nil && argument.default.is_none(),
            })
            .collect(),
        emitted_by,
        heard_by,
    }
}
