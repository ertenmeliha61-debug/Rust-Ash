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
    if !has_binary(project)? {
        return Err(Error::new(
            "This package has no `ash` binary. Create it with `cargo ash install`.",
        ));
    }
    let binary = match build(project, options)? {
        Ok(binary) => binary,
        Err(code) => return Ok(code),
    };
    let status = Command::new(&binary).args(args).status();
    let failed = |error| Error::new(format!("Could not run {}: {error}", binary.display()));
    Ok(exit_code(status.map_err(failed)?))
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
    let cargo = std::env::var_os("CARGO").unwrap_or("cargo".into());
    let mut command = Command::new(cargo);
    command.args(["build", "--quiet", "--bin", "ash"]);
    command.args(["--message-format", "json-render-diagnostics"]);
    if let Some(root) = &project.root {
        command.arg("--manifest-path").arg(root.join("Cargo.toml"));
    }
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
