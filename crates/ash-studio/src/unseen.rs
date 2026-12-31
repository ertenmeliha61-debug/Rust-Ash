//! Where the studio could not follow the logic of the application.
//!
//! Each place has a node that says so. Here they are counted and listed, so that a page can mark the actions whose logic
//! is not complete, and `cargo ash doctor --strict` can refuse code that nobody could review.

use crate::Studio;
use crate::blueprint::{
    Action, Blueprint, LinkKind, Node, NodeKind, Problem, ProblemKind, Reactor, ReactorStep,
};
use crate::phrases;
use ash::Result;
use ash::tasks::Finding;
use ash::writes::Recorded;
use std::collections::{BTreeMap, BTreeSet};

fn in_nodes<'a>(nodes: &'a [Node], found: &mut Vec<&'a Node>) {
    for node in nodes {
        if node.kind == NodeKind::Unseen {
            found.push(node);
        }
        node.branches.iter().for_each(|branch| in_nodes(&branch.nodes, found));
    }
}
/// Everything that belongs to a reactor, with those that it runs.
struct Reactors<'a>(BTreeMap<&'a str, &'a Reactor>);
impl<'a> Reactors<'a> {
    fn add(&self, id: &str, seen: &mut BTreeSet<&'a str>, found: &mut Vec<&'a Node>) {
        let Some((id, reactor)) = self.0.get_key_value(id) else { return };
        // A reactor can run itself.
        if seen.insert(id) {
            self.add_steps(&reactor.steps, seen, found);
        }
    }
    fn add_steps(
        &self,
        steps: &'a [ReactorStep],
        seen: &mut BTreeSet<&'a str>,
        found: &mut Vec<&'a Node>,
    ) {
        for step in steps {
            in_nodes(&step.logic, found);
            for link in step.links.iter().filter(|link| link.kind == LinkKind::Reactor) {
                self.add(&link.id, seen, found);
            }
            step.branches.iter().for_each(|branch| self.add_steps(&branch.steps, seen, found));
        }
    }
    fn of_action(&self, action: &'a Action) -> Vec<&'a Node> {
        let (mut found, mut seen) = (vec![], BTreeSet::new());
        for step in action.stages.iter().flat_map(|stage| &stage.steps) {
            in_nodes(&step.logic, &mut found);
            for link in step.links.iter().filter(|link| link.kind == LinkKind::Reactor) {
                self.add(&link.id, &mut seen, &mut found);
            }
        }
        found
    }
}

fn problem(resource: &str, member: &str, node: &Node) -> Problem {
    let reason = node.note.clone().unwrap_or_else(|| node.title.clone());
    let code = node.code.clone().unwrap_or_default();
    let recorded = node.title.value_of(phrases::RECORDED_WRITE, "table").cloned();
    Problem {
        is_recorded: recorded.is_some(),
        kind: ProblemKind::Unseen,
        resource: Some(resource.to_owned()),
        member: Some(member.to_owned()),
        message: match recorded {
            Some(table) => {
                phrases::RECORDED_PLACE.with([("table", table), ("reason", reason.into())])
            }
            None => phrases::UNSEEN_PLACE.with([("code", code.into()), ("reason", reason.into())]),
        },
        source: node.source.clone(),
    }
}
/// Counts the places of each action, and adds all of them to the problems of the document.
pub(crate) fn add_to(document: &mut Blueprint) {
    let reactors = Reactors(document.reactors.iter().map(|one| (one.id.as_str(), one)).collect());
    let mut problems = vec![];
    let counts: Vec<usize> = document
        .actions
        .iter()
        .map(|action| {
            let found = reactors.of_action(action);
            problems.extend(found.iter().map(|node| problem(&action.resource, &action.name, node)));
            found.len()
        })
        .collect();
    for resource in &mut document.resources {
        for field in &mut resource.fields {
            let mut found = vec![];
            in_nodes(&field.logic, &mut found);
            field.unseen = found.len();
            let of_field = |node: &&Node| problem(&resource.id, &field.name, node);
            problems.extend(found.iter().map(of_field));
        }
    }
    for (action, count) in document.actions.iter_mut().zip(counts) {
        action.unseen = count;
    }
    document.problems.extend(problems);
}

/// Adds the check `logic` to `cargo ash doctor`. It finds what the studio can not follow in the functions and SQL of all
/// actions and calculations, so that `cargo ash doctor --strict` keeps code out that nobody can review with it.
///
/// Call it in the function that configures Ash, since the `ash` binary runs only that:
///
/// ```
/// use ash::domain::info::configured_domains;
/// use ash_api::Api;
/// use ash_studio::Studio;
///
/// ash_studio::add_check(|| {
///     let domains = configured_domains();
///     // Those that clients do not see have logic as well.
///     Ok(Studio::new(Api::of(domains.clone())?).domains(domains))
/// });
/// ```
pub fn add_check(studio: impl Fn() -> Result<Studio> + Send + Sync + 'static) {
    ash::tasks::add_check("logic", move || match studio() {
        Ok(studio) => studio.findings(),
        Err(error) => {
            let help = "Correct the function that was given to `ash_studio::add_check`.";
            vec![Finding::error(
                format!("There is no studio to check the logic with: {error}"),
                help,
            )]
        }
    });
}
impl Studio {
    /// What the check `logic` of `cargo ash doctor` finds, see [`add_check`].
    pub fn findings(&self) -> Vec<Finding> {
        if !cfg!(debug_assertions) {
            return vec![Finding::hint(
                "The logic of functions was not checked, because a release build does not know its source code.",
                "Run `cargo ash doctor` without `--release`.",
            )];
        }
        let document = self.document();
        let mut places: BTreeMap<(String, bool), Vec<String>> = BTreeMap::new();
        for problem in
            document.problems.iter().filter(|problem| problem.kind == ProblemKind::Unseen)
        {
            let resource =
                problem.resource.as_deref().map(crate::text::last_segment).unwrap_or_default();
            let subject = format!("{resource}.{}", problem.member.as_deref().unwrap_or_default());
            let at = problem.source.as_ref().map(|at| format!("{}:{}: ", at.file, at.line));
            let place = format!("{}{}", at.unwrap_or_default(), problem.message);
            let own = places.entry((subject, problem.is_recorded)).or_default();
            if !own.contains(&place) {
                own.push(place);
            }
        }
        let finding = |((subject, is_recorded), places): ((String, bool), Vec<String>)| {
            let (problem, help) = match is_recorded {
                true => ("It has written more than Ash Studio shows", RECORDED_HELP),
                false => ("Ash Studio can not show all of its logic", HELP),
            };
            Finding::warning(format!("{problem}:\n  {}", places.join("\n  ")), help).about(subject)
        };
        let mut findings: Vec<Finding> = places.into_iter().map(finding).collect();
        findings.extend(self.recording().and_then(|recorded| not_recorded(&document, &recorded)));
        findings
    }
}
/// Nothing is known about an action that did not run, so nobody should take it for one that was compared.
fn not_recorded(document: &Blueprint, recorded: &Recorded) -> Option<Finding> {
    const SHOWN: usize = 5;
    if recorded.ran.is_empty() {
        return Some(Finding::warning(
            "Nothing was recorded, so what actions write was not compared with what Ash Studio shows.",
            "Run `cargo ash test`, with tests that run actions, in a build with debug assertions.",
        ));
    }
    let writes = document.actions.iter().filter(|action| action.type_ != "read");
    let (ran, others): (Vec<&Action>, Vec<&Action>) =
        writes.partition(|action| recorded.ran.contains(&action.id));
    let names: Vec<&str> =
        others.iter().map(|action| crate::text::short_action(&action.id)).collect();
    let more = match names.len().saturating_sub(SHOWN) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    let problem = format!(
        "What {} of {} actions write was not compared with what Ash Studio shows, because they did not run in the tests: \
         {}{more}.",
        others.len(),
        ran.len() + others.len(),
        names[..names.len().min(SHOWN)].join(", "),
    );
    (!others.is_empty()).then(|| Finding::hint(problem, "Add tests that run them."))
}
const HELP: &str = "Write down the type of the value, call the function by its path, or let `rust-analyzer scip . --output \
                    target/index.scip` say what is called. See docs/studio.md.";
const RECORDED_HELP: &str = "Write the name of the table into the statement, or call the action by its path, so that everybody who reads the \
                             code can see it. For a table that the database writes itself, for example with a trigger, call \
                             `database_writes` of the `Studio`. See docs/studio.md.";
