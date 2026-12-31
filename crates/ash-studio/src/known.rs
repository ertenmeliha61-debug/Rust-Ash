//! What is in the document, so that nothing refers to something that is not.

use crate::blueprint::{Entry, Link, LinkKind, LinkLabel, Node, NodeKind, Reactor, Step};
use crate::logic::{self, Limits, Sources};
use crate::text;
use ash::reactor::RunReactor;
use ash::resource::Relationship;
use ash::signals::graph::{self, Entry as SignalEntry};
use ash::{Atom, Domain, Resource, TypeRef, Value};
use ash_api::{Api, Protocol};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct Known {
    pub api: Api,
    pub domains: Vec<Domain>,
    pub resources: Vec<Resource>,
    /// By the ids of the actions.
    pub entries: BTreeMap<String, Vec<Entry>>,
    /// The signals that the resources emit or listen to, with the others of the same modules.
    pub signals: Vec<SignalEntry>,
    /// Those that were found so far, by their ids. `None` while a reactor is being described.
    pub reactors: RefCell<BTreeMap<String, Option<Reactor>>>,
    /// The source code of the application.
    pub sources: Sources,
    pub limits: Limits,
}

pub(crate) fn action_id(resource: Resource, action: Atom) -> String {
    format!("{}.{action}", resource.name())
}

impl Known {
    pub fn new(
        api: &Api,
        more: &[Domain],
        interfaces: &[(String, ash_api::Entry)],
        limits: Limits,
    ) -> Known {
        let exposed: Vec<Resource> =
            api.resources().iter().map(|exposed| exposed.resource).collect();
        let mut domains: Vec<Domain> = exposed.iter().filter_map(Resource::domain).collect();
        domains.extend(more);
        let mut seen = BTreeSet::new();
        domains.retain(|domain| seen.insert(*domain));

        let mut resources: Vec<Resource> = vec![];
        let mut waiting: Vec<Resource> =
            domains.iter().flat_map(|d| d.resources()).copied().collect();
        waiting.extend(exposed);
        waiting.reverse();
        while let Some(resource) = waiting.pop() {
            if resources.contains(&resource) {
                continue;
            }
            resources.push(resource);
            waiting.extend(needed_by(resource));
        }

        let mut signals = graph::build(None);
        let takes_part = |signal: &SignalEntry| {
            signal.emitters.iter().any(|emitter| resources.contains(&emitter.resource))
                || signal
                    .listeners
                    .iter()
                    .any(|on| resources.iter().any(|r| r.name() == on.resource))
        };
        let modules: BTreeSet<Atom> = signals
            .iter()
            .filter(|signal| takes_part(signal))
            .map(|signal| signal.signal_module)
            .collect();
        signals.retain(|signal| modules.contains(&signal.signal_module));

        let mut entries: BTreeMap<String, Vec<Entry>> = BTreeMap::new();
        for (prefix, entry) in interfaces.iter().filter(|(_, entry)| works(entry)) {
            let id = action_id(entry.resource, entry.action);
            entries.entry(id).or_default().push(self::entry(prefix, entry));
        }
        for (id, entry) in functions(&domains, &resources) {
            entries.entry(id).or_default().push(entry);
        }

        let api = api.clone();
        let (reactors, sources) = (RefCell::default(), Sources::new());
        Known { api, domains, resources, entries, signals, reactors, sources, limits }
    }

    /// What the functions of a step do.
    pub fn logic_of(&self, resource: Resource, step: &Step) -> Vec<Node> {
        let own = logic::of_code(self, step.source.as_ref(), &step.id);
        if !own.is_empty() {
            return own;
        }
        let near = step.source.as_ref().map(|source| &*source.file).or(resource.dsl.source);
        if let Some(name) = &step.type_name {
            return logic::of_type(self, near, name, &step.id);
        }
        // The checks of the application in a policy
        let checks = step.policy.iter().flat_map(|policy| &policy.checks);
        let checks = checks.enumerate().filter_map(|(index, check)| {
            let id = format!("{}/{index}", step.id);
            let inside = logic::of_type(self, near, check.type_name.as_deref()?, &id);
            let node = Node { id, ..Node::new(NodeKind::Call, check.text.clone()) };
            Some(node.inside(None, inside)).filter(|node| !node.branches.is_empty())
        });
        checks.collect()
    }
    /// Whether clients can call an action.
    pub fn is_exposed(&self, action: &str) -> bool {
        let entries = self.entries.get(action);
        entries.is_some_and(|entries| entries.iter().any(|entry| entry.protocol != "rust"))
    }
    pub fn resource_link(&self, resource: Resource, label: impl Into<LinkLabel>) -> Option<Link> {
        let id = resource.name().to_string();
        self.resources.contains(&resource).then_some(Link {
            kind: LinkKind::Resource,
            id,
            label: label.into(),
        })
    }
    pub fn action_link(
        &self,
        resource: Resource,
        action: Atom,
        label: impl Into<LinkLabel>,
    ) -> Option<Link> {
        let exists = self.resources.contains(&resource) && resource.action(action).is_some();
        let id = action_id(resource, action);
        exists.then_some(Link { kind: LinkKind::Action, id, label: label.into() })
    }
    /// The action behind a function of a code interface, `Sales::complete_order`.
    pub fn of_function(&self, path: &str) -> Option<Link> {
        let is_it = |entry: &Entry| entry.protocol == "rust" && entry.target == path;
        let (id, _) = self.entries.iter().find(|(_, entries)| entries.iter().any(is_it))?;
        Some(Link { kind: LinkKind::Action, id: id.clone(), label: "calls".into() })
    }
    /// The resource with this name in Rust code, unless several have it.
    pub fn resource_by_name(&self, name: &str) -> Option<Resource> {
        let mut named =
            self.resources.iter().filter(|r| text::last_segment(r.name().as_str()) == name);
        named.next().copied().filter(|_| named.next().is_none())
    }
    /// The resource that keeps its records in a table.
    pub fn of_table(&self, table: &str, label: &'static str) -> Option<Link> {
        let name = table.rsplit('.').next()?;
        let is_it = |resource: &&Resource| {
            let table = resource.section_option("postgres", "table");
            table.is_some_and(|table| table.as_str() == Some(name))
        };
        self.resources.iter().find(is_it).and_then(|r| self.resource_link(*r, label))
    }
    /// What the database does itself when records are deleted: the resources whose tables refer to that of this one with
    /// `on_delete: :delete`, or with `:nilify` and then the attribute that it clears.
    pub fn deleted_with(&self, resource: Resource) -> Vec<(Resource, Option<Atom>)> {
        let (mut found, mut waiting) = (vec![], vec![resource]);
        while let Some(deleted) = waiting.pop() {
            for other in &self.resources {
                let references = other.section_option("postgres", "references");
                let references = references.and_then(Value::as_keyword);
                for (name, options) in references.into_iter().flat_map(|all| all.iter()) {
                    let relationship = other
                        .relationship(*name)
                        .filter(|relationship| relationship.try_destination() == Some(deleted));
                    let action =
                        options.as_keyword().and_then(|options| options.get_atom("on_delete"));
                    let (Some(relationship), Some(action)) = (relationship, action) else {
                        continue;
                    };
                    let one = match action.as_str() {
                        "delete" => (*other, None),
                        "nilify" => (*other, Some(relationship.source_attribute())),
                        _ => continue,
                    };
                    if !found.contains(&one) {
                        found.push(one);
                        waiting.extend(one.1.is_none().then_some(*other));
                    }
                }
            }
        }
        found
    }
    pub fn signal_link(&self, module: &str, name: &str, label: &'static str) -> Option<Link> {
        let is_it = |signal: &SignalEntry| {
            signal.signal_module.as_str() == module && signal.signal.name.as_str() == name
        };
        let id = format!("{module}.{name}");
        self.signals.iter().any(is_it).then_some(Link {
            kind: LinkKind::Signal,
            id,
            label: label.into(),
        })
    }
}

/// Resources that have to be there because this one refers to them, whatever domain they are in.
fn needed_by(resource: Resource) -> Vec<Resource> {
    let related = |relationship: &Relationship| {
        let through = relationship.through.and_then(|through| through.try_get());
        [relationship.try_destination(), through]
    };
    let mut needed: Vec<Resource> =
        resource.relationships().iter().flat_map(related).flatten().collect();
    for action in resource.actions() {
        let run = action.run.as_ref().and_then(|run| run.as_any());
        let run = run.and_then(|run| run.downcast_ref::<RunReactor>());
        if let Some(reactor) = run.and_then(|run| run.reactor.get().ok()) {
            needed.extend(crate::reactors::resources(&reactor));
        }
        let described = resource.extensions().into_iter();
        let described = described.flat_map(|one| one.describe_action(resource, action).features);
        let changes = resource.action_changes(action).into_iter();
        let changes = changes.flat_map(|def| def.change.features(resource, action));
        for feature in described.chain(changes) {
            needed.extend(feature.links.iter().map(|link| link.resource));
        }
    }
    needed
}

/// Whether an action can be called like that. JSON has no files, so one that needs a file is always refused there.
fn works(entry: &ash_api::Entry) -> bool {
    let action = entry.resource.action(entry.action);
    let mut arguments = action.into_iter().flat_map(|action| &action.arguments);
    let needs_file = arguments.any(|argument| is_file(&argument.type_) && !argument.allow_nil);
    matches!(entry.protocol, Protocol::Files | Protocol::Admin) || !needs_file
}
/// Also for several files.
pub(crate) fn is_file(type_: &TypeRef) -> bool {
    type_.array_inner().unwrap_or(type_).is("file")
}
/// How an interface is called, with where it is.
fn entry(prefix: &str, entry: &ash_api::Entry) -> Entry {
    let prefix = prefix.trim_end_matches('/');
    let has_path = matches!(entry.protocol, Protocol::Rest | Protocol::Realtime | Protocol::Files);
    Entry {
        protocol: entry.protocol.as_str(),
        method: entry.method.clone(),
        target: if has_path { format!("{prefix}{}", entry.target) } else { entry.target.clone() },
        path: (!has_path && entry.protocol != Protocol::Admin)
            .then(|| if prefix.is_empty() { "/" } else { prefix }.to_owned()),
    }
}
/// The functions that the code interfaces of domains and resources define, with the actions they call.
fn functions(domains: &[Domain], resources: &[Resource]) -> Vec<(String, Entry)> {
    let mut functions = vec![];
    let mut add = |host: &str, namespace: Option<Atom>, resource, name: Atom, action| {
        // The macro puts the functions of a namespace on a struct of its own
        let namespace = namespace.map(|name| name.to_string()).unwrap_or_default();
        let namespace: String = namespace.split(['_', '.']).map(text::sentence).collect();
        let target = format!("{}{namespace}::{name}", text::last_segment(host));
        let entry = Entry { protocol: "rust", method: "fn".to_owned(), target, path: None };
        functions.push((action_id(resource, action), entry));
    };
    for domain in domains {
        for reference in domain.resource_references() {
            for interface in &reference.interfaces {
                let namespace = interface.namespace.or(reference.namespace);
                let resource = reference.resource.get();
                add(&domain.name(), namespace, resource, interface.name, interface.action);
            }
        }
    }
    for resource in resources.iter().filter(|resource| resource.define_interface()) {
        for interface in resource.interfaces() {
            let namespace = interface.namespace.or(resource.code_interface_namespace());
            add(&resource.name(), namespace, *resource, interface.name, interface.action);
        }
    }
    functions
}
