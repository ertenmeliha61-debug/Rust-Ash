//! What actions have really written, next to what the page says that they write.
//!
//! Whatever was written and is not shown is a place that the studio does not see, however it came about: SQL that is
//! put together when it runs, a trigger, or a way to call something that nobody has thought of. It is shown like all
//! others of these places, with a node of the kind `Unseen`, so that the marks, `problems` and the check `logic` have it.
//!
//! The other way around says nothing: an action writes less than is shown whenever a condition does not hold.

use crate::blueprint::{
    Action, Blueprint, Link, LinkKind, LinkLabel, Node, NodeKind, Reactor, ReactorStep, Stage,
    StageKind, Step, StepKind,
};
use crate::known::Known;
use crate::logic::is_of_ash;
use crate::phrases::{self, Text};
use crate::text;
use ash::writes::{self, Recorded, Write};
use std::collections::{BTreeMap, BTreeSet};

/// What the page says about an action itself. The actions that it runs have a page of their own.
#[derive(Default)]
struct Shown<'a> {
    tables: BTreeSet<String>,
    actions: BTreeSet<&'a str>,
}
impl Shown<'_> {
    fn has_table(&self, table: &str) -> bool {
        self.tables.iter().any(|shown| is_same_table(shown, table))
    }
}
/// Only one of them may have the schema, and SQL does not care about the case of a name.
fn is_same_table(a: &str, b: &str) -> bool {
    let parts = |name: &str| {
        let name = name.to_lowercase();
        match name.rsplit_once('.') {
            Some((schema, table)) => (Some(schema.to_owned()), table.to_owned()),
            None => (None, name),
        }
    };
    let ((a_schema, a), (b_schema, b)) = (parts(a), parts(b));
    a == b && (a_schema.is_none() || b_schema.is_none() || a_schema == b_schema)
}

/// Everything in the document that a link can lead to.
struct Everything<'a> {
    /// The tables of the resources.
    tables: BTreeMap<String, String>,
    actions: BTreeMap<&'a str, &'a Action>,
    reactors: BTreeMap<&'a str, &'a Reactor>,
    /// The actions that listen to each signal.
    listeners: BTreeMap<&'a str, Vec<&'a str>>,
}
impl<'a> Everything<'a> {
    fn new(document: &'a Blueprint, known: &Known) -> Self {
        let tables = known.resources.iter();
        let listeners = document.signals.iter().map(|signal| {
            let heard_by = signal.heard_by.iter().map(|listener| listener.action.as_str());
            (signal.id.as_str(), heard_by.collect())
        });
        Everything {
            tables: tables.map(|r| (r.name().to_string(), writes::table_of(*r))).collect(),
            actions: document.actions.iter().map(|one| (one.id.as_str(), one)).collect(),
            reactors: document.reactors.iter().map(|one| (one.id.as_str(), one)).collect(),
            listeners: listeners.collect(),
        }
    }
    fn shown(&self, action: &'a Action) -> Shown<'a> {
        let mut shown = Shown::default();
        let mut seen = BTreeSet::new();
        for step in action.stages.iter().flat_map(|stage| &stage.steps) {
            self.add_links(&step.links, &mut shown, &mut seen);
            self.add_nodes(&step.logic, &mut shown, &mut seen);
        }
        shown
    }
    fn add_nodes(&self, nodes: &'a [Node], shown: &mut Shown<'a>, seen: &mut BTreeSet<&'a str>) {
        for node in nodes {
            shown.tables.extend(node.writes.iter().cloned());
            self.add_links(&node.links, shown, seen);
            node.branches.iter().for_each(|branch| self.add_nodes(&branch.nodes, shown, seen));
        }
    }
    fn add_steps(
        &self,
        steps: &'a [ReactorStep],
        shown: &mut Shown<'a>,
        seen: &mut BTreeSet<&'a str>,
    ) {
        for step in steps {
            self.add_links(&step.links, shown, seen);
            self.add_nodes(&step.logic, shown, seen);
            step.branches.iter().for_each(|branch| self.add_steps(&branch.steps, shown, seen));
        }
    }
    fn add_links(&self, links: &'a [Link], shown: &mut Shown<'a>, seen: &mut BTreeSet<&'a str>) {
        for link in links {
            match link.kind {
                LinkKind::Resource if writes(&link.label) => {
                    shown.tables.extend(self.tables.get(&link.id).cloned());
                }
                LinkKind::Resource => {}
                LinkKind::Action => {
                    shown.actions.insert(&link.id);
                    // `Create Order` says it, also when Ash writes the records without another action.
                    let action = self.actions.get(link.id.as_str());
                    let action =
                        action.filter(|action| !["read", "action"].contains(&action.type_));
                    let table = action.and_then(|action| self.tables.get(&action.resource));
                    shown.tables.extend(table.cloned());
                }
                LinkKind::Signal => {
                    shown
                        .actions
                        .extend(self.listeners.get(link.id.as_str()).into_iter().flatten());
                }
                LinkKind::Reactor => {
                    let reactor = self.reactors.get(link.id.as_str());
                    if let Some(reactor) = reactor.filter(|reactor| seen.insert(&reactor.id)) {
                        self.add_steps(&reactor.steps, shown, seen);
                    }
                }
            }
        }
    }
}
/// Whether a link to a resource says that its records change. What an extension says is taken for that.
fn writes(label: &LinkLabel) -> bool {
    match label {
        LinkLabel::Known(label) => ["creates", "updates", "destroys", "manages"].contains(label),
        LinkLabel::Said(_) => true,
    }
}

fn is_own(action: &str) -> bool {
    !is_of_ash(action.split("::").next().unwrap_or_default())
}
/// A write that the page of an action does not have, with the other action that has done it.
#[derive(Clone, Copy)]
struct Missed<'a> {
    write: &'a Write,
    inside: Option<&'a str>,
}
/// Adds what the page does not say to the actions. `by_database` are the tables of which the developers know that the
/// database writes them itself.
pub(crate) fn add_to(
    document: &mut Blueprint,
    known: &Known,
    recorded: &Recorded,
    by_database: &[String],
) {
    let everything = Everything::new(document, known);
    // Such as the table of a job queue. The page says that there is a job, and not where it waits.
    let of_ash = |write: &&Write| write.resource.as_deref().is_some_and(|name| !is_own(name));
    let of_ash: BTreeSet<&str> =
        recorded.writes.iter().filter(of_ash).map(|write| write.table.as_str()).collect();
    let mut shown: BTreeMap<&str, Shown<'_>> = BTreeMap::new();
    let mut missed: BTreeMap<String, Vec<Missed<'_>>> = BTreeMap::new();
    for write in &recorded.writes {
        let is_known = by_database.iter().any(|table| is_same_table(table, &write.table));
        if of_ash.contains(write.table.as_str())
            || is_known && write.by_database
            || write.actions.last().is_some_and(|action| !is_own(action))
        {
            continue;
        }
        // An action that Ash runs in between, such as that of a job, does not count.
        let actions: Vec<&str> =
            write.actions.iter().map(String::as_str).filter(|action| is_own(action)).collect();
        for (index, id) in actions.iter().enumerate() {
            let Some(action) = everything.actions.get(id) else { continue };
            let shown = shown.entry(&action.id).or_insert_with(|| everything.shown(action));
            let inside = actions.get(index + 1).copied();
            let is_said =
                inside.is_some_and(|inside| inside == *id || shown.actions.contains(inside));
            if is_said || shown.has_table(&write.table) {
                continue;
            }
            let all = missed.entry(action.id.clone()).or_default();
            // The same table has one reason, and that with a statement says more.
            match all.iter_mut().find(|one| is_same_table(&one.write.table, &write.table)) {
                Some(one) if one.write.statement.is_none() => *one = Missed { write, inside },
                Some(_) => {}
                None => all.push(Missed { write, inside }),
            }
        }
    }
    drop(everything);
    for action in &mut document.actions {
        if let Some(missed) = missed.get(&action.id) {
            let id = format!("{}/{}", action.id, action.stages.len());
            action.stages.push(stage(id, missed));
        }
    }
}
fn stage(id: String, missed: &[Missed<'_>]) -> Stage {
    let step_id = format!("{id}/0");
    let node = |(index, missed): (usize, &Missed<'_>)| {
        let Missed { write, inside } = missed;
        let reason: Text = match inside {
            Some(action) => {
                phrases::RECORDED_ACTION.with([("action", text::short_action(action).into())])
            }
            None if write.by_database => phrases::RECORDED_DATABASE.into(),
            None => phrases::RECORDED_ITSELF.into(),
        };
        // That of an action of a resource is not known when somebody else has made it.
        let table = write.resource.as_deref().map_or(&*write.table, text::last_segment);
        let title = phrases::RECORDED_WRITE.with([("table", table.into())]);
        let statement = write.statement.as_deref().map(shorten).unwrap_or_default();
        Node {
            id: format!("{step_id}/{index}"),
            note: Some(reason),
            ..Node::new(NodeKind::Unseen, title).code(statement)
        }
    };
    let logic = missed.iter().enumerate().map(node).collect();
    let step =
        Step { id: step_id.clone(), logic, ..Step::new(StepKind::Write, phrases::RECORDED_STEP) };
    Stage {
        id,
        kind: StageKind::Recorded,
        title: phrases::RECORDED.into(),
        summary: Some(phrases::RECORDED_WHY.into()),
        steps: vec![step],
        in_transaction: false,
    }
}
/// A statement in one line. Those with many values are long.
fn shorten(statement: &str) -> String {
    const MOST: usize = 300;
    let line = statement.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.chars().count() > MOST {
        true => line.chars().take(MOST).chain(['…']).collect(),
        false => line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_tables() {
        assert!(is_same_table("Wallets", "public.wallets"));
        assert!(is_same_table("shop.wallets", "shop.wallets"));
        assert!(!is_same_table("shop.wallets", "bank.wallets"));
        assert!(!is_same_table("wallets", "wallets_old"));
    }
}
