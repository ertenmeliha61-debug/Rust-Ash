//! The command line of `cargo ash`.

use crate::extend::{Role, extend};
use crate::generate::{self, ResourceOptions};
use crate::install::{InstallOptions, install};
use crate::run::{BuildOptions, run_task, run_tests};
use crate::sections::{
    self, CacheOptions, LimitOptions, LockOptions, ScheduleOptions, StateOptions,
};
use crate::{Error, Name, Project, Result, config, gettext};
use clap::{Parser, Subcommand};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Model your domain, derive the rest
#[derive(Debug, Parser)]
#[command(
    name = "cargo ash",
    bin_name = "cargo ash",
    version,
    max_term_width = 100,
    after_help = "`verify` and the tasks below it run in the `ash` binary of the package, which \
                  `install` creates, since they need the definitions of the application. The other \
                  ones only read and change source files."
)]
struct Cli {
    /// The Cargo.toml of the package. Defaults to the one of the current directory
    #[arg(long, value_name = "PATH", global = true)]
    manifest_path: Option<PathBuf>,
    #[command(subcommand)]
    task: Task,
}

/// What to do with changes of source files.
#[derive(Clone, Debug, Default, clap::Args)]
struct Changes {
    /// Show the changes, but do not write them
    #[arg(long)]
    dry_run: bool,
    /// Write the changes without asking
    #[arg(short, long)]
    yes: bool,
}

#[derive(Debug, Subcommand)]
enum Task {
    /// Set up Ash in a package
    ///
    /// Adds the dependency, a function with recommended settings (src/config.rs), which `main`
    /// calls, and the binary that runs the tasks of your application (src/bin/ash.rs).
    Install {
        #[command(flatten)]
        options: InstallOptions,
        #[command(flatten)]
        changes: Changes,
    },
    /// Generate domains, resources, types, changes and so on
    ///
    /// Names are paths such as `support::Ticket`, or `Support.Ticket`. Every definition gets a file
    /// of its own, here src/support/ticket.rs, and its module exports it.
    #[command(subcommand, visible_alias = "generate")]
    Gen(Generator),
    /// Add extensions to resources and domains
    ///
    /// Extensions are paths, or for resources one of the short names `ets`, `mnesia`, `simple`,
    /// `embedded`, `policies`, `pub_sub`, `api`, `jobs`, `cache`, `limits`, `history`, `archive`,
    /// `states`, `search`, `auth`, `mails` and `webhooks`. The crate of an extension is added to the
    /// dependencies. Domains can have `policies`.
    #[command(after_help = "Example: cargo ash extend support::Ticket ets,policies")]
    Extend {
        /// Resources and domains, separated by commas
        subject: String,
        /// Extensions, separated by commas or spaces
        #[arg(required = true, value_delimiter = ',')]
        extensions: Vec<String>,
        /// What the extensions are. Defaults to the traits they implement in this package
        #[arg(long = "as", value_enum)]
        role: Option<Role>,
        #[command(flatten)]
        changes: Changes,
    },
    /// Change settings
    #[command(subcommand)]
    Set(Setting),
    /// Work with translations of messages
    #[command(subcommand)]
    Gettext(Gettext),

    /// Run the tests, and compare what actions write with what Ash Studio shows
    ///
    /// While the tests run, every table that an action really writes is recorded, however that happens: with SQL that
    /// is put together when it runs, or with a trigger. Whatever Ash Studio does not show is a place that nobody finds
    /// when they review the code there.
    ///
    /// Needs the check `logic`, which `ash_studio::add_check` adds, and tests with debug assertions.
    #[command(after_help = "Example: cargo ash test --strict -- --workspace")]
    Test {
        /// Also fail when Ash Studio does not show everything
        #[arg(long)]
        strict: bool,
        /// Features of the package to activate for its `ash` binary
        #[arg(long, value_name = "FEATURES")]
        features: Option<String>,
        /// The arguments of `cargo test`
        #[arg(last = true, value_name = "ARGUMENTS")]
        args: Vec<String>,
    },

    #[command(flatten)]
    Application(ApplicationTask),
}

#[derive(Debug, Subcommand)]
enum Generator {
    /// Create a domain
    #[command(after_help = "Example: cargo ash gen domain Support")]
    Domain {
        /// The path of the domain, such as `Support`
        name: String,
        /// Do nothing if the domain already exists
        #[arg(long)]
        ignore_if_exists: bool,
        #[command(flatten)]
        changes: Changes,
    },
    /// Create a resource, or add to an existing one
    ///
    /// The resource is added to its domain, which is created if it does not exist.
    #[command(after_help = "Example:\n  \
        cargo ash gen resource support::Ticket \\\n    \
          --default-actions read,create \\\n    \
          --uuid-primary-key id \\\n    \
          --attribute subject:string:required:public \\\n    \
          --relationship belongs_to:representative:support::Representative \\\n    \
          --timestamps \\\n    \
          --extend ets")]
    Resource {
        /// The path of the resource, such as `support::Ticket`
        name: String,
        #[command(flatten)]
        options: Box<ResourceOptions>,
        #[command(flatten)]
        changes: Changes,
    },
    /// Create a fragment for what all resources have in common, and add it to all of them
    #[command(
        alias = "base_resource",
        after_help = "Example: cargo ash gen base-resource BaseResource"
    )]
    BaseResource {
        /// The path of the fragment, such as `BaseResource`
        name: String,
        #[command(flatten)]
        changes: Changes,
    },
    /// Create a type with a fixed set of values
    #[command(after_help = "Example: \
        cargo ash gen enum support::ticket::Status open,closed --short-name ticket_status")]
    Enum {
        /// The path of the type, such as `support::ticket::Status`
        name: String,
        /// The values, separated by commas
        #[arg(required = true, value_delimiter = ',')]
        values: Vec<String>,
        /// Use the type like a built in one, as `:short_name`
        #[arg(short, long)]
        short_name: Option<String>,
        /// Do nothing if the type already exists
        #[arg(long)]
        ignore_if_exists: bool,
        #[command(flatten)]
        changes: Changes,
    },
    /// Run an action at certain times
    ///
    /// Creates a generic action when there is none with this name.
    #[command(after_help = "Example: \
        cargo ash gen schedule support::Ticket close_old --cron \"0 3 * * *\" --timezone Asia/Seoul")]
    Schedule {
        /// The path of the resource, such as `support::Ticket`
        resource: String,
        /// The name of the action
        action: String,
        #[command(flatten)]
        options: ScheduleOptions,
        #[command(flatten)]
        changes: Changes,
    },
    /// Keep the results of a read action
    #[command(after_help = "Example: cargo ash gen cache support::Ticket read --ttl 60")]
    Cache {
        /// The path of the resource, such as `support::Ticket`
        resource: String,
        /// The name of the action
        action: String,
        #[command(flatten)]
        options: CacheOptions,
        #[command(flatten)]
        changes: Changes,
    },
    /// Limit how often an action can be called
    #[command(after_help = "Example: \
        cargo ash gen limit support::Ticket open --to 10 --per 60 --by actor")]
    Limit {
        /// The path of the resource, such as `support::Ticket`
        resource: String,
        /// The name of the action
        action: String,
        #[command(flatten)]
        options: LimitOptions,
        #[command(flatten)]
        changes: Changes,
    },
    /// Let an action run only once at a time
    #[command(after_help = "Example: \
        cargo ash gen lock support::Ticket import --by supplier --wait 5")]
    Lock {
        /// The path of the resource, such as `support::Ticket`
        resource: String,
        /// The name of the action
        action: String,
        #[command(flatten)]
        options: LockOptions,
        #[command(flatten)]
        changes: Changes,
    },
    /// Let only certain actions change a state
    ///
    /// Creates an update for each transition whose action does not exist.
    #[command(after_help = "Example: \
        cargo ash gen states support::Ticket --field status --transition \"close:open->closed\"")]
    States {
        /// The path of the resource, such as `support::Ticket`
        resource: String,
        #[command(flatten)]
        options: StateOptions,
        #[command(flatten)]
        changes: Changes,
    },
    /// Create a custom change
    #[command(after_help = "Example: cargo ash gen change changes::Slugify")]
    Change {
        /// The path of the change, such as `changes::Slugify`
        name: String,
        #[command(flatten)]
        changes: Changes,
    },
    /// Create a custom preparation
    #[command(after_help = "Example: cargo ash gen preparation preparations::Top5")]
    Preparation {
        /// The path of the preparation, such as `preparations::Top5`
        name: String,
        #[command(flatten)]
        changes: Changes,
    },
    /// Create a custom validation
    #[command(after_help = "Example: cargo ash gen validation validations::IsPrime")]
    Validation {
        /// The path of the validation, such as `validations::IsPrime`
        name: String,
        #[command(flatten)]
        changes: Changes,
    },
    /// Create a custom expression
    #[command(
        alias = "custom_expression",
        after_help = "Example: cargo ash gen custom-expression \
                      expressions::LevenshteinDistance --args string,string"
    )]
    CustomExpression {
        /// The path of the expression, such as `expressions::LevenshteinDistance`
        path: String,
        /// The types of the arguments, separated by commas
        #[arg(long, value_delimiter = ',')]
        args: Vec<String>,
        /// How the expression is called. Defaults to the last part of the path
        #[arg(long)]
        name: Option<String>,
        #[command(flatten)]
        changes: Changes,
    },
    /// Copy the error messages of Ash into the package, to translate them
    #[command(disable_help_flag = true)]
    Gettext(Forwarded),
}

#[derive(Debug, Subcommand)]
enum Setting {
    /// Find all domains, and add the ones that are missing to the settings
    Domains {
        #[command(flatten)]
        changes: Changes,
    },
}
#[derive(Debug, Subcommand)]
enum Gettext {
    /// Write the messages in the source files to a .pot file
    ///
    /// Finds `error_message("..")`, and the `message` options of definitions.
    Extract {
        /// The file to write. Defaults to gettext/<DOMAIN>.pot
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// The gettext domain. Defaults to the name of the package
        #[arg(short, long)]
        domain: Option<String>,
    },
}

/// The arguments of a task, which are handed on.
#[derive(Clone, Debug, Default, clap::Args)]
struct Forwarded {
    #[command(flatten)]
    build: BuildOptions,
    /// The arguments of the task. `--help` in front of them shows what there is
    #[arg(trailing_var_arg = true, allow_hyphen_values = true, value_name = "ARGUMENTS")]
    args: Vec<String>,
}
#[derive(Debug, Subcommand)]
enum ApplicationTask {
    /// Check the definitions of all domains and resources
    #[command(disable_help_flag = true)]
    Verify(Forwarded),
    /// Check what has to be right before the application goes into production
    #[command(disable_help_flag = true)]
    Doctor(Forwarded),
    /// Run the code generators of all extensions
    #[command(disable_help_flag = true)]
    Codegen(Forwarded),
    /// Set up all extensions, for example their databases
    #[command(disable_help_flag = true)]
    Setup(Forwarded),
    /// Run the migrations of all extensions
    #[command(disable_help_flag = true)]
    Migrate(Forwarded),
    /// Roll back the migrations of all extensions
    #[command(disable_help_flag = true)]
    Rollback(Forwarded),
    /// Remove what `setup` created
    #[command(disable_help_flag = true, alias = "tear_down")]
    TearDown(Forwarded),
    /// Run `tear-down`, and then `setup`
    #[command(disable_help_flag = true)]
    Reset(Forwarded),
    /// Print what emits signals, and what listens to them
    #[command(disable_help_flag = true)]
    Signals(Forwarded),
    /// Print the public interface of the application as JSON, with `manifest dump`
    #[command(disable_help_flag = true)]
    Manifest(Forwarded),
    /// Write a Mermaid diagram of the resources of each domain
    #[command(disable_help_flag = true, alias = "generate_resource_diagrams")]
    GenerateResourceDiagrams(Forwarded),
    /// Write a Mermaid flow chart of the policies of resources
    #[command(disable_help_flag = true, alias = "generate_policy_charts")]
    GeneratePolicyCharts(Forwarded),
    /// Write documentation of all domains as Markdown
    #[command(disable_help_flag = true, alias = "generate_livebook")]
    GenerateLivebook(Forwarded),
}
impl ApplicationTask {
    /// The name of the task, and its arguments.
    fn parts(&self) -> (&'static str, &Forwarded) {
        match self {
            ApplicationTask::Verify(args) => ("verify", args),
            ApplicationTask::Doctor(args) => ("doctor", args),
            ApplicationTask::Codegen(args) => ("codegen", args),
            ApplicationTask::Setup(args) => ("setup", args),
            ApplicationTask::Migrate(args) => ("migrate", args),
            ApplicationTask::Rollback(args) => ("rollback", args),
            ApplicationTask::TearDown(args) => ("tear-down", args),
            ApplicationTask::Reset(args) => ("reset", args),
            ApplicationTask::Signals(args) => ("signals", args),
            ApplicationTask::Manifest(args) => ("manifest", args),
            ApplicationTask::GenerateResourceDiagrams(args) => ("generate-resource-diagrams", args),
            ApplicationTask::GeneratePolicyCharts(args) => ("generate-policy-charts", args),
            ApplicationTask::GenerateLivebook(args) => ("generate-livebook", args),
        }
    }
}

/// Runs the command in the arguments of the process.
pub fn main() -> ExitCode {
    let mut args: Vec<_> = std::env::args_os().collect();
    // `cargo ash gen` runs `cargo-ash ash gen`
    if args.get(1).is_some_and(|arg| arg == "ash") {
        args.remove(1);
    }
    let cli = Cli::try_parse_from(args).unwrap_or_else(|error| error.exit());
    run(cli).unwrap_or_else(|error| {
        eprintln!("error: {error}");
        ExitCode::FAILURE
    })
}

/// Runs a task that changes source files, without writing the changes: `gen domain Blog`.
pub fn run_in<'a>(project: &mut Project, args: impl IntoIterator<Item = &'a str>) -> Result<()> {
    let cli = Cli::try_parse_from(["cargo ash"].into_iter().chain(args));
    let cli = cli.map_err(|error| Error::new(error.to_string()))?;
    match cli.task.change(project)? {
        Some(_) => Ok(()),
        None => Err(Error::new("This task does not change source files.")),
    }
}

fn run(cli: Cli) -> Result<ExitCode> {
    let mut manifest_path = cli.manifest_path.clone();
    let application_task = cli.task.forwarded().map(|(name, Forwarded { build, args })| {
        let mut args: Vec<String> =
            name.split(' ').map(str::to_owned).chain(args.clone()).collect();
        manifest_path = take_manifest_path(&mut args).or(manifest_path.take());
        (build, args)
    });
    let mut project = match &manifest_path {
        Some(path) => Project::open(path)?,
        None => {
            let directory = std::env::current_dir();
            let directory =
                directory.map_err(|error| Error::new(format!("Where are we? {error}")))?;
            Project::find(&directory)?
        }
    };
    if let Some((build, args)) = application_task {
        return run_task(&project, build, &args);
    }
    if let Task::Test { strict, features, args } = &cli.task {
        return run_tests(&project, *strict, features.clone(), args);
    }
    if let Some(changes) = cli.task.change(&mut project)? {
        let is_written = finish(&mut project, changes)?;
        if is_written && matches!(&cli.task, Task::Install { options, .. } if options.setup) {
            return run_task(&project, &BuildOptions::default(), &["setup".to_owned()]);
        }
    } else if let Task::Gettext(Gettext::Extract { output, domain }) = cli.task {
        extract_messages(&project, output, domain)?;
    }
    Ok(ExitCode::SUCCESS)
}
/// Finds `--manifest-path` after other arguments of a task that is handed on.
fn take_manifest_path(args: &mut Vec<String>) -> Option<PathBuf> {
    let index = args.iter().position(|arg| arg.split('=').next() == Some("--manifest-path"))?;
    match args[index].split_once('=') {
        Some((_, path)) => {
            let path = path.into();
            args.remove(index);
            Some(path)
        }
        None if index + 1 < args.len() => args.drain(index..index + 2).next_back().map(Into::into),
        None => None,
    }
}

impl Task {
    /// The name and arguments of a task that runs in the application.
    fn forwarded(&self) -> Option<(&'static str, &Forwarded)> {
        match self {
            Task::Application(task) => Some(task.parts()),
            Task::Gen(Generator::Gettext(forwarded)) => Some(("gen gettext", forwarded)),
            _ => None,
        }
    }
    /// Changes the source files of the project. `None` for tasks that do something else.
    fn change(&self, project: &mut Project) -> Result<Option<&Changes>> {
        Ok(Some(match self {
            Task::Install { options, changes } => {
                install(project, options)?;
                changes
            }
            Task::Gen(Generator::Gettext(_)) => return Ok(None),
            Task::Gen(generator) => generator.run(project)?,
            Task::Extend { subject, extensions, role, changes } => {
                let names = subject.split(',').filter(|name| !name.is_empty());
                let subjects = names.map(|name| Name::parse(name, &project.crate_name));
                let subjects = subjects.collect::<Result<Vec<_>>>()?;
                extend(project, &subjects, extensions, *role)?;
                changes
            }
            Task::Set(Setting::Domains { changes }) => {
                if config::set_domains(project)?.is_empty() {
                    project.notice("There are no domains in this package.");
                }
                changes
            }
            Task::Gettext(_) | Task::Test { .. } | Task::Application(_) => return Ok(None),
        }))
    }
}
impl Generator {
    fn run(&self, project: &mut Project) -> Result<&Changes> {
        Ok(match self {
            Generator::Domain { name, ignore_if_exists, changes } => {
                generate::domain(project, name, *ignore_if_exists)?;
                changes
            }
            Generator::Resource { name, options, changes } => {
                generate::resource(project, name, options)?;
                changes
            }
            Generator::BaseResource { name, changes } => {
                generate::base_resource(project, name)?;
                changes
            }
            Generator::Enum { name, values, short_name, ignore_if_exists, changes } => {
                let short_name = short_name.as_deref();
                generate::enumeration(project, name, values, short_name, *ignore_if_exists)?;
                changes
            }
            Generator::Schedule { resource, action, options, changes } => {
                sections::schedule(project, resource, action, options)?;
                changes
            }
            Generator::Cache { resource, action, options, changes } => {
                sections::cache(project, resource, action, options)?;
                changes
            }
            Generator::Limit { resource, action, options, changes } => {
                sections::limit(project, resource, action, options)?;
                changes
            }
            Generator::Lock { resource, action, options, changes } => {
                sections::lock(project, resource, action, options)?;
                changes
            }
            Generator::States { resource, options, changes } => {
                sections::states(project, resource, options)?;
                changes
            }
            Generator::Change { name, changes } => {
                generate::change(project, name)?;
                changes
            }
            Generator::Preparation { name, changes } => {
                generate::preparation(project, name)?;
                changes
            }
            Generator::Validation { name, changes } => {
                generate::validation(project, name)?;
                changes
            }
            Generator::CustomExpression { path, args, name, changes } => {
                generate::custom_expression(project, path, name.as_deref(), args)?;
                changes
            }
            Generator::Gettext(_) => unreachable!("it runs in the application"),
        })
    }
}

/// Shows the changes, and writes them when that is wanted. Returns whether they were written.
fn finish(project: &mut Project, options: &Changes) -> Result<bool> {
    project.format()?;
    let is_interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let asks = is_interactive && !options.yes && !options.dry_run;
    let mut out = std::io::stdout().lock();
    for file in project.broken_files() {
        eprintln!("warning: {file}");
    }
    let mut lines = vec![];
    for change in project.files.changes()? {
        let verb = if change.is_new() { "Create" } else { "Update" };
        let path = change.path.display();
        if asks || options.dry_run {
            _ = writeln!(out, "{verb} {path}\n\n{}", colored(&change.diff()));
        } else {
            lines.push(format!("{verb}d {path}"));
        }
    }
    let is_unchanged = project.files.changes()?.is_empty();
    let notices = std::mem::take(&mut project.notices);
    if is_unchanged {
        _ = writeln!(out, "Nothing to change.");
    }
    let mut is_wanted = !options.dry_run;
    if asks && !is_unchanged {
        _ = write!(out, "Write these changes? [Y/n] ");
        _ = out.flush();
        let mut answer = String::new();
        let read = std::io::stdin().read_line(&mut answer).unwrap_or(0);
        is_wanted = read > 0 && ["", "y", "yes"].contains(&answer.trim().to_lowercase().as_str());
    }
    if is_wanted {
        project.files.apply()?;
        for line in lines {
            _ = writeln!(out, "{line}");
        }
    }
    for notice in notices {
        _ = writeln!(out, "\n{notice}");
    }
    Ok(is_wanted)
}
/// Colors the lines of a diff in terminals.
fn colored(diff: &str) -> String {
    if !std::io::stdout().is_terminal() || std::env::var_os("NO_COLOR").is_some() {
        return diff.to_owned();
    }
    let line = |line: &str| match line.chars().next() {
        Some('+') => format!("\x1b[32m{line}\x1b[0m\n"),
        Some('-') => format!("\x1b[31m{line}\x1b[0m\n"),
        _ => format!("{line}\n"),
    };
    diff.lines().map(line).collect()
}

fn extract_messages(
    project: &Project,
    output: Option<PathBuf>,
    domain: Option<String>,
) -> Result<()> {
    let domain = domain.unwrap_or_else(|| project.crate_name.clone());
    let root = project.root.clone().unwrap_or_default();
    let (messages, skipped) = gettext::extract(&root, Path::new("src"))?;
    for file in skipped {
        eprintln!("warning: could not read {}, so it was skipped", file.display());
    }
    let output = output.unwrap_or_else(|| root.join("gettext").join(format!("{domain}.pot")));
    let directory = output.parent().unwrap_or(Path::new(""));
    std::fs::create_dir_all(directory)
        .and_then(|()| std::fs::write(&output, gettext::template(&messages, &domain)))
        .map_err(|error| Error::new(format!("Could not write {}: {error}", output.display())))?;
    let count = match messages.len() {
        1 => "1 message".to_owned(),
        count => format!("{count} messages"),
    };
    println!("Wrote {} with {count}", output.strip_prefix(&root).unwrap_or(&output).display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_is_consistent() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }
    #[test]
    fn every_task_of_the_application_has_a_command() {
        use clap::CommandFactory;
        let mut commands = Cli::command();
        for task in ash::tasks::TASKS {
            let mut words = task.name.split(' ');
            let cli = Cli::try_parse_from(["ash"].into_iter().chain(words.clone())).unwrap();
            let (name, forwarded) = cli.task.forwarded().expect(task.name);
            assert_eq!([name, &forwarded.args.join(" ")].join(" ").trim(), task.name);
            let command = commands.find_subcommand_mut(words.next().unwrap()).unwrap();
            if words.next().is_none() {
                assert_eq!(command.get_about().unwrap().to_string(), task.summary);
            }
        }
    }
    #[test]
    fn the_manifest_path_can_be_anywhere() {
        let take = |args: &str| {
            let mut args: Vec<String> = args.split(' ').map(str::to_owned).collect();
            let path = take_manifest_path(&mut args);
            (path.map(|path| path.display().to_string()), args.join(" "))
        };
        let path = Some("a/Cargo.toml".to_owned());
        assert_eq!(
            take("--all --manifest-path a/Cargo.toml -x"),
            (path.clone(), "--all -x".into())
        );
        assert_eq!(take("--all --manifest-path=a/Cargo.toml"), (path, "--all".into()));
        assert_eq!(take("--all --manifest-path"), (None, "--all --manifest-path".into()));
    }
    #[test]
    fn arguments_of_the_application_are_handed_on() {
        let args = |args: &str| {
            let cli = Cli::try_parse_from(args.split(' ')).unwrap();
            let (name, forwarded) = cli.task.forwarded().unwrap();
            (name, forwarded.build.release, forwarded.args.join(" "))
        };
        assert_eq!(args("ash codegen --help"), ("codegen", false, "--help".into()));
        assert_eq!(
            args("ash codegen --release add_title --dev"),
            ("codegen", true, "add_title --dev".into())
        );
        assert_eq!(args("ash gen gettext -d errors"), ("gen gettext", false, "-d errors".into()));
        assert_eq!(args("ash tear_down"), ("tear-down", false, "".into()));
    }
}
