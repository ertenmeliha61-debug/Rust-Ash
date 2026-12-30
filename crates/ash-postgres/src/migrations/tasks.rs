//! What `cargo ash codegen`, `migrate` and so on do.

use super::codegen::{Changes, Codegen, SEVERAL_REPOS};
use super::migrator::{Migrator, Rollback};
use super::{definition, files};
use crate::Postgres;
use ash::error::Result;
use ash::resource::Extension;
use ash::{AshError, Atom, Domain, ErrorKind, Value};
use indexmap::IndexSet;
use std::io::Write as _;
use std::path::PathBuf;

const DIRECTORY: &str = "migrations";

/// The part that this data layer takes in the tasks of a project.
pub(crate) struct Tasks;
impl Extension for Tasks {
    fn name(&self) -> Atom {
        Atom::new("AshPostgres.DataLayer")
    }
    fn codegen(&self, args: &[String]) -> Result<()> {
        codegen(&ash::info::domains(), &Args::parse(args)?)
    }
    /// The database itself has to exist, because the application connects to it first.
    fn setup(&self, args: &[String]) -> Result<()> {
        migrate(&ash::info::domains(), &Args::parse(args)?)
    }
    fn migrate(&self, args: &[String]) -> Result<()> {
        migrate(&ash::info::domains(), &Args::parse(args)?)
    }
    fn rollback(&self, args: &[String]) -> Result<()> {
        rollback(&ash::info::domains(), &Args::parse(args)?)
    }
    fn tear_down(&self, args: &[String]) -> Result<()> {
        tear_down(&ash::info::domains(), &Args::parse(args)?)
    }
}

/// The macros for printing panic when nobody reads the output, as in `cargo ash migrate | head`.
fn say(text: &str) {
    _ = writeln!(std::io::stdout(), "{text}");
}

const VALUES: [&str; 9] =
    ["name", "domains", "repo", "migrations", "rename", "rename-table", "step", "to", "database"];
const FLAGS: [&str; 6] = ["dry-run", "check", "dev", "empty", "no-renames", "status"];

/// The arguments of a task.
#[derive(Debug, Default)]
struct Args(Vec<(&'static str, String)>);
impl Args {
    fn parse(args: &[String]) -> Result<Self> {
        let mut parsed = vec![];
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (arg.as_str(), None),
            };
            let name = name.strip_prefix("--").map(|name| name.replace('_', "-"));
            let find = |known: &[&'static str]| {
                known.iter().find(|known| Some(**known) == name.as_deref()).copied()
            };
            if let Some(flag) = find(&FLAGS).filter(|_| inline.is_none()) {
                parsed.push((flag, String::new()));
            } else if let Some(option) = find(&VALUES) {
                let value = inline.or_else(|| args.next().cloned()).ok_or_else(|| {
                    AshError::framework(format!("the option --{option} needs a value"))
                })?;
                parsed.push((option, value));
            } else {
                // Other extensions get the same arguments.
                say(&format!("Note: the PostgreSQL data layer does not know the argument `{arg}`"));
            }
        }
        Ok(Args(parsed))
    }
    fn all(&self, name: &str) -> impl Iterator<Item = &String> {
        self.0.iter().filter(move |(given, _)| *given == name).map(|(_, value)| value)
    }
    fn get(&self, name: &str) -> Option<&String> {
        self.all(name).last()
    }
    fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }
    fn number<T: std::str::FromStr>(&self, name: &str) -> Result<Option<T>> {
        let invalid = |value: &String| {
            AshError::framework(format!("--{name} needs a number, and not {value:?}"))
        };
        self.get(name).map(|value| value.parse().map_err(|_| invalid(value))).transpose()
    }
    fn directory(&self) -> PathBuf {
        self.get("migrations").map_or(DIRECTORY, String::as_str).into()
    }
    /// The database in `--repo`, or all that have migrations.
    fn repos(&self, domains: &[Domain]) -> Result<Vec<Atom>> {
        let resources = definition::resources(domains);
        let all: IndexSet<Atom> =
            resources.iter().map(|resource| Postgres::repo(*resource)).collect();
        if let Some(only) = self.get("repo") {
            let known = all.iter().find(|repo| repo.as_str() == only).copied();
            let unknown = || {
                let all: Vec<&str> = all.iter().map(Atom::as_str).collect();
                AshError::framework(format!(
                    "no resource uses the repo `{only}`. There are: {}",
                    all.join(", ")
                ))
            };
            return Ok(vec![known.ok_or_else(unknown)?]);
        }
        // One whose tables all belong to somebody else has none.
        let is_migrated = |repo: &Atom| {
            files::directory(&self.directory(), *repo).exists()
                || resources.iter().any(|resource| {
                    Postgres::repo(*resource) == *repo && definition::is_migrated(*resource)
                })
        };
        Ok(all.into_iter().filter(is_migrated).collect())
    }
    /// For what loses data, only one database at a time.
    fn single_repo(&self, domains: &[Domain]) -> Result<Atom> {
        match self.repos(domains)?[..] {
            [repo] => Ok(repo),
            [] => Err(AshError::framework("there is no database with migrations")),
            _ => Err(AshError::framework(SEVERAL_REPOS)),
        }
    }
    fn migrator(&self, repo: Atom) -> Migrator {
        Migrator::new(self.directory()).repo(repo).on_progress(say)
    }
}

fn codegen(domains: &[Domain], args: &Args) -> Result<()> {
    let mut codegen = Codegen::new(args.directory());
    if let Some(repo) = args.get("repo") {
        args.repos(domains)?;
        codegen = codegen.repo(repo.as_str());
    }
    codegen = args.all("rename").fold(codegen, |codegen, given| codegen.rename(given));
    codegen = args.all("rename-table").fold(codegen, |codegen, given| codegen.rename_table(given));
    if args.has("no-renames") {
        codegen = codegen.no_renames();
    }
    if let Some(name) = args.get("name") {
        codegen = codegen.name(name);
    }
    if args.has("check") {
        return check(&Codegen::new(args.directory()).name("changes").no_renames(), domains, args);
    }
    if args.has("dev") {
        codegen = codegen.dev();
    }
    let is_dry_run = args.has("dry-run");
    if is_dry_run && !args.has("name") {
        codegen = codegen.name("changes");
    }
    let changes = match args.has("empty") {
        true => codegen.generate_empty(domains)?,
        false => codegen.generate(domains)?,
    };
    if changes.is_empty() {
        say("The migrations are up to date.");
    }
    if is_dry_run {
        for (path, text) in changes.files() {
            say(&format!("Would write {}:\n\n{text}", path.display()));
        }
        changes.removed().iter().for_each(|path| say(&format!("Would remove {}", path.display())));
    } else {
        changes.write()?;
        changes.files().for_each(|(path, _)| say(&format!("Wrote {}", path.display())));
        changes.removed().iter().for_each(|path| say(&format!("Removed {}", path.display())));
    }
    report(&changes);
    Ok(())
}
fn report(changes: &Changes) {
    changes.notes().iter().for_each(|note| say(note));
    if !changes.warnings().is_empty() {
        say("\nThis migration loses or converts data. Check it before it runs:\n");
        changes.warnings().iter().for_each(|warning| say(&format!("  * It {warning}")));
    }
}
/// Fails when something has to be written. What was renamed does not matter for that.
fn check(codegen: &Codegen, domains: &[Domain], args: &Args) -> Result<()> {
    let codegen = match args.get("repo") {
        Some(repo) => codegen.clone().repo(repo.as_str()),
        None => codegen.clone(),
    };
    let changes = codegen.generate(domains)?;
    changes.notes().iter().for_each(|note| say(note));
    if changes.is_empty() {
        return Ok(());
    }
    let written = changes.files().map(|(path, text)| (path.display().to_string(), text.to_owned()));
    let removed = changes.removed().iter().map(|path| (path.display().to_string(), String::new()));
    let diff: ash::Map =
        written.chain(removed).map(|(path, text)| (Value::from(path), Value::from(text))).collect();
    Err(AshError::new(ErrorKind::PendingCodegen).with("diff", Value::map(diff)))
}

fn migrate(domains: &[Domain], args: &Args) -> Result<()> {
    for repo in args.repos(domains)? {
        let migrator = args.migrator(repo);
        if args.has("status") {
            say(&format!("Migrations of the repo {repo}:\n"));
            migrator.status()?.iter().for_each(|status| say(&format!("  {status}")));
        } else if migrator.run()?.is_empty() {
            say(&format!("The database of the repo {repo} is up to date."));
        }
    }
    Ok(())
}
fn rollback(domains: &[Domain], args: &Args) -> Result<()> {
    let rollback = match (args.number("step")?, args.number("to")?) {
        (Some(_), Some(_)) => return Err(AshError::framework("give either --step or --to")),
        (_, Some(version)) => Rollback::To(version),
        (steps, None) => Rollback::Steps(steps.unwrap_or(1)),
    };
    if args.migrator(args.single_repo(domains)?).rollback(rollback)?.is_empty() {
        say("There is nothing to undo.");
    }
    Ok(())
}
fn tear_down(domains: &[Domain], args: &Args) -> Result<()> {
    let migrator = args.migrator(args.single_repo(domains)?);
    // Without a name, the error says which one it is.
    let database = args.get("database").map_or("", String::as_str);
    if migrator.tear_down(database)?.is_empty() {
        say("There is nothing to remove.");
    }
    Ok(())
}
