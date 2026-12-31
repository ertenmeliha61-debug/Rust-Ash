//! Tasks of a project, such as `setup`, `codegen` and the generation of diagrams.
//!
//! They need the definitions of the application, so it has a small binary that runs them:
//!
//! ```no_run
//! # mod my_app { pub mod config { pub fn init() {} } }
//! fn main() -> std::process::ExitCode {
//!     my_app::config::init();
//!     ash::tasks::main()
//! }
//! ```
//!
//! `cargo ash install` creates it as `src/bin/ash.rs`, and `cargo ash <task>` calls it. The tasks
//! work on the domains in [`Config::domains`](crate::config::Config::domains).

mod args;
mod doctor;
mod documents;
mod extensions;
mod gettext;
mod mermaid;
mod verify;

pub use args::TaskOption;
pub use doctor::{Finding, Severity, add_check};
pub use extensions::ExtensionTask;

use crate::domain::info::configured_domains;
use crate::resource::info::default_short_name;
use crate::{AshError, Atom, Domain, Result};
use args::Args;
use std::any::Any;
use std::fmt::Write as _;
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::process::ExitCode;

/// A task, as listed by the help.
pub struct Task {
    /// One or more words: `manifest dump`.
    pub name: &'static str,
    /// The arguments in front of the options.
    pub arguments: &'static str,
    pub summary: &'static str,
    /// What there is to know in addition to the summary.
    pub details: &'static str,
    pub options: &'static [TaskOption],
    run: Run,
}
enum Run {
    Task(fn(&mut Tasks, &Args) -> Result<()>),
    /// Hands all arguments to the extensions.
    Extensions(fn(&mut Tasks, &[String]) -> Result<()>),
}

const DOMAINS: TaskOption = TaskOption::value(
    "domains",
    "NAMES",
    "Only use the extensions of these domains, separated by commas",
);
const DIAGRAM_FORMAT: TaskOption = TaskOption::value(
    "format",
    "FORMAT",
    "`plain` (the default), `md`, `svg`, `pdf` or `png`. Images need the Mermaid CLI",
)
.short('f');

/// Every task.
pub static TASKS: &[Task] = &[
    Task {
        name: "codegen",
        arguments: "[NAME]",
        summary: "Run the code generators of all extensions",
        details: "NAME describes the changes, for extensions that need a name, such as the ones \
                  that generate migrations. Extensions can take more options.\n\n\
                  While you work, `--dev` generates code with a temporary name. When you are done, \
                  run `codegen` again with a name: it replaces the temporary code.",
        options: &[
            TaskOption::flag("dry-run", "Print the generated code instead of writing it"),
            TaskOption::flag("check", "Fail if there is code to generate, and write nothing"),
            TaskOption::flag("dev", "Generate temporary code that needs no name"),
            DOMAINS,
        ],
        run: Run::Extensions(extensions::codegen),
    },
    Task {
        name: "setup",
        arguments: "",
        summary: "Set up all extensions, for example their databases",
        details: "Failures do not stop the setup of the other extensions, and are listed at the \
                  end. Extensions can take more options.",
        options: &[DOMAINS],
        run: Run::Extensions(extensions::setup),
    },
    Task {
        name: "migrate",
        arguments: "",
        summary: "Run the migrations of all extensions",
        details: "Extensions can take more options.",
        options: &[DOMAINS],
        run: Run::Extensions(extensions::migrate),
    },
    Task {
        name: "rollback",
        arguments: "",
        summary: "Roll back the migrations of all extensions",
        details: "Extensions can take more options.",
        options: &[DOMAINS],
        run: Run::Extensions(extensions::rollback),
    },
    Task {
        name: "tear-down",
        arguments: "",
        summary: "Remove what `setup` created",
        details: "Extensions can take more options.",
        options: &[DOMAINS],
        run: Run::Extensions(extensions::tear_down),
    },
    Task {
        name: "reset",
        arguments: "",
        summary: "Run `tear-down`, and then `setup`",
        details: "Extensions can take more options.",
        options: &[DOMAINS],
        run: Run::Extensions(extensions::reset),
    },
    Task {
        name: "verify",
        arguments: "",
        summary: "Check the definitions of all domains and resources",
        details: "Prints errors and warnings, and fails when there are errors.",
        options: &[],
        run: Run::Task(verify::verify),
    },
    Task {
        name: "doctor",
        arguments: "",
        summary: "Check what has to be right before the application goes into production",
        details: "Prints everything that `verify` finds, resources that clients can use without \
                  policies, secrets that are not hidden, jobs without a queue, missing translations \
                  and so on, each with what to do about it.\n\n\
                  Fails when there are errors. Applications and extensions can add checks with \
                  `ash::tasks::add_check`.",
        options: &[
            TaskOption::flag("strict", "Also fail when there are warnings"),
            TaskOption::value(
                "check",
                "NAME",
                "Only run the check with this name. Can be given several times",
            ),
            TaskOption::flag("json", "Print the findings as JSON"),
        ],
        run: Run::Task(doctor::doctor),
    },
    Task {
        name: "signals",
        arguments: "[MODULES]..",
        summary: "Print what emits signals, and what listens to them",
        details: "Give the names of signal modules to only print their signals.",
        options: &[
            TaskOption::value(
                "format",
                "FORMAT",
                "`text` (the default), `mermaid`, `md`, `svg`, `pdf` or `png`. Images need \
                 `--output` and the Mermaid CLI",
            )
            .short('f'),
            TaskOption::value("output", "FILE", "Write to a file instead of printing").short('o'),
        ],
        run: Run::Task(documents::signals),
    },
    Task {
        name: "manifest dump",
        arguments: "",
        summary: "Print the public interface of the application as JSON",
        details: "The manifest contains resources, types, and the actions that can be called.",
        options: &[
            TaskOption::value("output", "FILE", "Write to a file instead of printing").short('o'),
            TaskOption::value("format", "FORMAT", "Only `json` is supported"),
        ],
        run: Run::Task(documents::manifest),
    },
    Task {
        name: "generate-resource-diagrams",
        arguments: "",
        summary: "Write a Mermaid diagram of the resources of each domain",
        details: "The files are created next to the ones that define the domains. \
                  See https://github.com/mermaid-js/mermaid-cli for the Mermaid CLI.",
        options: &[
            TaskOption::value("type", "TYPE", "`class` (the default) or `er`").short('t'),
            TaskOption::value(
                "only",
                "DOMAIN",
                "Only this domain: its name, or the path of its file. Can be repeated",
            )
            .short('o'),
            DIAGRAM_FORMAT,
        ],
        run: Run::Task(documents::resource_diagrams),
    },
    Task {
        name: "generate-policy-charts",
        arguments: "",
        summary: "Write a Mermaid flow chart of the policies of resources",
        details: "The files are created next to the ones that define the resources. \
                  See https://github.com/mermaid-js/mermaid-cli for the Mermaid CLI.",
        options: &[
            TaskOption::flag("all", "Every resource with policies").short('a'),
            TaskOption::value(
                "only",
                "RESOURCE",
                "Only this resource: its name, or the path of its file. Can be repeated",
            )
            .short('o'),
            DIAGRAM_FORMAT,
        ],
        run: Run::Task(documents::policy_charts),
    },
    Task {
        name: "generate-livebook",
        arguments: "",
        summary: "Write documentation of all domains as Markdown",
        details: "The file can be opened as a Livebook.",
        options: &[
            TaskOption::value("filename", "FILE", "Defaults to `livebook.livemd`").short('f')
        ],
        run: Run::Task(documents::livebook),
    },
    Task {
        name: "gen gettext",
        arguments: "",
        summary: "Copy the error messages of Ash into your project, to translate them",
        details: "Creates `gettext/ash.pot`. With another domain, the messages are merged into its \
                  file. Running it again only updates them.",
        options: &[
            TaskOption::value("domain", "NAME", "The gettext domain. Defaults to `ash`").short('d'),
            TaskOption::value("directory", "DIRECTORY", "Defaults to `gettext`"),
        ],
        run: Run::Task(gettext::generate),
    },
];

/// Runs the task in the arguments of the process, and prints errors. This is all that the binary
/// of a project has to do, after it configured Ash.
pub fn main() -> ExitCode {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if definition_error(info.payload()).is_none() {
            hook(info)
        }
    }));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = catch_unwind(AssertUnwindSafe(|| {
        execute(configured_domains(), &args, &mut std::io::stdout().lock())
    }));
    match result {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(Failure::Usage(message))) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
        Ok(Err(Failure::Failed(error))) => {
            eprintln!("error: {}", error.to_string().trim_end());
            ExitCode::FAILURE
        }
        Err(panic) => match definition_error(&*panic) {
            Some(message) => {
                eprintln!("error: {message}");
                ExitCode::FAILURE
            }
            None => resume_unwind(panic),
        },
    }
}
/// The message of a panic because of an invalid definition.
fn definition_error(panic: &(dyn Any + Send)) -> Option<&str> {
    let message = panic.downcast_ref::<String>()?;
    message.starts_with("invalid definition of ").then_some(message)
}

/// Runs a task with the [configured](crate::config::Config::domains) domains:
/// `run(["codegen", "--check"])`.
pub fn run(args: impl IntoIterator<Item = impl Into<String>>) -> Result<()> {
    run_for(&configured_domains(), args, &mut std::io::stdout().lock())
}
/// Runs a task for the given domains, and writes its output to `out`.
pub fn run_for(
    domains: &[Domain],
    args: impl IntoIterator<Item = impl Into<String>>,
    out: &mut dyn Write,
) -> Result<()> {
    let args: Vec<String> = args.into_iter().map(Into::into).collect();
    execute(domains.to_vec(), &args, out).map_err(|failure| match failure {
        Failure::Usage(message) => AshError::framework(message),
        Failure::Failed(error) => error,
    })
}

enum Failure {
    /// The arguments make no sense.
    Usage(String),
    Failed(AshError),
}
/// The tasks of a project, with the domains they are about.
struct Tasks<'a> {
    domains: Vec<Domain>,
    out: &'a mut dyn Write,
}
impl Tasks<'_> {
    fn say(&mut self, text: impl AsRef<str>) {
        // The reader may be gone, as in `cargo ash signals | head`
        _ = writeln!(self.out, "{}", text.as_ref());
    }
    /// The domains, or an error when there are none.
    fn domains(&self) -> Result<Vec<Domain>> {
        if self.domains.is_empty() {
            return Err(AshError::framework(
                "There are no domains. Add them to `Config::domains`, or let \
                 `cargo ash set domains` do it.",
            ));
        }
        Ok(self.domains.clone())
    }
    /// The domains in `--domains`, or all of them.
    fn selected_domains(&self, args: &[String]) -> Result<Vec<Domain>> {
        let mut args = args.iter();
        let mut names = "";
        while let Some(arg) = args.next() {
            if arg == "--domains" {
                names = args.next().map_or("", |names| names.as_str());
            } else if let Some(given) = arg.strip_prefix("--domains=") {
                names = given;
            }
        }
        let domains = self.domains()?;
        let names: Vec<&str> = names.split(',').filter(|name| !name.is_empty()).collect();
        if names.is_empty() {
            return Ok(domains);
        }
        let find = |name: &&str| {
            let found = domains.iter().find(|domain| is_named(domain.name(), name)).copied();
            found.ok_or_else(|| AshError::framework(format!("There is no domain named {name}.")))
        };
        names.iter().map(find).collect()
    }
}
/// Whether a definition can be called `given`: by its full name, or by the end of it. The module
/// that is named after the definition can be left out, and dots are fine as separators.
fn is_named(name: Atom, given: &str) -> bool {
    let parts = |name: &str| {
        let mut parts: Vec<String> =
            name.replace("::", ".").split('.').map(str::to_owned).collect();
        let short_name = default_short_name(Atom::new(name));
        if parts.len() > 1 && parts[parts.len() - 2] == short_name.as_str() {
            parts.remove(parts.len() - 2);
        }
        parts
    };
    parts(&name).ends_with(&parts(given.strip_prefix("crate::").unwrap_or(given)))
}

/// The task that the arguments start with, and the other arguments.
fn find_task(args: &[String]) -> Option<(&'static Task, &[String])> {
    TASKS.iter().find_map(|task| {
        let words: Vec<&str> = task.name.split(' ').collect();
        let (given, rest) = args.split_at_checked(words.len())?;
        let matches = given.iter().zip(words).all(|(given, word)| given.replace('_', "-") == word);
        matches.then_some((task, rest))
    })
}

fn execute(domains: Vec<Domain>, args: &[String], out: &mut dyn Write) -> Result<(), Failure> {
    let mut tasks = Tasks { domains, out };
    let is_help = |arg: &String| arg == "--help" || arg == "-h";
    match args.first().map(String::as_str) {
        None | Some("--help" | "-h") => {
            tasks.say(overview());
            return Ok(());
        }
        Some("--version" | "-V") => {
            tasks.say(format!("ash {}", env!("CARGO_PKG_VERSION")));
            return Ok(());
        }
        Some("help") if args.len() == 1 => {
            tasks.say(overview());
            return Ok(());
        }
        _ => {}
    }
    let (asks_help, args) = match args.split_first() {
        Some((first, rest)) if first == "help" => (true, rest),
        _ => (args.iter().any(is_help), args),
    };
    let Some((task, rest)) = find_task(args) else {
        return Err(Failure::Usage(format!("unknown task `{}`\n\n{}", args.join(" "), overview())));
    };
    if asks_help {
        tasks.say(task.help());
        return Ok(());
    }
    let result = match task.run {
        Run::Extensions(run) => run(&mut tasks, rest),
        Run::Task(run) => {
            let args = Args::parse(task.options, rest).and_then(|args| {
                let unexpected = args.positional.first().filter(|_| task.arguments.is_empty());
                match unexpected {
                    Some(argument) => Err(format!("unexpected argument `{argument}`")),
                    None => Ok(args),
                }
            });
            let args = args.map_err(|error| {
                Failure::Usage(format!("{error}\n\nSee `cargo ash {} --help`", task.name))
            })?;
            run(&mut tasks, &args)
        }
    };
    result.map_err(Failure::Failed)
}

fn overview() -> String {
    let width = TASKS.iter().map(|task| task.name.len()).max().unwrap_or(0);
    let mut out = String::from("Usage: cargo ash <TASK> [OPTIONS]\n\nTasks:\n");
    for task in TASKS {
        _ = writeln!(out, "  {:width$}  {}", task.name, task.summary);
    }
    out + "\nSee `cargo ash <TASK> --help` for the options of a task."
}
impl Task {
    /// The help of the task.
    pub fn help(&self) -> String {
        let mut usage = vec!["cargo ash", self.name, self.arguments, "[OPTIONS]"];
        usage.retain(|part| !part.is_empty());
        let mut out = format!("{}\n\n{}\n\n", self.summary, wrap(self.details, 0));
        _ = writeln!(out, "Usage: {}\n\nOptions:", usage.join(" "));
        let help = TaskOption::flag("help", "Print this help").short('h');
        let options: Vec<(String, &str)> = (self.options.iter().chain([&help]))
            .map(|option| {
                let short = option.short.map_or("    ".into(), |short| format!("-{short}, "));
                let value = option.value.map_or(String::new(), |value| format!(" <{value}>"));
                (format!("  {short}--{}{value}", option.name), option.help)
            })
            .collect();
        let width = options.iter().map(|(name, _)| name.len()).max().unwrap_or(0) + 2;
        for (name, help) in options {
            _ = writeln!(out, "{name:width$}{}", wrap(help, width));
        }
        out.trim_end().to_owned()
    }
}
/// Breaks lines, and indents all but the first one.
fn wrap(text: &str, indent: usize) -> String {
    let mut out = String::new();
    for (index, paragraph) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let mut column = indent;
        for word in paragraph.split(' ').filter(|word| !word.is_empty()) {
            if column > indent && column + word.len() >= 100 {
                out += &format!("\n{}", " ".repeat(indent));
                column = indent;
            }
            if column > indent {
                out.push(' ');
                column += 1;
            }
            out += word;
            column += word.len();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_definitions_by_the_end_of_their_name() {
        let name = Atom::new("helpdesk::support::ticket::Ticket");
        for given in [
            "helpdesk::support::ticket::Ticket",
            "helpdesk::support::Ticket",
            "support::Ticket",
            "Ticket",
            "crate::support::Ticket",
            "support.Ticket",
        ] {
            assert!(is_named(name, given), "{given}");
        }
        assert!(!is_named(name, "icket") && !is_named(name, "Support"));
        assert!(is_named(Atom::new("blog::Blog"), "Blog"));
        assert!(!is_named(Atom::new("shop::blog::Post"), "shop::Post"));
    }
    #[test]
    fn finds_tasks() {
        let find = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
            find_task(&args).map(|(task, rest)| (task.name, rest.to_vec()))
        };
        assert_eq!(find(&["tear_down"]), Some(("tear-down", vec![])));
        assert_eq!(find(&["gen", "gettext", "x"]), Some(("gen gettext", vec!["x".into()])));
        assert_eq!(find(&["gen"]), None);
    }
    #[test]
    fn every_task_has_help() {
        for task in TASKS {
            let help = task.help();
            assert!(help.lines().all(|line| line.chars().count() <= 100), "{help}");
            assert!(help.contains(&format!("Usage: cargo ash {}", task.name)));
        }
    }
}
