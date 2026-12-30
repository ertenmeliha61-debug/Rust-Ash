//! Charts of policies in the syntax of Mermaid (`Ash.Policy.Chart.Mermaid`).

use super::checks::Static;
use super::{CheckRef, Effect, Policy, PolicyCheck, info};
use crate::Resource;

const AUTHORIZED: &str = "Authorized";
const FORBIDDEN: &str = "Forbidden";

/// The flowchart of the policies of a resource.
pub fn mermaid(resource: Resource) -> String {
    Chart::of(&info::policies(None, resource)).render()
}

/// A question, with the nodes that its answers lead to.
#[derive(Clone, Debug)]
struct Node {
    id: String,
    text: String,
    /// `None` when nothing is drawn for the answer.
    if_true: Option<String>,
    if_false: Option<String>,
    /// Checks with a fixed result are not questions.
    constant: Option<bool>,
}
/// An arrow that does not depend on an answer.
#[derive(Clone, Debug)]
struct Link {
    from: String,
    to: String,
}
struct Group {
    title: String,
    nodes: Vec<Node>,
}
struct Chart {
    groups: Vec<Group>,
    links: Vec<Link>,
}

fn describe_all(checks: &[&CheckRef]) -> String {
    checks.iter().map(|check| check.describe()).collect::<Vec<_>>().join(" and ")
}
fn fixed_result(check: &CheckRef) -> Option<bool> {
    check.downcast::<Static>().map(|fixed| fixed.result)
}
/// The condition without `always()`.
fn relevant_condition(policy: &Policy) -> Vec<&CheckRef> {
    policy.condition.iter().filter(|check| fixed_result(check) != Some(true)).collect()
}
/// The result of a relevant condition that does not depend on anything.
fn fixed_condition(condition: &[&CheckRef]) -> Option<bool> {
    if condition.iter().any(|check| fixed_result(check) == Some(false)) {
        return Some(false);
    }
    condition.is_empty().then_some(true)
}

impl Chart {
    fn of(policies: &[Policy]) -> Chart {
        let mut groups: Vec<Group> = at_least_one_applies(policies).into_iter().collect();
        for (index, policy) in policies.iter().enumerate() {
            groups.push(policy_group(policy, index, index + 1 == policies.len()));
        }
        let mut chart = Chart { groups, links: vec![] };
        chart.remove_constants();
        chart.collapse_equal_answers();
        chart
    }

    fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.groups.iter().flat_map(|group| &group.nodes)
    }
    fn nodes_mut(&mut self) -> impl Iterator<Item = &mut Node> {
        self.groups.iter_mut().flat_map(|group| &mut group.nodes)
    }
    fn remove_node(&mut self, id: &str) {
        self.groups.iter_mut().for_each(|group| group.nodes.retain(|node| node.id != id));
    }

    /// Lets everything that leads to a check with a fixed result lead to where that result does.
    fn remove_constants(&mut self) {
        loop {
            let found = self.nodes().find_map(|n| n.constant.map(|result| (n.clone(), result)));
            let Some((node, result)) = found else { return };
            let destination = if result { node.if_true } else { node.if_false };
            self.remove_node(&node.id);
            let id = Some(node.id);
            for other in self.nodes_mut() {
                for answer in [&mut other.if_true, &mut other.if_false] {
                    if *answer == id {
                        *answer = destination.clone();
                    }
                }
            }
        }
    }

    /// Questions whose answer does not matter become a simple arrow.
    fn collapse_equal_answers(&mut self) {
        let mut links = vec![];
        for node in self.nodes_mut().filter(|node| node.id != AT_LEAST_ONE) {
            if node.if_true.is_some() && node.if_true == node.if_false {
                let to = node.if_true.take().unwrap_or_default();
                node.if_false = None;
                links.push(Link { from: node.id.clone(), to });
            }
        }
        self.links = links;
    }

    fn render(&self) -> String {
        let mut lines = vec!["flowchart TB".to_owned()];
        for group in self.groups.iter().filter(|group| !group.nodes.is_empty()) {
            lines.push(format!("subgraph {}", group.title));
            lines.push("direction TB".into());
            for node in &group.nodes {
                let text = node.text.replace('"', "'");
                lines.push(if node.id == AT_LEAST_ONE {
                    format!("{}[\"{text}\"]", node.id)
                } else {
                    format!("{}{{\"{text}\"}}", node.id)
                });
            }
            lines.push("end".into());
            for node in &group.nodes {
                let mut answers =
                    vec![("True", node.if_true.as_ref()), ("False", node.if_false.as_ref())];
                if node.id == AT_LEAST_ONE {
                    answers.reverse();
                }
                for (answer, destination) in answers {
                    if let Some(destination) = destination {
                        lines.push(format!("{}--{answer}-->{destination}", node.id));
                    }
                }
            }
        }
        lines.push("subgraph results[Results]".into());
        lines.push(format!("{AUTHORIZED}([{AUTHORIZED}])"));
        lines.push(format!("{FORBIDDEN}([{FORBIDDEN}])"));
        lines.push("end".into());
        for Link { from, to } in &self.links {
            let phrase = if [AUTHORIZED, FORBIDDEN].contains(&to.as_str()) { "" } else { "Or" };
            lines.push(format!("{from}--{phrase}-->{to}"));
        }
        lines.join("\n")
    }
}

const AT_LEAST_ONE: &str = "at_least_one_policy";

/// The question whether any policy applies at all, unless no policy has a condition.
fn at_least_one_applies(policies: &[Policy]) -> Option<Group> {
    let conditions: Vec<String> = policies
        .iter()
        .map(relevant_condition)
        .filter(|condition| !condition.is_empty())
        .map(|condition| describe_all(&condition))
        .collect();
    let text = match &conditions[..] {
        [] => return None,
        [condition] => condition.clone(),
        conditions => {
            let wrap = |text: &String| {
                if text.contains(" and ") { format!("({text})") } else { text.clone() }
            };
            conditions.iter().map(wrap).collect::<Vec<_>>().join("\nor ")
        }
    };
    let node = Node {
        id: AT_LEAST_ONE.into(),
        text,
        if_true: Some("0_conditions".into()),
        if_false: Some(FORBIDDEN.into()),
        constant: None,
    };
    Some(Group { title: "at least one policy applies".into(), nodes: vec![node] })
}

fn policy_group(policy: &Policy, index: usize, last: bool) -> Group {
    let next = if last { AUTHORIZED.to_owned() } else { format!("{}_conditions", index + 1) };
    let condition = relevant_condition(policy);
    let mut nodes = vec![Node {
        id: format!("{index}_conditions"),
        text: describe_all(&condition),
        if_true: Some(format!("{index}_checks_0")),
        if_false: Some(next.clone()),
        constant: fixed_condition(&condition),
    }];
    for (position, PolicyCheck { effect, check, .. }) in policy.checks.iter().enumerate() {
        let following = (position + 1 < policy.checks.len())
            .then(|| format!("{index}_checks_{}", position + 1));
        // A bypass that does not authorize is ignored.
        let failed = if policy.bypass { next.clone() } else { FORBIDDEN.into() };
        let authorized = if policy.bypass { AUTHORIZED.into() } else { next.clone() };
        let undecided = following.unwrap_or_else(|| failed.clone());
        let (if_true, if_false) = match effect {
            Effect::AuthorizeIf => (authorized, undecided),
            Effect::AuthorizeUnless => (undecided, authorized),
            Effect::ForbidIf => (failed, undecided),
            Effect::ForbidUnless => (undecided, failed),
        };
        nodes.push(Node {
            id: format!("{index}_checks_{position}"),
            text: check.describe(),
            if_true: Some(if_true),
            if_false: Some(if_false),
            constant: fixed_result(check),
        });
    }
    let title = match policy.description.as_deref() {
        Some(description) if !description.is_empty() => {
            format!("Policy {}[{description}]", index + 1)
        }
        _ => format!("Policy {}", index + 1),
    };
    Group { title, nodes }
}
