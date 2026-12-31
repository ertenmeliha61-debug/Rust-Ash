//! Where to find the crates of Ash. They are not on crates.io, where the crate `ash` is something else.

use crate::{Error, Project, Result};
use std::path::{Path, PathBuf};
use toml_edit::{Array, InlineTable, Item, Table, Value, value};

/// Where `ash` comes from, as given for `install`.
pub fn ash(project: &Project, git: Option<&str>, path: Option<&Path>) -> Result<InlineTable> {
    if let Some(url) = git {
        return Ok(one("git", url));
    }
    if let Some(path) = path {
        if !is_ash(path) {
            return Err(Error::new(format!("{} is not the `ash` crate.", path.display())));
        }
        return Ok(one("path", absolute(path)));
    }
    if workspace_has(project, "ash") {
        return Ok(one("workspace", true));
    }
    if !is_ash(&checkout().join("ash")) {
        return Err(Error::new(
            "Say where to find Ash, with `--path <DIRECTORY>` or `--git <URL>`.",
        ));
    }
    Ok(one("path", absolute(&checkout().join("ash"))))
}
/// Adds another crate of Ash to the dependencies, unless it is there. It comes from the same place as
/// `ash`.
pub fn add_crate(project: &mut Project, name: &str) -> Result<()> {
    let ash = dependency(project, "ash")?;
    let ash = ash.as_ref().and_then(|ash| ash.as_table_like());
    let option = |name: &str| ash.and_then(|ash| ash.get(name));
    let next_to_ash = option("path").and_then(|path| path.as_str()).and_then(|path| {
        // As it is written, also when it is relative
        Some(Path::new(path).parent()?.join(name).display().to_string())
    });
    let mut found = if option("git").is_some() {
        let mut found = InlineTable::new();
        for key in ["git", "branch", "tag", "rev"] {
            if let Some(value) = option(key).and_then(|value| value.as_value()) {
                found.insert(key, value.clone());
            }
        }
        found.fmt();
        found
    } else if let Some(path) = next_to_ash {
        one("path", path)
    } else if workspace_has(project, name) {
        one("workspace", true)
    } else {
        one("path", absolute(&checkout().join(name)))
    };
    // The queue belongs into the same database
    if name == "ash-jobs" && dependency(project, "ash-postgres")?.is_some() {
        found.insert("features", Value::Array(Array::from_iter(["postgres"])));
    }
    add(project, name, found)
}
/// Adds a crate from crates.io, unless it is there.
pub fn add_published(
    project: &mut Project,
    name: &str,
    version: &str,
    features: &[&str],
) -> Result<()> {
    if features.is_empty() {
        return add(project, name, version);
    }
    let mut wanted = one("version", version);
    wanted.insert("features", Value::Array(Array::from_iter(features.iter().copied())));
    add(project, name, wanted)
}
fn add(project: &mut Project, name: &str, wanted: impl Into<Value>) -> Result<()> {
    if dependency(project, name)?.is_some() {
        return Ok(());
    }
    let mut manifest = project.manifest()?;
    let dependencies = manifest.entry("dependencies").or_insert(Item::Table(Table::new()));
    dependencies[name] = value(wanted);
    project.files.write("Cargo.toml", manifest.to_string());
    Ok(())
}
pub fn dependency(project: &Project, name: &str) -> Result<Option<Item>> {
    let manifest = project.manifest()?;
    Ok(manifest.get("dependencies").and_then(|all| all.get(name)).cloned())
}

fn one(key: &str, value: impl Into<Value>) -> InlineTable {
    InlineTable::from_iter([(key, value.into())])
}
/// The crates that this command was built with.
fn checkout() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}
fn is_ash(path: &Path) -> bool {
    let manifest = std::fs::read_to_string(path.join("Cargo.toml")).unwrap_or_default();
    manifest.contains("name = \"ash\"") && manifest.contains("ash-macros")
}
fn absolute(path: &Path) -> String {
    path.canonicalize().unwrap_or(path.to_path_buf()).display().to_string()
}
/// Whether the workspace of the package has a crate in its dependencies.
fn workspace_has(project: &Project, name: &str) -> bool {
    let Some(root) = project.root.as_ref().and_then(|root| root.canonicalize().ok()) else {
        return false;
    };
    let mut manifests = root
        .ancestors()
        .filter_map(|dir| std::fs::read_to_string(dir.join("Cargo.toml")).ok())
        .filter_map(|text| text.parse::<toml_edit::DocumentMut>().ok());
    let workspace = manifests.find_map(|manifest| manifest.get("workspace").cloned());
    let dependencies = workspace.as_ref().and_then(|w| w.get("dependencies"));
    dependencies.is_some_and(|dependencies| dependencies.get(name).is_some())
}
