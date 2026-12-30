//! Tasks that call the hooks of all extensions in use.

use super::Tasks;
use crate::domain::info::unique_extensions;
use crate::resource::Extension;
use crate::tracer::panic_message;
use crate::{AshError, ErrorKind, Result};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// The tasks that extensions can take part in, with methods of [`Extension`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtensionTask {
    Codegen,
    Setup,
    Migrate,
    Rollback,
    TearDown,
}
impl ExtensionTask {
    /// As in "Running migration for ..".
    fn description(self) -> &'static str {
        match self {
            ExtensionTask::Codegen => "codegen",
            ExtensionTask::Setup => "setup",
            ExtensionTask::Migrate => "migration",
            ExtensionTask::Rollback => "rollback",
            ExtensionTask::TearDown => "tear_down",
        }
    }
    fn run(self, extension: &dyn Extension, args: &[String]) -> Result<()> {
        match self {
            ExtensionTask::Codegen => extension.codegen(args),
            ExtensionTask::Setup => extension.setup(args),
            ExtensionTask::Migrate => extension.migrate(args),
            ExtensionTask::Rollback => extension.rollback(args),
            ExtensionTask::TearDown => extension.tear_down(args),
        }
    }
}

impl Tasks<'_> {
    /// The extensions that take part in a task.
    fn extensions(
        &self,
        task: ExtensionTask,
        args: &[String],
    ) -> Result<Vec<&'static dyn Extension>> {
        let domains = self.selected_domains(args)?;
        let extensions = unique_extensions(domains.iter().flat_map(|d| d.extensions(true)));
        Ok(extensions.into_iter().filter(|extension| extension.has_task(task)).collect())
    }
    fn announce(&mut self, task: ExtensionTask, extension: &dyn Extension) {
        self.say(format!("Running {} for {}...", task.description(), extension.name()));
    }
    /// Runs a task for one extension after the other, until one fails.
    fn run_all(&mut self, task: ExtensionTask, args: &[String]) -> Result<()> {
        for extension in self.extensions(task, args)? {
            self.announce(task, extension);
            task.run(extension, args)?;
        }
        Ok(())
    }
}

/// `codegen [name] ..`
pub(super) fn codegen(tasks: &mut Tasks, args: &[String]) -> Result<()> {
    let (name, rest) = match args.split_first() {
        Some((name, rest)) if !name.starts_with('-') => (Some(name.trim()), rest),
        _ => (None, args),
    };
    let mut args = rest.to_vec();
    if let Some(name) = name
        && !args.iter().any(|arg| arg == "--name" || arg.starts_with("--name="))
    {
        args.extend(["--name".into(), name.into()]);
    }
    tasks.run_all(ExtensionTask::Codegen, &args).map_err(|error| {
        if error.kind() != ErrorKind::PendingCodegen {
            return error;
        }
        AshError::framework(format!("{error}\n\nRun with --dry-run to view pending changes"))
    })
}
/// Sets up everything that can be set up, and then reports all errors.
pub(super) fn setup(tasks: &mut Tasks, args: &[String]) -> Result<()> {
    let mut failures = vec![];
    for extension in tasks.extensions(ExtensionTask::Setup, args)? {
        tasks.announce(ExtensionTask::Setup, extension);
        // A panic of one does not keep the others from being set up either.
        let failure = match catch_unwind(AssertUnwindSafe(|| extension.setup(args))) {
            Ok(Ok(())) => continue,
            Ok(Err(error)) => error.to_string(),
            Err(panic) => panic_message(&*panic),
        };
        failures.push(format!("  • {}: {failure}", extension.name()));
    }
    if failures.is_empty() {
        return Ok(());
    }
    let failures = failures.join("\n");
    Err(AshError::framework(format!("Setup failed with the following errors:\n\n{failures}")))
}
pub(super) fn migrate(tasks: &mut Tasks, args: &[String]) -> Result<()> {
    tasks.run_all(ExtensionTask::Migrate, args)
}
pub(super) fn rollback(tasks: &mut Tasks, args: &[String]) -> Result<()> {
    tasks.run_all(ExtensionTask::Rollback, args)
}
pub(super) fn tear_down(tasks: &mut Tasks, args: &[String]) -> Result<()> {
    tasks.run_all(ExtensionTask::TearDown, args)
}
pub(super) fn reset(tasks: &mut Tasks, args: &[String]) -> Result<()> {
    tear_down(tasks, args)?;
    setup(tasks, args)
}
