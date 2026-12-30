//! Diagrams and documents about domains, policies and signals.

use super::support::Definition;
use super::{assert_none, diagram_domains, lines, random};
use ash::domain::diagram::{DiagramOpts, mermaid_class_diagram_of, mermaid_er_diagram};
use ash::domain::livebook;
use ash::signals::graph;
use ash::{Atom, Domain, Resource};
use serde_json::Value as Json;
use std::collections::{HashMap, HashSet};

#[test]
fn diagrams() {
    crate::configure();
    let mut domains: HashMap<&str, Domain> = HashMap::new();
    let mut charts: HashMap<&str, Resource> = HashMap::new();
    for definition in &diagram_domains::definitions() {
        match definition {
            Definition::Domain(name, build) => _ = domains.insert(name, build().unwrap()),
            Definition::Resource(name, build) => _ = charts.insert(name, build().unwrap()),
        }
    }
    let resources: HashSet<Atom> = (domains.values())
        .flat_map(|domain| domain.resources())
        .map(|resource| resource.name())
        .collect();
    let everything = DiagramOpts { indent: "  ".into(), show_private: true, full_names: true };

    let mut differences = vec![];
    let mut compare = |what: String, original: &Json, port: String| {
        // The original can not name the types of some fields
        if let Some(original) = original.as_str()
            && original != port
        {
            differences.push(format!("{what}\n--- original\n{original}\n--- port\n{port}"));
        }
    };
    for case in lines("diagrams.jsonl") {
        if let Some(name) = case["domain"].as_str() {
            let domain = domains[name];
            let class = mermaid_class_diagram_of(&[domain], &everything);
            let er = mermaid_er_diagram(&[domain], &everything);
            compare(
                format!("livebook of {name}"),
                &case["livebook"],
                livebook::overview(&[domain]),
            );
            compare(format!("classes of {name}"), &case["class"], class);
            compare(format!("entities of {name}"), &case["er"], er);
        } else if let Some(name) = case["resource"].as_str() {
            let chart = ash::policy::chart::mermaid(charts[name]);
            compare(format!("policies of {name}"), &case["policies"], chart);
        } else {
            let mut entries = graph::build(Some(&[random::WorldSignals::signals().get()]));
            for entry in &mut entries {
                let (emitters, listeners) = (&mut entry.emitters, &mut entry.listeners);
                emitters.retain(|emitter| resources.contains(&emitter.resource.name()));
                emitters.sort_by_key(|emitter| {
                    (emitter.resource.name().as_str(), emitter.action.as_str())
                });
                listeners.retain(|listener| resources.contains(&listener.resource));
                listeners
                    .sort_by_key(|listener| (listener.resource.as_str(), listener.name.as_str()));
            }
            compare("signals as text".into(), &case["text"], graph::text(&entries));
            compare("signals as diagram".into(), &case["mermaid"], graph::mermaid(&entries));
        }
    }
    assert_none(&differences);
}
