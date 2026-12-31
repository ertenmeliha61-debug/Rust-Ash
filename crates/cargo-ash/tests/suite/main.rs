//! Tests of the generators, on projects in memory.

mod codemods;
mod doctor;
mod extend;
mod features;
mod install;
mod others;
mod resource;

use cargo_ash::Project;
use cargo_ash::cli::run_in;

/// A new project, like the one of `cargo new --lib`.
pub fn project() -> Project {
    project_with(&[])
}
pub fn project_with(files: &[(&str, &str)]) -> Project {
    let manifest = ("Cargo.toml", "[package]\nname = \"my-app\"\n\n[dependencies]\n");
    let library = ("src/lib.rs", "");
    Project::in_memory([manifest, library].into_iter().chain(files.iter().copied())).unwrap()
}
/// Runs `cargo ash <args>` in the project.
pub fn run(project: &mut Project, args: &str) {
    try_run(project, args).unwrap();
}
pub fn try_run(project: &mut Project, args: &str) -> cargo_ash::Result<()> {
    run_in(project, args.split_whitespace())
}
#[track_caller]
pub fn assert_file(project: &Project, path: &str, expected: &str) {
    let text = project.read(path).unwrap();
    assert_eq!(text, expected, "{path} is:\n{text}");
}
#[track_caller]
pub fn assert_error(project: &mut Project, args: &str, expected: &str) {
    let error = try_run(project, args).expect_err("it fails").to_string();
    assert!(error.contains(expected), "{error}");
    assert!(project.files.changes().unwrap().is_empty(), "nothing changes when there is an error");
}
