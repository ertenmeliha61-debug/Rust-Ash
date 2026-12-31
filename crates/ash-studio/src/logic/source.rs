//! The source code of the application: which files belong together, and what is in them.
//!
//! The studio runs where the application is developed, so the files are there. What is in a file that was
//! changed after the program was built is not shown, because the page has to say what the program does. It is
//! still known what the file defines, so that a call of it is not taken for one of another crate.

use super::index::Index;
use super::names::{Found, Function, Step, Way};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;
use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::{Attribute, Expr, Item, Lit, Meta};

/// More files than this are not looked through.
const MAX_FILES: usize = 5000;

pub(super) struct File {
    /// As `file!()` gives it.
    pub name: String,
    pub path: PathBuf,
    pub text: String,
    pub items: Vec<Item>,
    /// Whether it is still what the program was built from.
    pub is_current: bool,
    pub program: Rc<Program>,
    /// The module that the file is, from the root of the crate.
    pub module: Vec<String>,
    /// The types that are defined inside of functions. Nothing when no function has items of its own.
    pub inner_types: Option<BTreeSet<String>>,
}
impl File {
    /// The module in which a line of the file is.
    pub fn module_at(&self, line: u32) -> Vec<String> {
        fn inside(items: &[Item], line: usize, module: &mut Vec<String>) {
            let has_line = |item: &Item| {
                let span = item.span();
                (span.start().line..=span.end().line).contains(&line)
            };
            for item in items.iter().filter(|item| has_line(item)) {
                if let Item::Mod(inner) = item
                    && let Some((_, items)) = &inner.content
                {
                    module.push(inner.ident.to_string());
                    return inside(items, line, module);
                }
            }
        }
        let mut module = self.module.clone();
        inside(&self.items, usize::try_from(line).unwrap_or_default(), &mut module);
        module
    }
    /// Where a text begins that is at a line, in characters.
    pub fn column_of(&self, line: u32, text: &str) -> Option<usize> {
        let index = usize::try_from(line).ok()?.checked_sub(1)?;
        let own = self.text.lines().nth(index)?;
        let at = own.find(text.lines().next()?)?;
        Some(own[..at].chars().count())
    }
}

/// The items in the bodies of functions, methods and constants.
#[derive(Default)]
pub(super) struct InnerItems<'a>(pub Vec<&'a Item>);
impl<'a> Visit<'a> for InnerItems<'a> {
    fn visit_item(&mut self, item: &'a Item) {
        self.0.push(item);
    }
}
impl<'a> InnerItems<'a> {
    pub fn of(item: &'a Item) -> Vec<&'a Item> {
        let mut found = InnerItems::default();
        syn::visit::visit_item(&mut found, item);
        found.0
    }
}
/// The names of the types among them, however deep they are.
fn inner_types(items: &[Item]) -> Option<BTreeSet<String>> {
    let (mut names, mut is_empty) = (BTreeSet::new(), true);
    let mut waiting: Vec<(&Item, bool)> = items.iter().map(|item| (item, false)).collect();
    while let Some((item, is_inner)) = waiting.pop() {
        if let Item::Mod(inner) = item {
            let items = inner.content.iter().flat_map(|(_, items)| items);
            waiting.extend(items.map(|item| (item, is_inner)));
            continue;
        }
        is_empty &= !is_inner;
        match item {
            Item::Struct(item) if is_inner => _ = names.insert(item.ident.to_string()),
            Item::Enum(item) if is_inner => _ = names.insert(item.ident.to_string()),
            _ => {}
        }
        waiting.extend(InnerItems::of(item).into_iter().map(|item| (item, true)));
    }
    (!is_empty).then_some(names)
}

/// What is compiled together: a library, or a binary, example or test with its modules.
pub(super) struct Program {
    /// Where the names of its modules begin. For `tests/shop.rs`, that is the file itself.
    pub root: PathBuf,
    /// The folder of `Cargo.toml`.
    package: PathBuf,
    /// The files, with the module that each of them is.
    files: Vec<(PathBuf, Vec<String>)>,
    /// The files that define something with a name, so that most files do not have to be parsed.
    functions: HashMap<String, Vec<usize>>,
    macros: HashMap<String, Vec<usize>>,
    /// By all names that are in the first line of an `impl`.
    implementations: HashMap<String, Vec<usize>>,
    /// Other names for something: `use ports::Gateway as Port`, `type Pool = Arc<Db>`.
    others: HashMap<String, BTreeSet<String>>,
}
impl PartialEq for Program {
    fn eq(&self, other: &Program) -> bool {
        self.root == other.root
    }
}
/// What is looked for in all files of a program.
#[derive(Clone, Copy)]
pub(super) enum Defines<'a> {
    Function(&'a str),
    Macro(&'a str),
    Implementation(&'a str),
}
impl Program {
    fn new(root: PathBuf, package: PathBuf, files: Vec<(PathBuf, Vec<String>)>) -> Program {
        let (mut functions, mut macros, mut implementations) =
            (HashMap::new(), HashMap::new(), HashMap::new());
        let mut others: HashMap<String, BTreeSet<String>> = HashMap::new();
        let add = |names: BTreeSet<&str>, index, to: &mut HashMap<String, Vec<usize>>| {
            for name in names {
                to.entry(name.to_owned()).or_default().push(index);
            }
        };
        for (index, (path, _)) in files.iter().enumerate() {
            let text = std::fs::read_to_string(path).unwrap_or_default();
            add(names_after(&text, "fn "), index, &mut functions);
            add(names_after(&text, "macro_rules! "), index, &mut macros);
            add(names_of_implementations(&text), index, &mut implementations);
            for (name, other) in other_names(&text) {
                others.entry(name.to_owned()).or_default().insert(other.to_owned());
            }
        }
        Program { root, package, files, functions, macros, implementations, others }
    }
    /// A name, and all others that some code has for it.
    pub fn names_for(&self, name: &str) -> Vec<String> {
        let mut found = vec![name.to_owned()];
        let mut index = 0;
        while let Some(name) = found.get(index) {
            let others = self.others.get(name).into_iter().flatten();
            let new: Vec<String> = others.filter(|other| !found.contains(other)).cloned().collect();
            found.extend(new);
            index += 1;
        }
        found
    }
    pub fn has_module(&self, module: &[String]) -> bool {
        self.files.iter().any(|(_, own)| own.starts_with(module))
    }
}
fn is_part_of_name(char: char) -> bool {
    char.is_alphanumeric() || char == '_'
}
fn first_name(text: &str) -> &str {
    let text = text.trim_start();
    let text = text.strip_prefix("r#").unwrap_or(text);
    &text[..text.find(|char| !is_part_of_name(char)).unwrap_or(text.len())]
}
fn names_after<'t>(text: &'t str, word: &str) -> BTreeSet<&'t str> {
    let begins = |at: &usize| !text[..*at].ends_with(is_part_of_name);
    let found = text.match_indices(word).map(|(at, _)| at).filter(begins);
    found.map(|at| first_name(&text[at + word.len()..])).filter(|name| !name.is_empty()).collect()
}
fn other_names(text: &str) -> Vec<(&str, &str)> {
    let last_name = |text: &str| {
        let start = text
            .rfind(|char| !is_part_of_name(char))
            .map_or(0, |at| at + text[at..].chars().next().map_or(1, char::len_utf8));
        (start, text.len())
    };
    let mut found = vec![];
    for (at, word) in text.match_indices(" as ") {
        let (start, end) = last_name(&text[..at]);
        let (name, other) = (&text[start..end], first_name(&text[at + word.len()..]));
        // Not `count as i64`
        if name.starts_with(char::is_uppercase) && !other.is_empty() {
            found.push((name, other));
        }
    }
    for other in names_after(text, "type ") {
        let definitions = text.match_indices(other).filter_map(|(at, _)| {
            let is_type = text[..at].ends_with("type ");
            let rest = &text[at..];
            is_type.then(|| &rest[..rest.find(';').unwrap_or(0)])
        });
        for definition in definitions {
            let types = definition.split_once('=').map(|(_, type_)| type_).unwrap_or_default();
            let names = types.split(|char| !is_part_of_name(char)).filter(|name| !name.is_empty());
            found.extend(names.map(|name| (name, other)));
        }
    }
    found
}
fn names_of_implementations(text: &str) -> BTreeSet<&str> {
    let begins = |at: &usize| {
        let after = text[*at + 4..].chars().next();
        !text[..*at].ends_with(is_part_of_name) && !after.is_some_and(is_part_of_name)
    };
    let heads = text.match_indices("impl").map(|(at, _)| at).filter(begins).map(|at| {
        let rest = &text[at + 4..];
        &rest[..rest.find(['{', ';']).unwrap_or(rest.len())]
    });
    heads
        .flat_map(|head| head.split(|char| !is_part_of_name(char)))
        .filter(|n| !n.is_empty())
        .collect()
}

#[derive(Default)]
pub(crate) struct Sources {
    files: RefCell<HashMap<PathBuf, Option<Rc<File>>>>,
    programs: RefCell<HashMap<PathBuf, Rc<Program>>>,
    manifests: RefCell<HashMap<PathBuf, Rc<str>>>,
    /// For a package, the libraries of its workspace by their names in Rust, with their files.
    packages: RefCell<HashMap<PathBuf, Rc<HashMap<String, PathBuf>>>>,
    packages_of_ash: RefCell<HashMap<PathBuf, bool>>,
    /// The folder where the names of files begin.
    base: RefCell<PathBuf>,
    index: OnceCell<Option<Index>>,
    pub(super) built: Option<SystemTime>,
    /// The programs of the definitions that were read. One of them can implement what a library only declares.
    started: RefCell<Vec<Rc<Program>>>,
    /// The answers of [`Sources::programs`].
    around: RefCell<HashMap<PathBuf, Vec<Rc<Program>>>>,
    /// The methods of types of the application, by the program, and the names of both.
    pub(super) methods: RefCell<HashMap<(PathBuf, String), Option<Found>>>,
    /// The answers of [`Sources::functions_for_others`].
    pub(super) for_others: RefCell<HashMap<(PathBuf, String), Vec<Function>>>,
    /// The questions about types and constants that are being answered, so that those that name each other end.
    pub(super) asked: RefCell<Vec<String>>,
    /// Where names lead, by the program, the module and the name.
    pub(super) ways: RefCell<HashMap<Step, Option<Way>>>,
    /// Whether a function does more than to compute something.
    pub(super) probes: RefCell<HashMap<String, Probe>>,
    /// The first one of the functions that are being read that was called by those after it.
    pub(super) first_called: Cell<usize>,
    /// How many are being read, and which ones wait for them.
    pub(super) open: Cell<usize>,
    pub(super) waiting: RefCell<Vec<String>>,
}
/// How much a function says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Weight {
    /// It only computes something.
    Nothing,
    /// It has different cases or repeats something, but nobody else would notice.
    Decides,
    /// It reads, writes, refuses something or calls others, or nobody knows it.
    Acts,
}
/// What is known about how much a function says.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Probe {
    /// It is being read, as the one with this number.
    Open(usize),
    /// It says so much itself, but calls one that is still being read.
    Waits(usize, Weight),
    Known(Weight),
}
impl Sources {
    pub fn new() -> Self {
        let program = std::env::current_exe().and_then(std::fs::metadata);
        let built = program.and_then(|program| program.modified()).ok();
        Sources { built, ..Sources::default() }
    }

    /// A file by the name that `file!()` gives it, which begins at the folder where the program was built.
    pub(super) fn file(&self, name: &str) -> Option<Rc<File>> {
        let path = Path::new(name);
        if path.is_absolute() {
            let path = path.canonicalize().ok()?;
            if self.base.borrow().as_os_str().is_empty() {
                *self.base.borrow_mut() = workspace_of(package_of(&path)).to_owned();
            }
            return self.start(&path);
        }
        let folders = [std::env::current_dir().ok(), std::env::current_exe().ok()];
        let mut folders = folders.iter().flatten().flat_map(|folder| folder.ancestors());
        let folder = folders.find(|folder| folder.join(path).is_file())?;
        *self.base.borrow_mut() = folder.canonicalize().ok()?;
        self.start(&folder.join(path).canonicalize().ok()?)
    }
    fn start(&self, path: &Path) -> Option<Rc<File>> {
        let file = self.read(path)?;
        let mut started = self.started.borrow_mut();
        if !started.contains(&file.program) {
            started.push(file.program.clone());
            // Others can have more to look through now.
            self.around.borrow_mut().clear();
            self.methods.borrow_mut().clear();
            self.for_others.borrow_mut().clear();
        }
        Some(file)
    }
    /// What rust-analyzer has written about the code, if somebody has asked it.
    pub(super) fn index(&self) -> Option<&Index> {
        let find = || {
            let base = self.base.borrow().clone();
            ["target/index.scip", "index.scip"]
                .iter()
                .find_map(|name| Index::read(&base.join(name)))
        };
        self.index.get_or_init(find).as_ref()
    }
    pub(super) fn read(&self, path: &Path) -> Option<Rc<File>> {
        if let Some(file) = self.files.borrow().get(path) {
            return file.clone();
        }
        let read = || {
            let text = std::fs::read_to_string(path).ok()?;
            let changed = std::fs::metadata(path).and_then(|file| file.modified()).ok()?;
            let is_current = self.built.is_none_or(|built| changed <= built);
            let items = syn::parse_file(&text).ok()?.items;
            let program = self.program(path);
            let inner_types = inner_types(&items);
            let own = program.files.iter().find(|(own, _)| own == path);
            let module = own.map(|(_, module)| module.clone()).unwrap_or_default();
            let name =
                path.strip_prefix(&*self.base.borrow()).unwrap_or(path).display().to_string();
            Some(Rc::new(File {
                name,
                path: path.to_owned(),
                text,
                items,
                is_current,
                program,
                module,
                inner_types,
            }))
        };
        let file = read();
        self.files.borrow_mut().insert(path.to_owned(), file.clone());
        file
    }
    /// What a file is compiled with.
    fn program(&self, path: &Path) -> Rc<Program> {
        let package = package_of(path);
        let names: Vec<PathBuf> = path
            .strip_prefix(package)
            .unwrap_or(path)
            .components()
            .filter(|part| matches!(part, Component::Normal(_)))
            .map(|part| PathBuf::from(part.as_os_str()))
            .collect();
        let has_main = |folder: &Path| folder.join("main.rs").is_file();
        // `src`, `src/bin`, `examples`, `tests`: in all but the first, each file is a program of its own.
        let is_library = names.first().is_some_and(|first| first == Path::new("src"));
        let is_binary = is_library && names.get(1).is_some_and(|name| name == Path::new("bin"));
        let depth = if is_binary { 2 } else { 1 };
        let folder: PathBuf =
            std::iter::once(package.to_owned()).chain(names.iter().take(depth).cloned()).collect();
        let is_file_of_folder = names.len() == depth + 1;
        let root = match names.get(depth) {
            _ if is_library && !is_binary => folder.clone(),
            Some(_) if is_file_of_folder => path.to_owned(),
            Some(inner) if has_main(&folder.join(inner)) => folder.join(inner),
            _ => folder.clone(),
        };
        if let Some(program) = self.programs.borrow().get(&root) {
            return program.clone();
        }
        let mut files = vec![];
        let inside = if root.is_dir() { root.clone() } else { folder.clone() };
        for path in rust_files(&inside) {
            let parts = path.strip_prefix(&inside).unwrap_or(&path).with_extension("");
            let mut module: Vec<String> =
                parts.iter().map(|part| part.to_string_lossy().into_owned()).collect();
            let is_top = module.len() == 1;
            let is_other = match is_library && !is_binary {
                true => module[0] == "bin" && !is_top,
                // Programs next to this one, which only share the folders without a `main.rs`
                false if inside == folder => match is_top {
                    true => path != root,
                    false => has_main(&folder.join(&module[0])),
                },
                false => false,
            };
            if is_other {
                continue;
            }
            let is_root = is_top && (path == root || module[0] == "main" || module[0] == "lib");
            if is_root || module.last().is_some_and(|last| last == "mod") {
                module.pop();
            }
            files.push((path, module));
        }
        let program = Rc::new(Program::new(root.clone(), package.to_owned(), files));
        self.programs.borrow_mut().insert(root, program.clone());
        program
    }
    /// The library with this name in Rust that belongs to the application: that of the same package, or another one of
    /// the workspace.
    pub(super) fn library(&self, near: &Program, name: &str) -> Option<Rc<Program>> {
        // `pay = { package = "billing" }`
        let renamed = package_behind(&self.manifest(&near.package), name);
        let packages = self.packages_around(&near.package);
        let library = packages.get(renamed.as_deref().unwrap_or(name))?;
        library.is_file().then(|| self.program(library))
    }
    fn packages_around(&self, package: &Path) -> Rc<HashMap<String, PathBuf>> {
        if let Some(known) = self.packages.borrow().get(package) {
            return known.clone();
        }
        let found = Rc::new(packages(workspace_of(package)));
        self.packages.borrow_mut().insert(package.to_owned(), found.clone());
        found
    }
    /// The text of a `Cargo.toml`, which is asked for with every name that is not known.
    fn manifest(&self, package: &Path) -> Rc<str> {
        let read = || std::fs::read_to_string(package.join("Cargo.toml")).unwrap_or_default();
        let mut known = self.manifests.borrow_mut();
        known.entry(package.to_owned()).or_insert_with(|| read().into()).clone()
    }
    /// All programs that can have something for this one: what it uses, what uses it, and what these use. One of them can
    /// implement what a library only declares.
    pub(super) fn programs(&self, near: &Rc<Program>) -> Vec<Rc<Program>> {
        if let Some(known) = self.around.borrow().get(&near.root) {
            return known.clone();
        }
        let packages = self.packages_around(&near.package);
        let folder = |library: &PathBuf| package_of(library).to_owned();
        let uses: Vec<(PathBuf, Vec<PathBuf>)> = packages
            .values()
            .map(|library| {
                let manifest = self.manifest(&folder(library));
                let is_used = |(name, _): &(&String, &PathBuf)| has_dependency(&manifest, name);
                let used = packages.iter().filter(is_used).map(|(_, library)| folder(library));
                (folder(library), used.collect())
            })
            .collect();
        let started = self.started.borrow().clone();
        let mut found = vec![near.package.clone()];
        found.extend(started.iter().map(|program| program.package.clone()));
        type Uses = (PathBuf, Vec<PathBuf>);
        let mut add = |more: &dyn Fn(&Uses, &[PathBuf]) -> Vec<PathBuf>| loop {
            let new: BTreeSet<PathBuf> = uses.iter().flat_map(|one| more(one, &found)).collect();
            let new: Vec<PathBuf> = new.into_iter().filter(|new| !found.contains(new)).collect();
            if new.is_empty() {
                break;
            }
            found.extend(new);
        };
        add(&|(own, used), found| match used.iter().any(|one| found.contains(one)) {
            true => vec![own.clone()],
            false => vec![],
        });
        add(&|(own, used), found| if found.contains(own) { used.clone() } else { vec![] });

        let mut programs = vec![near.clone()];
        programs.extend(started);
        let mut libraries: Vec<&PathBuf> =
            packages.values().filter(|library| found.contains(&folder(library))).collect();
        libraries.sort();
        let libraries = libraries.into_iter().filter(|path| path.is_file());
        programs.extend(libraries.map(|path| self.program(path)));
        let mut seen: Vec<PathBuf> = vec![];
        programs.retain(|program| {
            let is_new = !seen.contains(&program.root);
            seen.push(program.root.clone());
            is_new
        });
        self.around.borrow_mut().insert(near.root.clone(), programs.clone());
        programs
    }
    /// Whether a file is a part of Ash, which the studio does not look into. The examples and tests of Ash are applications.
    pub(super) fn is_ash(&self, path: &Path) -> bool {
        let package = package_of(path);
        let mut known = self.packages_of_ash.borrow_mut();
        let is_ash = *known.entry(package.to_owned()).or_insert_with(|| {
            let manifest = std::fs::read_to_string(package.join("Cargo.toml"));
            manifest
                .ok()
                .and_then(|text| name_of_library(&text))
                .is_some_and(|name| is_of_ash(&name))
        });
        is_ash && path.starts_with(package.join("src"))
    }

    /// The files that are a module, or that have it inside.
    pub(super) fn files_of(&self, program: &Program, module: &[String]) -> Vec<Rc<File>> {
        let depth = (0..=module.len()).rev().find(|depth| {
            let is_it = |own: &[String]| own == &module[..*depth];
            program.files.iter().any(|(_, own)| is_it(own))
        });
        let Some(depth) = depth else { return vec![] };
        let files = program.files.iter().filter(|(_, own)| *own == module[..depth]);
        files.filter_map(|(path, _)| self.read(path)).collect()
    }
    pub(super) fn having(&self, program: &Program, what: Defines<'_>) -> Vec<Rc<File>> {
        let found = match what {
            // `fn r#move()`
            Defines::Function(name) => {
                program.functions.get(name.strip_prefix("r#").unwrap_or(name))
            }
            Defines::Macro(name) => program.macros.get(name),
            Defines::Implementation(name) => program.implementations.get(name),
        };
        found
            .into_iter()
            .flatten()
            .filter_map(|index| self.read(&program.files[*index].0))
            .collect()
    }
}

/// The folder of the `Cargo.toml` that a file belongs to.
fn package_of(path: &Path) -> &Path {
    let is_package = |folder: &&Path| folder.join("Cargo.toml").is_file();
    path.ancestors().skip(1).find(is_package).or(path.parent()).unwrap_or(path)
}
fn workspace_of(package: &Path) -> &Path {
    let is_root = |folder: &&Path| {
        std::fs::read_to_string(folder.join("Cargo.toml")).is_ok_and(|text| is_workspace(&text))
    };
    package.ancestors().find(is_root).unwrap_or(package)
}
fn is_workspace(manifest: &str) -> bool {
    manifest.lines().any(|line| line.trim() == "[workspace]")
}
fn is_left_out(folder: &Path) -> bool {
    let name = folder.file_name().map(|name| name.to_string_lossy()).unwrap_or_default();
    name.starts_with('.') || name == "target" || name == "node_modules"
}
fn rust_files(folder: &Path) -> Vec<PathBuf> {
    let (mut found, mut waiting) = (vec![], vec![folder.to_owned()]);
    while let Some(folder) = waiting.pop() {
        let entries = std::fs::read_dir(&folder).into_iter().flatten().flatten();
        for path in entries.map(|entry| entry.path()).filter(|path| !is_left_out(path)) {
            if path.is_dir() {
                waiting.push(path);
            } else if path.extension().is_some_and(|kind| kind == "rs") {
                found.push(path);
            }
        }
        if found.len() > MAX_FILES {
            break;
        }
    }
    found.sort();
    found
}
/// The crates of Ash, which the studio knows, or whose logic says nothing about the application.
pub(crate) fn is_of_ash(name: &str) -> bool {
    const NEXT_TO_IT: [&str; 21] = [
        "admin", "api", "auth", "cache", "data", "files", "graphql", "jobs", "limits", "macros",
        "mcp", "messages", "postgres", "realtime", "redis", "remote", "rest", "sat", "server",
        "store", "studio",
    ];
    matches!(name, "ash" | "reactor" | "cargo_ash")
        || name.strip_prefix("ash_").is_some_and(|name| NEXT_TO_IT.contains(&name))
}
/// The libraries of the packages below a folder.
fn packages(workspace: &Path) -> HashMap<String, PathBuf> {
    /// Deeper than this, there are only the files of a package.
    const DEPTH: usize = 4;
    let mut found = HashMap::new();
    let mut waiting = vec![(workspace.to_owned(), 0)];
    while let Some((folder, depth)) = waiting.pop() {
        let manifest = std::fs::read_to_string(folder.join("Cargo.toml"));
        if folder != workspace && manifest.as_ref().is_ok_and(|text| is_workspace(text)) {
            continue;
        }
        if let Ok(manifest) = manifest
            && let Some(name) = name_of_library(&manifest)
            && !is_of_ash(&name)
        {
            let path = path_of_library(&manifest).unwrap_or_else(|| "src/lib.rs".to_owned());
            found.insert(name, folder.join(path));
        }
        let entries = std::fs::read_dir(&folder).into_iter().flatten().flatten();
        let folders =
            entries.map(|entry| entry.path()).filter(|path| path.is_dir() && !is_left_out(path));
        waiting.extend(folders.filter(|_| depth < DEPTH).map(|folder| (folder, depth + 1)));
    }
    found
}
fn path_of_library(manifest: &str) -> Option<String> {
    let lines = manifest.lines().map(str::trim).skip_while(|line| *line != "[lib]").skip(1);
    let mut own = lines.take_while(|line| !line.starts_with('['));
    own.find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "path").then(|| value.split('"').nth(1).map(str::to_owned))?
    })
}
/// Whether a manifest names a package as a dependency, by whatever name it uses it.
fn has_dependency(manifest: &str, name: &str) -> bool {
    let is_part = |char: char| char.is_alphanumeric() || char == '_' || char == '-';
    let words = manifest.lines().filter(|line| !line.trim_start().starts_with("name"));
    words
        .flat_map(|line| line.split(|char| !is_part(char)))
        .any(|word| word.replace('-', "_") == name)
}
/// The real name of a dependency that a manifest gives another one.
fn package_behind(manifest: &str, name: &str) -> Option<String> {
    let is_it = |other: &str| other.trim().trim_matches('"').replace('-', "_") == name;
    let mut is_own_section = false;
    manifest.lines().map(str::trim).find_map(|line| {
        if let Some(section) = line.strip_prefix('[') {
            let last = section.trim_end_matches(']').rsplit("dependencies.").next();
            is_own_section = section.contains("dependencies.") && last.is_some_and(is_it);
            return None;
        }
        let (key, value) = line.split_once('=')?;
        let value = match is_own_section && key.trim() == "package" {
            true => value,
            false => is_it(key).then(|| value.split_once("package").map(|(_, rest)| rest))??,
        };
        value.split('"').nth(1).map(|name| name.replace('-', "_"))
    })
}
/// `my_shop` for a manifest with the name `my-shop`.
fn name_of_library(manifest: &str) -> Option<String> {
    let (mut section, mut found) = ("", None);
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line;
        } else if let Some((key, value)) = line.split_once('=')
            && key.trim() == "name"
            && (section == "[lib]" || section == "[package]" && found.is_none())
        {
            found = value.split('"').nth(1).map(|name| name.replace('-', "_"));
        }
    }
    found
}

/// The text of a literal, `include_str!("report.sql")` or `concat!("a", "b")`.
pub(super) fn literal(expr: &Expr, file: &File) -> Option<String> {
    match expr {
        Expr::Lit(literal) => match &literal.lit {
            Lit::Str(text) => Some(text.value()),
            _ => None,
        },
        Expr::Reference(inner) => literal(&inner.expr, file),
        Expr::Group(inner) => literal(&inner.expr, file),
        Expr::Paren(inner) => literal(&inner.expr, file),
        Expr::Macro(call) => {
            let list = syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated;
            let args = call.mac.parse_body_with(list).ok()?;
            let texts: Option<Vec<String>> = args.iter().map(|arg| literal(arg, file)).collect();
            if call.mac.path.is_ident("include_str") {
                let path = file.path.parent()?.join(texts?.first()?);
                return std::fs::read_to_string(path).ok();
            }
            call.mac.path.is_ident("concat").then(|| texts.map(|texts| texts.concat()))?
        }
        _ => None,
    }
}
/// The first sentence of a doc comment.
pub(super) fn first_line(attributes: &[Attribute]) -> Option<String> {
    let lines = attributes.iter().filter_map(|attribute| match &attribute.meta {
        Meta::NameValue(meta) if meta.path.is_ident("doc") => match &meta.value {
            Expr::Lit(literal) => match &literal.lit {
                Lit::Str(text) => Some(text.value()),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    });
    let text = lines.take_while(|line| !line.trim().is_empty()).collect::<Vec<_>>().join(" ");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = text.find(". ").unwrap_or(text.len());
    let first = text[..end].trim_end_matches('.').to_owned();
    (!first.is_empty()).then_some(first)
}
