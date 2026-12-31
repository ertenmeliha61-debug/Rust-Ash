//! Runs tasks that need the definitions of the application, in its `ash` binary.

use crate::{Error, Project, Result};
use std::path::PathBuf;
use std::process::{Command, ExitCode, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

/// How to build the binary.
#[derive(Clone, Debug, Default, clap::Args)]
pub struct BuildOptions {
    /// Build the `ash` binary of the package in release mode
    #[arg(long, help_heading = "Build options")]
    pub release: bool,
    /// Features of the package to activate for its `ash` binary
    #[arg(long, value_name = "FEATURES", help_heading = "Build options")]
    pub features: Option<String>,
}

/// Builds the `ash` binary, runs it with the arguments, and returns its exit code.
pub fn run_task(project: &Project, options: &BuildOptions, args: &[String]) -> Result<ExitCode> {
    run_with(project, options, args, |_| {})
}
fn check_binary(project: &Project) -> Result<()> {
    if has_binary(project)? {
        return Ok(());
    }
    Err(Error::new("This package has no `ash` binary. Create it with `cargo ash install`."))
}
fn run_with(
    project: &Project,
    options: &BuildOptions,
    args: &[String],
    prepare: impl FnOnce(&mut Command),
) -> Result<ExitCode> {
    check_binary(project)?;
    let binary = match build(project, options)? {
        Ok(binary) => binary,
        Err(code) => return Ok(code),
    };
    let mut command = Command::new(&binary);
    command.args(args);
    prepare(&mut command);
    let failed = |error| Error::new(format!("Could not run {}: {error}", binary.display()));
    Ok(exit_code(command.status().map_err(failed)?))
}

/// `ash::writes::FOLDER`
const RECORD_WRITES: &str = "ASH_RECORD_WRITES";
/// A folder that is gone when nobody needs it any more, so that nothing old is ever compared.
struct Folder(PathBuf);
impl Folder {
    fn new() -> Result<Folder> {
        let path = std::env::temp_dir().join(format!("cargo-ash-test-{}", std::process::id()));
        // A process that was ended may have left one with the same number.
        _ = std::fs::remove_dir_all(&path);
        let failed = |error| Error::new(format!("Could not create {}: {error}", path.display()));
        std::fs::create_dir_all(&path).map_err(failed)?;
        Ok(Folder(path))
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}
/// Runs `cargo test` with the arguments while everything that actions write is recorded, and then the check that
/// compares it with what Ash Studio shows. Returns the exit code of the tests when they fail.
pub fn run_tests(
    project: &Project,
    strict: bool,
    features: Option<String>,
    args: &[String],
) -> Result<ExitCode> {
    check_binary(project)?;
    let folder = Folder::new()?;
    let mut tests = cargo("test", project);
    let status = tests.args(args).env(RECORD_WRITES, &folder.0).status();
    let status = status.map_err(|error| Error::new(format!("Could not run cargo: {error}")))?;
    if !status.success() {
        eprintln!("The tests have failed, so what they wrote was not compared with Ash Studio.");
        return Ok(exit_code(status));
    }
    let mut check = vec!["doctor", "--check", "logic"];
    check.extend(strict.then_some("--strict"));
    let check: Vec<String> = check.into_iter().map(str::to_owned).collect();
    let options = BuildOptions { release: false, features };
    run_with(project, &options, &check, |command| _ = command.env(RECORD_WRITES, &folder.0))
}
/// A command of cargo for the package.
fn cargo(command: &str, project: &Project) -> Command {
    let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or("cargo".into()));
    cargo.arg(command);
    if let Some(root) = &project.root {
        cargo.arg("--manifest-path").arg(root.join("Cargo.toml"));
    }
    cargo
}
fn exit_code(status: ExitStatus) -> ExitCode {
    let code = status.code().and_then(|code| u8::try_from(code).ok());
    ExitCode::from(code.unwrap_or(1))
}
/// Returns the path of the binary, or the exit code of cargo when there are errors.
fn build(
    project: &Project,
    options: &BuildOptions,
) -> Result<std::result::Result<PathBuf, ExitCode>> {
    let mut command = cargo("build", project);
    command.args(["--quiet", "--bin", "ash"]);
    command.args(["--message-format", "json-render-diagnostics"]);
    if options.release {
        command.arg("--release");
    }
    if let Some(features) = &options.features {
        command.args(["--features", features]);
    }
    let failed = |error| Error::new(format!("Could not run cargo: {error}"));
    let child = command.stdout(Stdio::piped()).spawn().map_err(failed)?;

    // Only says something when there is something to wait for
    let (done, is_done) = mpsc::channel::<()>();
    let package = project.package.clone();
    let timer = std::thread::spawn(move || {
        if is_done.recv_timeout(Duration::from_secs(1)) == Err(RecvTimeoutError::Timeout) {
            eprintln!("Building the `ash` binary of {package} ...");
        }
    });
    let output = child.wait_with_output().map_err(failed)?;
    drop(done);
    _ = timer.join();
    if !output.status.success() {
        return Ok(Err(exit_code(output.status)));
    }
    let messages = String::from_utf8_lossy(&output.stdout);
    let mut messages = messages.lines().filter_map(|line| serde_json::from_str(line).ok());
    let binary = messages.find_map(|message: serde_json::Value| {
        let is_binary = message["target"]["name"] == "ash" && message["executable"].is_string();
        is_binary.then(|| message["executable"].as_str().map(PathBuf::from))?
    });
    binary.map(Ok).ok_or_else(|| Error::new("Cargo did not build the `ash` binary."))
}
fn has_binary(project: &Project) -> Result<bool> {
    let manifest = project.manifest()?;
    let binaries = manifest.get("bin").and_then(|bin| bin.as_array_of_tables());
    let mut names = binaries.into_iter().flatten().filter_map(|binary| binary.get("name"));
    Ok(project.files.exists("src/bin/ash.rs")
        || project.files.exists("src/bin/ash/main.rs")
        || names.any(|name| name.as_str() == Some("ash")))
}
