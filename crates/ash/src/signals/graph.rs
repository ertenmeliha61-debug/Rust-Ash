//! Maps the signals of an application: the actions that emit each signal, and the listeners that
//! react to it (`Ash.Signals.Graph`).

use super::{Signal, SignalsDef, registry};
use crate::resource::{ActionType, Emit, SignalListener, SignalPhase};
use crate::{Atom, Resource};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// An action that emits a signal.
#[derive(Clone)]
pub struct Emitter {
    pub resource: Resource,
    pub action: Atom,
    pub action_type: ActionType,
    pub emit: Emit,
}
/// A signal with everything that emits it or listens to it.
#[derive(Clone)]
pub struct Entry {
    pub signal_module: Atom,
    pub signal: Signal,
    pub emitters: Vec<Emitter>,
    pub listeners: Vec<Arc<SignalListener>>,
}

/// The signals of the given modules, or of every known module, sorted by module.
///
/// Emitters and listeners are found in every resource that was built, and in the resources of all
/// known domains.
pub fn build(signal_modules: Option<&[&'static SignalsDef]>) -> Vec<Entry> {
    let resources = registry::known_resources();
    let mut emitters: HashMap<(Atom, Atom), Vec<Emitter>> = HashMap::new();
    let mut listeners: HashMap<(Atom, Atom), Vec<Arc<SignalListener>>> = HashMap::new();
    let mut modules: BTreeMap<Atom, &'static SignalsDef> =
        registry::signal_modules().into_iter().map(|def| (def.name, def)).collect();
    for resource in resources {
        for action in resource.actions() {
            for emit in &action.emits {
                modules.insert(emit.signal_module.name(), emit.signal_module.get());
                let key = (emit.signal_module.name(), emit.signal);
                emitters.entry(key).or_default().push(Emitter {
                    resource,
                    action: action.name,
                    action_type: action.type_,
                    emit: emit.clone(),
                });
            }
        }
        for listener in resource.signal_listeners() {
            modules.insert(listener.signal_module.name(), listener.signal_module.get());
            let key = (listener.signal_module.name(), listener.signal);
            listeners.entry(key).or_default().push(Arc::new(listener.clone()));
        }
    }
    if let Some(only) = signal_modules {
        modules = only.iter().map(|def| (def.name, *def)).collect();
    }
    let entry = |(module, signal): (Atom, &'static Signal)| Entry {
        signal_module: module,
        signal: signal.clone(),
        emitters: emitters.remove(&(module, signal.name)).unwrap_or_default(),
        listeners: listeners.remove(&(module, signal.name)).unwrap_or_default(),
    };
    let signals = modules.values().flat_map(|def| def.signals.iter().map(|s| (def.name, s)));
    signals.map(entry).collect()
}

fn by_module(entries: &[Entry]) -> impl Iterator<Item = &[Entry]> {
    entries.chunk_by(|a, b| a.signal_module == b.signal_module)
}

/// A line about an action or listener.
struct Row {
    resource: String,
    name: String,
    type_: &'static str,
    details: String,
    description: Option<String>,
}
fn emitter_details(emitter: &Emitter) -> String {
    let details = [
        emitter.emit.dynamic.then_some("dynamic"),
        (!emitter.emit.where_.is_empty()).then_some("conditional"),
    ];
    details.into_iter().flatten().collect::<Vec<_>>().join(", ")
}
/// The delivery of a listener, unless it is the default one.
fn delivery(listener: &SignalListener) -> Option<String> {
    let key = listener.delivery.key();
    let key = key.as_tuple().and_then(|parts| parts.first()).cloned().unwrap_or(key);
    let name = key.to_string();
    (name != "Ash.Signals.Delivery.Inline").then_some(name)
}
fn emitter_row(emitter: &Emitter) -> Row {
    Row {
        resource: format!("{:?}", emitter.resource),
        name: format!("{:?}", emitter.action),
        type_: emitter.action_type.as_str(),
        details: emitter_details(emitter),
        description: emitter.emit.description.clone(),
    }
}
fn listener_row(listener: &Arc<SignalListener>) -> Row {
    let details = [
        (listener.action != listener.name).then(|| format!("action: {:?}", listener.action)),
        listener.batch.then(|| "batch".to_string()),
        delivery(listener).map(|delivery| format!("delivery: {delivery}")),
    ];
    Row {
        resource: listener.resource.to_string(),
        name: format!("{:?}", listener.name),
        type_: listener.action_type.map_or("", |type_| type_.as_str()),
        details: details.into_iter().flatten().collect::<Vec<_>>().join(", "),
        description: listener.description.clone(),
    }
}
/// Each line of a description, on lines of its own.
fn description(description: Option<&str>, indent: usize) -> String {
    let Some(description) = description else {
        return String::new();
    };
    let line = |line: &str| format!("\n{}{}", " ".repeat(indent), line.trim_end());
    description.trim().split('\n').map(line).collect()
}

/// Describes the entries of [`build`] as text, grouped by module and resource.
pub fn text(entries: &[Entry]) -> String {
    let module = |entries: &[Entry]| {
        let rows: Vec<(Vec<Row>, Vec<Row>)> = entries
            .iter()
            .map(|entry| {
                let emitters = entry.emitters.iter().map(emitter_row).collect();
                (emitters, entry.listeners.iter().map(listener_row).collect())
            })
            .collect();
        let all = || rows.iter().flat_map(|(emitters, listeners)| emitters.iter().chain(listeners));
        let width = |f: fn(&Row) -> usize| all().map(f).max().unwrap_or(0);
        let widths = (width(|row| row.name.chars().count()), width(|row| row.type_.len()));
        let signals: Vec<String> = entries
            .iter()
            .zip(&rows)
            .map(|(entry, (emitters, listeners))| {
                format!(
                    "\n  {:?} ({}){}\n    emitted by:\n{}\n    listened to by:\n{}",
                    entry.signal.name,
                    entry.signal.phase.as_str(),
                    description(entry.signal.description.as_deref(), 4),
                    lines(emitters, widths),
                    lines(listeners, widths)
                )
            })
            .collect();
        format!("{}\n{}\n", entries[0].signal_module, signals.join("\n"))
    };
    by_module(entries).map(module).collect::<Vec<_>>().join("\n")
}
fn lines(rows: &[Row], (name_width, type_width): (usize, usize)) -> String {
    if rows.is_empty() {
        return "      (none)".into();
    }
    let mut lines = vec![];
    for rows in rows.chunk_by(|a, b| a.resource == b.resource) {
        lines.push(format!("      {}", rows[0].resource));
        for Row { name, type_, details, description: about, .. } in rows {
            let line = format!("{name:<name_width$}  {type_:<type_width$}  {details}");
            let about = description(about.as_deref(), 10);
            lines.push(format!("        {}{about}", line.trim_end()));
        }
    }
    lines.join("\n")
}

/// One end of an edge of the flowchart.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Edge {
    is_listener: bool,
    signal: String,
    arrow: &'static str,
    text: String,
}
impl Edge {
    fn line(&self, node: &str) -> String {
        let Edge { is_listener, signal, arrow, text } = self;
        let (from, to) =
            if *is_listener { (signal.as_str(), node) } else { (node, signal.as_str()) };
        match text.as_str() {
            "" => format!("  {from} {arrow} {to}"),
            text => format!("  {from} {arrow}|{}| {to}", label(text)),
        }
    }
}
fn label(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "#quot;"))
}

/// Describes the entries of [`build`] as a Mermaid flowchart.
///
/// Each resource is a subgraph of the actions that emit or listen to signals, and each signals module
/// is a subgraph of its signals. The actions of a resource with the same edges are one node.
/// Listeners with a delivery other than the default are dotted lines, labelled with their delivery.
pub fn mermaid(entries: &[Entry]) -> String {
    let mut edges: Vec<((String, Atom), Edge)> = vec![];
    for (index, entry) in entries.iter().enumerate() {
        let signal = format!("s{index}");
        for emitter in &entry.emitters {
            let edge = Edge {
                is_listener: false,
                signal: signal.clone(),
                arrow: "-->",
                text: emitter_details(emitter),
            };
            edges.push(((format!("{:?}", emitter.resource), emitter.action), edge));
        }
        for listener in &entry.listeners {
            let delivery = delivery(listener).map(|delivery| format!("via {delivery}"));
            let arrow = if delivery.is_some() { "-.->" } else { "-->" };
            let name = (listener.action != listener.name).then(|| listener.name.to_string());
            let text = name.into_iter().chain(delivery).collect::<Vec<_>>().join(" ");
            let edge = Edge { is_listener: true, signal: signal.clone(), arrow, text };
            edges.push(((listener.resource.to_string(), listener.action), edge));
        }
    }

    // Actions of a resource with the same edges share a node.
    let mut by_action: BTreeMap<&(String, Atom), BTreeSet<&Edge>> = BTreeMap::new();
    for (action, edge) in &edges {
        by_action.entry(action).or_default().insert(edge);
    }
    let mut nodes: BTreeMap<(&str, BTreeSet<&Edge>), Vec<Atom>> = BTreeMap::new();
    for ((resource, action), edges) in &by_action {
        nodes.entry((resource, edges.clone())).or_default().push(*action);
    }
    let mut nodes: Vec<(&str, Vec<Atom>)> =
        nodes.into_iter().map(|((resource, _), actions)| (resource, actions)).collect();
    nodes.sort();
    let node_ids: HashMap<(&str, Atom), String> = nodes
        .iter()
        .enumerate()
        .flat_map(|(index, (resource, actions))| {
            actions.iter().map(move |action| ((*resource, *action), format!("a{index}")))
        })
        .collect();

    let mut lines = vec!["flowchart LR".to_string()];
    for (index, nodes) in nodes.chunk_by(|a, b| a.0 == b.0).enumerate() {
        lines.push(format!("  subgraph r{index}[{}]", label(nodes[0].0)));
        for (resource, actions) in nodes {
            let names: Vec<&str> = actions.iter().map(Atom::as_str).collect();
            let id = &node_ids[&(*resource, actions[0])];
            lines.push(format!("    {id}[{}]", label(&names.join("<br/>"))));
        }
        lines.push("  end".into());
    }
    let mut signal_index = 0;
    for (index, entries) in by_module(entries).enumerate() {
        lines.push(format!("  subgraph m{index}[{}]", label(&entries[0].signal_module)));
        for entry in entries {
            let name = match entry.signal.phase {
                SignalPhase::AfterAction => entry.signal.name.to_string(),
                phase => format!("{}<br/>({})", entry.signal.name, phase.as_str()),
            };
            lines.push(format!("    s{signal_index}{{{{{}}}}}", label(&name)));
            signal_index += 1;
        }
        lines.push("  end".into());
    }
    let mut seen = BTreeSet::new();
    for ((resource, action), edge) in &edges {
        let line = edge.line(&node_ids[&(resource.as_str(), *action)]);
        if seen.insert(line.clone()) {
            lines.push(line);
        }
    }
    lines.join("\n") + "\n"
}
