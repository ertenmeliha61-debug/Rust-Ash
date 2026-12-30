//! Changes of files, collected to be shown and written at the end.

use crate::text::diff;
use crate::{Error, Result};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The files of a project, with the changes that were not written yet. Paths are relative to the
/// directory of the project.
#[derive(Debug, Default)]
pub struct Files {
    /// `None` for projects that only exist in memory.
    root: Option<PathBuf>,
    original: BTreeMap<PathBuf, String>,
    changed: BTreeMap<PathBuf, String>,
}
/// A file that is created or updated.
#[derive(Debug)]
pub struct Change<'a> {
    pub path: &'a Path,
    pub before: Option<String>,
    pub after: &'a str,
}
impl Change<'_> {
    pub fn is_new(&self) -> bool {
        self.before.is_none()
    }
    /// The new file, or what changed in it.
    pub fn diff(&self) -> String {
        match &self.before {
            None => diff("", self.after),
            Some(before) => diff(before, self.after),
        }
    }
}

impl Files {
    pub fn on_disk(root: PathBuf) -> Self {
        Files { root: Some(root), ..Files::default() }
    }
    pub fn in_memory<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let original = files.into_iter().map(|(path, text)| (path.into(), text.to_owned()));
        Files { original: original.collect(), ..Files::default() }
    }
    pub fn read(&self, path: impl AsRef<Path>) -> Result<Option<String>> {
        match self.changed.get(path.as_ref()) {
            Some(text) => Ok(Some(text.clone())),
            None => self.read_original(path.as_ref()),
        }
    }
    fn read_original(&self, path: &Path) -> Result<Option<String>> {
        let Some(root) = &self.root else { return Ok(self.original.get(path).cloned()) };
        match std::fs::read_to_string(root.join(path)) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(Error::new(format!("Could not read {}: {error}", path.display()))),
        }
    }
    pub fn exists(&self, path: impl AsRef<Path>) -> bool {
        let path = path.as_ref();
        self.changed.contains_key(path)
            || match &self.root {
                Some(root) => root.join(path).is_file(),
                None => self.original.contains_key(path),
            }
    }
    pub fn write(&mut self, path: impl Into<PathBuf>, text: impl Into<String>) {
        self.changed.insert(path.into(), text.into());
    }
    /// The files whose content is different now.
    pub fn changes(&self) -> Result<Vec<Change<'_>>> {
        let mut changes = vec![];
        for (path, after) in &self.changed {
            let before = self.read_original(path)?;
            if before.as_ref() != Some(after) {
                changes.push(Change { path, before, after });
            }
        }
        Ok(changes)
    }
    /// Formats the changed source files, unless they were not formatted before. Does nothing when
    /// there is no rustfmt.
    pub fn format(&mut self, edition: &str) -> Result<()> {
        let mut formatted = vec![];
        for change in self.changes()? {
            let is_source = change.path.extension().is_some_and(|extension| extension == "rs");
            let was_formatted = change
                .before
                .as_ref()
                .is_none_or(|text| self.rustfmt(text, edition).as_ref() == Some(text));
            if is_source
                && was_formatted
                && let Some(text) = self.rustfmt(change.after, edition)
            {
                formatted.push((change.path.to_path_buf(), text));
            }
        }
        self.changed.extend(formatted);
        Ok(())
    }
    /// Formats a text with the settings of the project.
    fn rustfmt(&self, text: &str, edition: &str) -> Option<String> {
        let mut command = Command::new("rustfmt");
        command.args(["--quiet", "--edition", edition]);
        if let Some(root) = &self.root {
            command.current_dir(root);
        }
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = command.spawn().ok()?;
        child.stdin.take()?.write_all(text.as_bytes()).ok()?;
        let output = child.wait_with_output().ok()?;
        output.status.success().then(|| String::from_utf8(output.stdout).ok())?
    }
    /// Writes all changes.
    pub fn apply(&mut self) -> Result<()> {
        let Some(root) = &self.root else {
            self.original.append(&mut self.changed);
            return Ok(());
        };
        for change in self.changes()? {
            let path = root.join(change.path);
            let directory = path.parent().unwrap_or(root);
            std::fs::create_dir_all(directory)
                .and_then(|()| std::fs::write(&path, change.after))
                .map_err(|error| {
                Error::new(format!("Could not write {}: {error}", change.path.display()))
            })?;
        }
        self.changed.clear();
        Ok(())
    }
}
