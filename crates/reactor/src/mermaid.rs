use crate::graph::input_step;
use crate::name::Part;
use crate::{Argument, Name, Reactor, Source, Step, Value};
use std::fmt::Write;
use std::sync::Arc;

/// The direction of a diagram.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    TopToBottom,
    BottomToTop,
    #[default]
    LeftToRight,
    RightToLeft,
}
impl Direction {
    fn as_str(self) -> &'static str {
        match self {
            Direction::TopToBottom => "TB",
            Direction::BottomToTop => "BT",
            Direction::LeftToRight => "LR",
            Direction::RightToLeft => "RL",
        }
    }
}
/// Options for [`Reactor::to_mermaid`].
#[derive(Clone, Copy, Debug, Default)]
pub struct MermaidOptions {
    pub direction: Direction,
    /// Show the steps and reactors inside of steps.
    pub expand: bool,
    /// Include descriptions.
    pub describe: bool,
}

impl<V: Value> Reactor<V> {
    /// A Mermaid flowchart of the reactor.
    pub fn to_mermaid(&self, options: MermaidOptions) -> String {
        let mut diagram = Diagram { out: String::new(), options, depth: 0 };
        let direction = options.direction.as_str();
        diagram.line(format!("flowchart {direction}"));
        diagram.indented(|diagram| {
            diagram.line("start{\"Start\"}");
            diagram.line(format!("start==>{}", reactor_id(self.name())));
            diagram.reactor(self, self.name(), &[]);
        });
        diagram.out
    }
}

/// The names that steps can refer to, and the reactor whose steps and inputs they are.
struct Level<'a> {
    reactor: &'a Name,
    steps: Vec<&'a Name>,
    inputs: Vec<&'a Name>,
    /// The map step whose items the steps get, as the input `source`.
    map: Option<&'a Name>,
}

struct Diagram {
    out: String,
    options: MermaidOptions,
    depth: usize,
}
impl Diagram {
    fn line(&mut self, line: impl AsRef<str>) {
        for line in line.as_ref().split('\n') {
            let _ = writeln!(self.out, "{}{line}", "    ".repeat(self.depth));
        }
    }
    fn indented(&mut self, f: impl FnOnce(&mut Self)) {
        self.depth += 1;
        f(self);
        self.depth -= 1;
    }
    fn subgraph(&mut self, id: &str, label: &str, f: impl FnOnce(&mut Self)) {
        self.line(format!("subgraph {id}[\"{label}\"]"));
        self.indented(|diagram| {
            diagram.line(format!("direction {}", diagram.options.direction.as_str()));
            f(diagram);
        });
        self.line("end");
    }

    /// `name` tells apart several uses of a reactor.
    fn reactor<V: Value>(&mut self, reactor: &Reactor<V>, name: &Name, outer: &[Level<'_>]) {
        let transforms = reactor.transforms();
        let mut steps: Vec<Arc<Step<V>>> = reactor.graph().steps().cloned().collect();
        steps.sort_by(|a, b| a.name.cmp(&b.name));
        let inputs: Vec<(&Name, Option<&str>)> =
            reactor.inputs().iter().map(|i| (&i.name, i.description.as_deref())).collect();
        self.level(name, &inputs, &steps, reactor.returns(), None, outer, |input| {
            transforms.contains(input).then(|| input_step(input))
        });
    }
    #[allow(clippy::too_many_arguments)]
    fn level<V: Value>(
        &mut self,
        name: &Name,
        inputs: &[(&Name, Option<&str>)],
        steps: &[Arc<Step<V>>],
        returns: Option<&Name>,
        map: Option<&Name>,
        outer: &[Level<'_>],
        transformed: impl Fn(&Name) -> Option<Name>,
    ) {
        let level = Level {
            reactor: name,
            steps: steps.iter().map(|step| &step.name).collect(),
            inputs: inputs.iter().map(|(name, _)| *name).collect(),
            map,
        };
        let outer = outer.iter().map(|level| Level {
            steps: level.steps.clone(),
            inputs: level.inputs.clone(),
            ..*level
        });
        let levels: Vec<Level<'_>> = std::iter::once(level).chain(outer).collect();
        self.subgraph(&reactor_id(name), &label(name), |diagram| {
            for (input, description) in inputs {
                let id = id("input", &[name, input]);
                diagram.line(match diagram.options.describe {
                    true => {
                        let description = markdown(description.unwrap_or_default());
                        format!("{id}>\"`**Input {}**\n{description}`\"]", label(input))
                    }
                    false => format!("{id}>\"Input {}\"]", label(input)),
                });
            }
            diagram.steps(steps, &levels, &transformed);
            let return_id = return_id(name);
            diagram.line(format!("{return_id}{{\"Return\"}}"));
            let returns = match returns {
                Some(returns) => id("step", &[name, returns]),
                None => diagram.collect(name, steps),
            };
            diagram.line(format!("{returns}==>{return_id}"));
        });
    }
    /// The step that returns the results of all others. Returns its id.
    fn collect<V: Value>(&mut self, name: &Name, steps: &[Arc<Step<V>>]) -> String {
        let kind = name.parts().and_then(|parts| parts.first()).map(Part::to_string);
        let title = format!("{{{}, :return_step}}", kind.unwrap_or_default());
        let step_id = id("step", &[name, &title.as_str().into()]);
        for step in steps {
            let source = id("step", &[name, &step.name]);
            self.line(format!("{source} -->|{}|{step_id}", label(&step.name)));
        }
        self.line(format!("{step_id}[\"{title}(Reactor.Step.ReturnAllArguments)\"]"));
        step_id
    }
    fn steps<V: Value>(
        &mut self,
        steps: &[Arc<Step<V>>],
        levels: &[Level<'_>],
        transformed: &dyn Fn(&Name) -> Option<Name>,
    ) {
        for step in steps {
            let step_id = id("step", &[levels[0].reactor, &step.name]);
            for argument in &step.arguments {
                self.argument(argument, step, &step_id, levels, transformed);
            }
            for name in &step.wait_for {
                self.line(format!("{} -->|_|{step_id}", source_step(name, levels)));
            }
            self.step(step, &step_id);
            if self.options.expand {
                self.contents(step, &step_id, levels, transformed);
            }
        }
    }
    fn argument<V: Value>(
        &mut self,
        argument: &Argument<V>,
        step: &Step<V>,
        step_id: &str,
        levels: &[Level<'_>],
        transformed: &dyn Fn(&Name) -> Option<Name>,
    ) {
        let input = |name: &Name| {
            let level = levels.iter().find(|level| level.inputs.contains(&name));
            id("input", &[level.unwrap_or(&levels[0]).reactor, name])
        };
        let source = match &argument.template.source {
            Source::Value(value) => {
                let text = value.inspect();
                let value_id = id("value", &[&text.as_str().into()]);
                self.line(format!("{value_id}{{{{\"`{}`\"}}}}", markdown(&text)));
                value_id
            }
            Source::Result(name) => source_step(name, levels),
            Source::Input(name) => match transformed(name).filter(|other| *other != step.name) {
                Some(changed) => source_step(&changed, levels),
                None => input(name),
            },
            Source::Element(map) => {
                let level = levels.iter().find(|level| level.map == Some(map));
                id("input", &[level.unwrap_or(&levels[0]).reactor, &"source".into()])
            }
        };
        let mut text = label(&argument.name);
        if let Some(description) = argument.description.as_ref().filter(|_| self.options.describe) {
            text = format!("{text} -- {}", escape(description));
        }
        self.line(format!("{source} -->|{text}|{step_id}"));
    }
    fn step<V: Value>(&mut self, step: &Step<V>, step_id: &str) {
        let kind = step.implementation.describe();
        if let Some(title) = transform_title(&step.name) {
            return self.line(match self.options.describe {
                true => format!("{step_id}[\"`**{title}**`\"]"),
                false => format!("{step_id}[{title}]"),
            });
        }
        if !self.options.describe {
            let title = format!("{}({})", label(&step.name), escape(&kind));
            return self.line(format!("{step_id}[\"{title}\"]"));
        }
        let name = markdown(&label(&step.name));
        let description = step.description.as_ref();
        let description = description.map(|text| format!("\n{}", markdown(text)));
        self.line(format!(
            "{step_id}[\"`**{name} \\({}\\)**{}`\"]",
            escape(&kind),
            description.unwrap_or_default()
        ));
    }
    /// What is inside of a step.
    fn contents<V: Value>(
        &mut self,
        step: &Step<V>,
        step_id: &str,
        levels: &[Level<'_>],
        transformed: &dyn Fn(&Name) -> Option<Name>,
    ) {
        let implementation = &step.implementation;
        if let Some(reactor) = implementation.inner_reactor() {
            let name = Name::composite([Part::from(reactor.name()), Part::from(&step.name)]);
            self.reactor(reactor, &name, &[]);
            let inputs: Vec<&Name> = reactor.inputs().iter().map(|input| &input.name).collect();
            return self.links(step_id, &name, &inputs);
        }
        let branches = implementation.nested_branches();
        if branches.iter().all(Vec::is_empty) {
            return;
        }
        if !implementation.is_map() && !implementation.arguments_are_inputs() {
            return self.branches(step, step_id, branches, levels, transformed);
        }
        let kind = implementation.describe();
        let kind = if implementation.is_map() { format!("{kind}.Mermaid") } else { kind };
        let kind = Part::Module(kind.into());
        let name = Name::composite([kind, Part::from(&step.name)]);
        let waits = Name::from("_");
        let mut inputs: Vec<&Name> = step.arguments.iter().map(|argument| &argument.name).collect();
        inputs.extend(step.wait_for.iter().map(|_| &waits));
        let described: Vec<_> = inputs.iter().map(|name| (*name, None)).collect();
        let map = implementation.is_map().then_some(&step.name);
        for steps in branches {
            let returns = implementation.returned_step();
            self.level(&name, &described, &steps, returns, map, levels, transformed);
        }
        self.links(step_id, &name, &inputs);
    }
    fn links(&mut self, step_id: &str, inner: &Name, inputs: &[&Name]) {
        for input in inputs {
            self.line(format!("{step_id}-->{}", id("input", &[inner, input])));
        }
        self.line(format!("{}-->{step_id}", return_id(inner)));
    }
    fn branches<V: Value>(
        &mut self,
        step: &Step<V>,
        step_id: &str,
        branches: Vec<Vec<Arc<Step<V>>>>,
        levels: &[Level<'_>],
        transformed: &dyn Fn(&Name) -> Option<Name>,
    ) {
        let name = label(&step.name);
        let decision = format!("{step_id}_decision");
        self.line(format!("{decision}@{{shape: diamond, label: \"Decision for {name}\"}}"));
        self.line(format!("{step_id}-->{decision}"));
        for (index, steps) in branches.iter().enumerate() {
            if steps.is_empty() {
                continue;
            }
            let branch_id = format!("{step_id}_branch_{index}");
            self.line(format!("{decision}-->{branch_id}"));
            let mut names = levels[0].steps.clone();
            names.extend(steps.iter().map(|step| &step.name));
            let own = Level { steps: names, inputs: levels[0].inputs.clone(), ..levels[0] };
            let outer = levels[1..].iter().map(|level| Level {
                steps: level.steps.clone(),
                inputs: level.inputs.clone(),
                ..*level
            });
            let inner: Vec<Level<'_>> = std::iter::once(own).chain(outer).collect();
            let kind = step.implementation.describe_branch(index);
            self.subgraph(&branch_id, &format!("{kind} branch of {name}"), |diagram| {
                diagram.steps(steps, &inner, transformed);
                if let Some(returns) = step.implementation.returned_from(index) {
                    let source = id("step", &[levels[0].reactor, returns]);
                    diagram.line(format!("{source} -->|value|{step_id}"));
                }
            });
        }
    }
}
fn source_step(name: &Name, levels: &[Level<'_>]) -> String {
    let level = levels.iter().find(|level| level.steps.contains(&name));
    id("step", &[level.unwrap_or(&levels[0]).reactor, name])
}
fn transform_title(name: &Name) -> Option<String> {
    match name.parts()? {
        [Part::Name(own), Part::Name(_), Part::Name(kind), Part::Name(input)]
            if *own == "__reactor__" && *kind == "input" =>
        {
            Some(format!("Transform input {}", label(input)))
        }
        [Part::Name(own), Part::Name(_), Part::Name(argument), Part::Name(_)]
            if *own == "__reactor__" =>
        {
            Some(format!("Transform argument {}", label(argument)))
        }
        _ => None,
    }
}

fn is_simple(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}
fn reactor_id(name: &Name) -> String {
    single_id("reactor", name)
}
fn return_id(name: &Name) -> String {
    single_id("return", name)
}
fn single_id(kind: &str, name: &Name) -> String {
    match is_simple(name.as_str()) {
        true => format!("{kind}_{name}"),
        false => id(kind, &[name]),
    }
}
/// A short id that only has characters Mermaid accepts, and is the same in every run.
fn id(kind: &str, names: &[&Name]) -> String {
    // FNV-1a
    let mut hash: u32 = 0x811c_9dc5;
    for name in names {
        for byte in name.as_str().bytes().chain([0]) {
            hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
        }
    }
    format!("{kind}_{hash}")
}
fn label(name: &Name) -> String {
    escape(name.as_str())
}
/// Replaces characters that would end a label.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for char in text.replace("\r\n", "\n").chars() {
        match char {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '`' => out.push_str("&grave;"),
            '\\' => out.push_str("&bsol;"),
            '[' => out.push_str("&lsqb;"),
            ']' => out.push_str("&rsqb;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '|' => out.push_str("&verbar;"),
            '\n' | '\r' => out.push_str("&NewLine;"),
            other => out.push(other),
        }
    }
    out
}
/// Replaces characters with a meaning in Markdown.
fn markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for char in text.chars() {
        match char {
            '"' => out.push_str("&quot;"),
            '`' => out.push_str("&\\#96;"),
            '\\' | '*' | '_' | '{' | '}' | '[' | ']' | '<' | '>' | '(' | ')' | '#' | '+' | '-'
            | '.' | '!' | '|' => {
                out.push('\\');
                out.push(char);
            }
            other => out.push(other),
        }
    }
    out
}
