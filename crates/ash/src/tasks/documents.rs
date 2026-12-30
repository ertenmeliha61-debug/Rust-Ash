//! Tasks that write diagrams and documentation.

use super::args::Args;
use super::mermaid::{self, Format};
use super::{Tasks, is_named};
use crate::domain::diagram::{DiagramOpts, mermaid_class_diagram, mermaid_er_diagram};
use crate::manifest::{Manifest, ManifestOpts};
use crate::signals::{SignalsDef, graph, registry};
use crate::{AshError, Atom, Result, policy};
use std::path::{Path, PathBuf};

/// Selects definitions by the file that contains them, or by name.
struct Only<'a>(Vec<&'a str>);
impl<'a> Only<'a> {
    fn new(args: &'a Args) -> Self {
        Only(args.values("only").collect())
    }
    /// The definitions to use, all of them when nothing was selected.
    fn select<T: Copy>(
        &self,
        definitions: Vec<T>,
        name_and_source: impl Fn(T) -> (Atom, Option<&'static str>),
    ) -> Result<Vec<T>> {
        if self.0.is_empty() {
            return Ok(definitions);
        }
        let files: Vec<Option<PathBuf>> =
            self.0.iter().map(|given| Path::new(given).canonicalize().ok()).collect();
        let mut used = vec![false; self.0.len()];
        let mut selected = vec![];
        for definition in definitions {
            let (name, source) = name_and_source(definition);
            let source = source.and_then(mermaid::locate).and_then(|path| path.canonicalize().ok());
            let mut is_selected = false;
            for (index, given) in self.0.iter().enumerate() {
                if is_named(name, given) || (source.is_some() && files[index] == source) {
                    is_selected = true;
                    used[index] = true;
                }
            }
            if is_selected {
                selected.push(definition);
            }
        }
        match used.iter().position(|used| !used) {
            None => Ok(selected),
            Some(index) => {
                Err(AshError::framework(format!("Nothing matches `--only {}`.", self.0[index])))
            }
        }
    }
}

pub(super) fn resource_diagrams(tasks: &mut Tasks, args: &Args) -> Result<()> {
    let format = Format::parse(args.value("format").unwrap_or("plain"))?;
    let type_ = args.value("type").unwrap_or("class");
    let (suffix, label) = match type_ {
        "class" => ("mermaid-class-diagram", "Class Diagram"),
        "er" => ("mermaid-er-diagram", "ER Diagram"),
        _ => {
            return Err(AshError::framework(format!(
                "Invalid resource diagram type `{type_}`.\n\nValid options are `er` or `class`."
            )));
        }
    };
    let domains = Only::new(args).select(tasks.domains()?, |d| (d.name(), d.dsl.source))?;
    let opts = DiagramOpts::default();
    for domain in domains {
        let diagram = match type_ {
            "er" => mermaid_er_diagram(&[domain], &opts),
            _ => mermaid_class_diagram(domain, &opts),
        };
        let target = (domain.dsl.source, domain.short_name().as_str());
        let message = format!("Generated {label} for {domain:?}");
        tasks.generate_diagram(target, suffix, format, &diagram, &message)?;
    }
    Ok(())
}

pub(super) fn policy_charts(tasks: &mut Tasks, args: &Args) -> Result<()> {
    if !args.has("only") && !args.has("all") {
        return Err(AshError::framework("Must pass the `--only` option or the `--all` option."));
    }
    let format = Format::parse(args.value("format").unwrap_or("plain"))?;
    let resources = tasks.domains()?.into_iter().flat_map(|domain| domain.resources()).copied();
    let with_policies = resources
        .filter(|r| r.authorizers().iter().any(|a| a.name() == "Ash.Policy.Authorizer"))
        .collect();
    let resources = Only::new(args).select(with_policies, |r| (r.name(), r.dsl.source))?;
    if resources.is_empty() {
        tasks.say("No resource has policies.");
    }
    for resource in resources {
        let target = (resource.dsl.source, resource.short_name().as_str());
        let message = format!("Generated Mermaid Flow Chart for {resource:?}");
        let chart = policy::chart::mermaid(resource);
        tasks.generate_diagram(target, "policy-flowchart", format, &chart, &message)?;
    }
    Ok(())
}

pub(super) fn livebook(tasks: &mut Tasks, args: &Args) -> Result<()> {
    let filename = args.value("filename").unwrap_or("livebook.livemd");
    let overview = crate::domain::livebook::overview(&tasks.domains()?);
    mermaid::write(Path::new(filename), &overview)?;
    tasks.say(format!("Generated Livebook ({filename})"));
    Ok(())
}

pub(super) fn signals(tasks: &mut Tasks, args: &Args) -> Result<()> {
    let format = args.value("format").unwrap_or("text");
    let output = args.value("output");
    // The definitions become known when they are used
    for domain in &tasks.domains {
        domain.resources();
    }
    let mut entries = graph::build(None);
    if !args.positional.is_empty() {
        let modules: Vec<&'static SignalsDef> =
            args.positional.iter().map(|name| signal_module(name)).collect::<Result<_>>()?;
        entries = graph::build(Some(&modules));
    }
    let content = match (format, output) {
        ("text", None) if entries.is_empty() => {
            tasks.say("No signals found.");
            return Ok(());
        }
        ("text", _) => graph::text(&entries),
        ("mermaid", _) => graph::mermaid(&entries),
        ("md", _) => mermaid::code_block(&graph::mermaid(&entries)),
        (format, None) if Format::image(format).is_some() => {
            return Err(AshError::framework(format!(
                "The `{format}` format requires the `--output` option."
            )));
        }
        (format, Some(output)) if Format::image(format).is_some() => {
            mermaid::create_image(Path::new(output), &graph::mermaid(&entries))?;
            tasks.say(format!("Generated signal map ({output})"));
            return Ok(());
        }
        _ => {
            return Err(AshError::framework(format!(
                "Invalid format `{format}`.\n\n\
                 Valid options are `text`, `mermaid`, `md`, `svg`, `pdf` or `png`."
            )));
        }
    };
    match output {
        None => tasks.say(content.trim_end()),
        Some(output) => {
            mermaid::write(Path::new(output), &content)?;
            tasks.say(format!("Generated signal map ({output})"));
        }
    }
    Ok(())
}
fn signal_module(name: &str) -> Result<&'static SignalsDef> {
    let all = registry::signal_modules();
    all.into_iter()
        .find(|def| is_named(def.name, name))
        .ok_or_else(|| AshError::framework(format!("`{name}` is not an `Ash.Signals` module.")))
}

pub(super) fn manifest(tasks: &mut Tasks, args: &Args) -> Result<()> {
    let format = args.value("format").unwrap_or("json");
    if format != "json" {
        return Err(AshError::framework(format!(
            "Unsupported format: {format}. Currently only \"json\" is supported."
        )));
    }
    let opts = ManifestOpts::new().domains(tasks.domains()?);
    let json = Manifest::generate(&opts).to_json_string(true);
    match args.value("output") {
        None => tasks.say(json),
        Some(output) => {
            mermaid::write(Path::new(output), &json)?;
            tasks.say(format!("Manifest written to {output}"));
        }
    }
    Ok(())
}
