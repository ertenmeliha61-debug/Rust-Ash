//! What actions really write, recorded while they run, for example in tests.
//!
//! Ash Studio reads the code of an application and says what every action writes. Nobody who only reads
//! code sees everything: SQL is put together when it runs, and a database has triggers and functions of its
//! own. With a recording, `cargo ash test` compares both.
//!
//! ```
//! use ash::prelude::*;
//! use ash::writes::Recorder;
//! # resource! {
//! #     pub Post, domain: Blog, data_layer: Ets;
//! #     attributes { uuid_primary_key :id }
//! #     actions { defaults [create: :*] }
//! # }
//! # domain! { pub Blog; resources { resource Post } }
//!
//! # fn main() -> ash::Result<()> {
//! let recorder = Recorder::start();
//! ash::create_input(Post, (), ())?;
//! let write = &recorder.recorded().writes[0];
//! assert!(write.actions[0].ends_with("::Post.create"));
//! assert!(write.resource.as_ref().unwrap().ends_with("::Post"));
//! # Ok(())
//! # }
//! ```
//!
//! With the environment variable [`FOLDER`], a debug build records everything without any code, each process into
//! a file of its own. Without a recording, all of this costs next to nothing.

use crate::config::{LogLevel, log};
use crate::{Atom, Resource, process};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};

/// The environment variable with the folder that debug builds record into: `ASH_RECORD_WRITES`. Tests of
/// different packages run in different folders, so it should be an absolute path.
pub const FOLDER: &str = "ASH_RECORD_WRITES";

/// Something that an action has written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Write {
    /// The actions that were running, the outermost first, as in `shop::Order.place`. Empty when somebody else
    /// has written it, such as the preparation of a test.
    pub actions: Vec<String>,
    /// The table, as the data layer calls it.
    pub table: String,
    /// The resource, when its data layer has written records of it. A database that says itself what was written only
    /// knows the table.
    pub resource: Option<String>,
    /// The first statement that did it, without its parameters.
    pub statement: Option<String>,
    /// Whether the statement does not name the table, so that a trigger, a function or a reference of the
    /// database has written it.
    pub by_database: bool,
}
impl Write {
    fn is_same(&self, other: &Write) -> bool {
        let Write { actions, table, resource, by_database, .. } = other;
        self.table == *table
            && self.resource == *resource
            && self.by_database == *by_database
            && self.actions == *actions
    }
}

/// What was recorded. Something that happens again is only there once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recorded {
    /// The actions that ran, also those that have written nothing.
    pub ran: BTreeSet<String>,
    pub writes: Vec<Write>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Line {
    Ran(String),
    Wrote(Write),
}
impl Recorded {
    /// Whether it is new.
    fn add(&mut self, line: &Line) -> bool {
        match line {
            Line::Ran(action) => self.ran.insert(action.clone()),
            Line::Wrote(write) => {
                let is_new = !self.writes.iter().any(|known| known.is_same(write));
                if is_new {
                    self.writes.push(write.clone());
                }
                is_new
            }
        }
    }
    /// Everything that was recorded into a [folder](FOLDER). There is nothing in a folder that does not exist.
    pub fn read(folder: impl AsRef<Path>) -> io::Result<Recorded> {
        let mut recorded = Recorded::default();
        let entries = match fs::read_dir(folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(recorded),
            entries => entries?,
        };
        let mut paths: Vec<PathBuf> =
            entries.map(|entry| Ok(entry?.path())).collect::<io::Result<_>>()?;
        paths.retain(|path| path.extension().is_some_and(|extension| extension == EXTENSION));
        paths.sort();
        for path in paths {
            // A process that was ended can leave half of a line.
            let text = fs::read_to_string(path)?;
            let lines = text.lines().filter_map(|line| serde_json::from_str(line).ok());
            lines.for_each(|line: Line| _ = recorded.add(&line));
        }
        Ok(recorded)
    }
}
const EXTENSION: &str = "jsonl";

/// What this process writes into the folder.
struct Kept {
    file: File,
    known: Recorded,
}
static KEPT: LazyLock<Option<Mutex<Kept>>> = LazyLock::new(|| {
    let folder =
        std::env::var_os(FOLDER).filter(|name| cfg!(debug_assertions) && !name.is_empty())?;
    let open = || {
        fs::create_dir_all(&folder)?;
        let path = Path::new(&folder).join(format!("{}.{EXTENSION}", std::process::id()));
        OpenOptions::new().create(true).append(true).open(path)
    };
    match open() {
        Ok(file) => Some(Mutex::new(Kept { file, known: Recorded::default() })),
        Err(error) => {
            log(LogLevel::Error, &format!("can not record into {}: {error}", folder.display()));
            None
        }
    }
});

type Shared = Arc<Mutex<Recorded>>;
static RECORDERS: RwLock<Vec<Shared>> = RwLock::new(vec![]);
static COUNT: AtomicUsize = AtomicUsize::new(0);

/// Records what all actions of this process write, until it is dropped.
#[derive(Debug)]
#[must_use = "it only records until it is dropped"]
pub struct Recorder(Shared);
impl Recorder {
    pub fn start() -> Recorder {
        let recorded = Shared::default();
        let mut recorders = RECORDERS.write();
        recorders.push(recorded.clone());
        COUNT.store(recorders.len(), Ordering::Release);
        Recorder(recorded)
    }
    /// What was recorded so far.
    pub fn recorded(&self) -> Recorded {
        self.0.lock().clone()
    }
}
impl Drop for Recorder {
    fn drop(&mut self) {
        let mut recorders = RECORDERS.write();
        recorders.retain(|other| !Arc::ptr_eq(other, &self.0));
        COUNT.store(recorders.len(), Ordering::Release);
    }
}
/// Whether anybody records. A data layer can do more work then to find out what was written.
pub fn is_recorded() -> bool {
    COUNT.load(Ordering::Acquire) > 0 || KEPT.is_some()
}
fn add(line: &Line) {
    for recorder in RECORDERS.read().iter() {
        recorder.lock().add(line);
    }
    if let Some(kept) = &*KEPT {
        let Kept { file, known } = &mut *kept.lock();
        if known.add(line)
            && let Ok(mut text) = serde_json::to_string(line)
        {
            // In one piece, so that nobody reads half of it.
            text.push('\n');
            _ = file.write_all(text.as_bytes());
        }
    }
}
/// For data layers of databases: a statement has changed a table. `by_database` when it does not name the table.
/// Call it in the thread of the action, and only when [`is_recorded`].
pub fn wrote_table(table: impl Into<String>, statement: &str, by_database: bool) {
    add(&Line::Wrote(Write {
        actions: running().to_vec(),
        table: table.into(),
        resource: None,
        statement: Some(statement.to_owned()),
        by_database,
    }));
}
/// The table of a resource, as in [`Write::table`]. Not every data layer has names for them, and then it is the name of
/// the resource.
pub fn table_of(resource: Resource) -> String {
    let table = crate::data_layer::source(resource);
    if table.is_empty() { resource.name().to_string() } else { table }
}
pub(crate) fn wrote(resource: Resource) {
    if is_recorded() {
        add(&Line::Wrote(Write {
            actions: running().to_vec(),
            table: table_of(resource),
            resource: Some(resource.name().to_string()),
            statement: None,
            by_database: false,
        }));
    }
}

const RUNNING: &str = "ash.writes.actions";
/// The actions that this thread works for, the outermost first.
fn running() -> Arc<Vec<String>> {
    process::handle(RUNNING).unwrap_or_default()
}
struct Entered(Arc<Vec<String>>);
impl Drop for Entered {
    fn drop(&mut self) {
        process::put_handle(RUNNING, self.0.clone());
    }
}
fn enter(resource: Resource, action: Atom, runs: bool) -> Option<Entered> {
    if !is_recorded() {
        return None;
    }
    let name = format!("{}.{action}", resource.name());
    if runs {
        add(&Line::Ran(name.clone()));
    }
    let before = running();
    // An action can build its own changeset while it runs, and a bulk action runs in several steps.
    if before.last() == Some(&name) {
        return None;
    }
    let mut actions = (*before).clone();
    actions.push(name);
    process::put_handle(RUNNING, Arc::new(actions));
    Some(Entered(before))
}
/// Runs a function as a part of an action.
pub(crate) fn while_running<T>(resource: Resource, action: Atom, f: impl FnOnce() -> T) -> T {
    let _entered = enter(resource, action, true);
    f()
}
/// Builds what an action needs. Its changes, validations and preparations can already do something.
pub(crate) fn while_building<T>(resource: Resource, action: Atom, f: impl FnOnce() -> T) -> T {
    let _entered = enter(resource, action, false);
    f()
}
