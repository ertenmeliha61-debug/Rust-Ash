//! A package that uses Ash, and changes of its source files.

use crate::definition::{Definition, Kind};
use crate::files::Files;
use crate::name::Name;
use crate::source::{self, SourceModule};
use crate::{Error, Result};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use toml_edit::DocumentMut;

pub struct Project {
    pub files: Files,
    /// The name of the package.
    pub package: String,
    /// The name of its library, as used in paths.
    pub crate_name: String,
    /// The directory of the package, unless it only exists in memory.
    pub root: Option<PathBuf>,
    /// What the user should know when the task is done.
    pub notices: Vec<String>,
    /// The files that were read, with the text that was parsed.
    parsed: RefCell<HashMap<PathBuf, (String, Source)>>,
    /// Files that could not be parsed.
    broken: RefCell<BTreeSet<String>>,
}

/// The modules in a file.
type Source = Rc<Vec<SourceModule>>;

/// A module of the crate.
#[derive(Clone)]
pub struct Module {
    pub path: Vec<String>,
    pub file: PathBuf,
    /// The directory with the files of the modules in it.
    pub directory: PathBuf,
    source: Source,
    index: usize,
}
impl Deref for Module {
    type Target = SourceModule;
    fn deref(&self) -> &SourceModule {
        &self.source[self.index]
    }
}
impl Module {
    pub fn is_inline(&self) -> bool {
        self.index > 0
    }
}

/// Something that code can refer to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// The path in this crate, without the `crate`.
    Local(Vec<String>),
    /// The path of something in another crate.
    External(String),
}

impl std::fmt::Display for Item {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Item::Local(path) => write!(f, "crate::{}", path.join("::")),
            Item::External(path) => f.write_str(path),
        }
    }
}

/// What `use ash::prelude::*` brings into scope, at least the names that code in definitions uses.
/// Importing something else with one of these names would change the meaning of that code.
const PRELUDE: &[&str] = &[
    "Action",
    "ActionInput",
    "AshError",
    "Atom",
    "BulkResult",
    "Changeset",
    "Context",
    "Domain",
    "DomainModule",
    "ErrorClass",
    "ErrorKind",
    "Ets",
    "Expr",
    "Filter",
    "Inline",
    "Keyword",
    "LoadStatement",
    "Map",
    "Opts",
    "PolicyAuthorizer",
    "PubSub",
    "Query",
    "Record",
    "Resource",
    "ResourceModule",
    "Result",
    "SubjectRef",
    "Type",
    "TypeRef",
    "Value",
    "Option",
    "Some",
    "None",
    "Ok",
    "Err",
    "Vec",
    "String",
    "Box",
];

impl Project {
    /// The package in the directory, or in one above it.
    pub fn find(directory: &Path) -> Result<Project> {
        let manifest = directory.ancestors().map(|dir| dir.join("Cargo.toml"));
        let manifest = manifest.into_iter().find(|path| path.is_file()).ok_or_else(|| {
            Error::new("There is no Cargo.toml here. Create a package with `cargo new` first.")
        })?;
        Project::open(&manifest)
    }
    pub fn open(manifest: &Path) -> Result<Project> {
        let root = manifest.parent().filter(|root| !root.as_os_str().is_empty());
        let root = root.unwrap_or(Path::new(".")).to_path_buf();
        Project::new(Files::on_disk(root.clone()), Some(root))
    }
    /// A package that is never written to disk, for tests.
    pub fn in_memory<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Result<Project> {
        Project::new(Files::in_memory(files), None)
    }
    fn new(files: Files, root: Option<PathBuf>) -> Result<Project> {
        let mut project = Project {
            files,
            package: String::new(),
            crate_name: String::new(),
            root,
            notices: vec![],
            parsed: RefCell::default(),
            broken: RefCell::default(),
        };
        let manifest = project.manifest()?;
        let name = |table: &str| {
            let name = manifest.get(table).and_then(|table| table.get("name"));
            name.and_then(|name| name.as_str()).map(str::to_owned)
        };
        project.package = name("package").ok_or_else(|| {
            Error::new(
                "This is a workspace without a package. Run the task in the directory of a \
                 package, or use `--manifest-path`.",
            )
        })?;
        project.crate_name = name("lib").unwrap_or(project.package.replace('-', "_"));
        Ok(project)
    }

    pub fn manifest(&self) -> Result<DocumentMut> {
        let text = self.files.read("Cargo.toml")?;
        let text = text.ok_or_else(|| Error::new("There is no Cargo.toml here."))?;
        text.parse().map_err(|error| Error::new(format!("Could not read Cargo.toml: {error}")))
    }
    /// Formats the changed source files, see [`Files::format`].
    pub fn format(&mut self) -> Result<()> {
        let manifest = self.manifest()?;
        let edition = manifest.get("package").and_then(|package| package.get("edition"));
        let edition = edition.and_then(|edition| edition.as_str()).unwrap_or("2024");
        self.files.format(edition)
    }
    /// The names of the dependencies, as used in paths.
    fn dependencies(&self) -> Vec<String> {
        let manifest = self.manifest().ok();
        let dependencies = manifest.as_ref().and_then(|m| m.get("dependencies"));
        let table = dependencies.and_then(|dependencies| dependencies.as_table_like());
        table
            .map(|table| table.iter().map(|(name, _)| name.replace('-', "_")).collect())
            .unwrap_or_default()
    }
    pub fn notice(&mut self, notice: impl Into<String>) {
        self.notices.push(notice.into());
    }
    /// Files that were ignored because they contain errors.
    pub fn broken_files(&self) -> Vec<String> {
        self.broken.borrow().iter().cloned().collect()
    }
    pub fn read(&self, path: impl AsRef<Path>) -> Result<String> {
        let path = path.as_ref();
        let text = self.files.read(path)?;
        text.ok_or_else(|| Error::new(format!("There is no {}.", path.display())))
    }

    // Modules

    /// The library, or the program when there is none.
    pub fn root_file(&self) -> Result<PathBuf> {
        let manifest = self.manifest()?;
        let library = manifest.get("lib").and_then(|lib| lib.get("path"));
        let library = library.and_then(|path| path.as_str()).unwrap_or("src/lib.rs");
        let files = [library, "src/main.rs"].into_iter().map(PathBuf::from);
        files
            .into_iter()
            .find(|file| self.files.exists(file))
            .ok_or_else(|| Error::new("This package has neither a src/lib.rs nor a src/main.rs."))
    }
    fn parse(&self, file: &Path) -> Result<Source> {
        let text = self.read(file)?;
        if let Some((known, parsed)) = self.parsed.borrow().get(file)
            && *known == text
        {
            return Ok(parsed.clone());
        }
        let parsed = Rc::new(source::parse(&text, file)?);
        self.parsed.borrow_mut().insert(file.to_path_buf(), (text, parsed.clone()));
        Ok(parsed)
    }
    /// All modules of the crate, except for tests. The first one is the root.
    pub fn modules(&self) -> Result<Vec<Module>> {
        let root = self.root_file()?;
        let directory = root.parent().unwrap_or(Path::new("")).to_path_buf();
        let mut modules = vec![];
        let mut files = BTreeSet::from([root.clone()]);
        let source = self.parse(&root)?;
        self.add_modules(source, vec![], root, directory, &mut files, &mut modules);
        Ok(modules)
    }
    fn add_modules(
        &self,
        source: Source,
        path: Vec<String>,
        file: PathBuf,
        directory: PathBuf,
        files: &mut BTreeSet<PathBuf>,
        modules: &mut Vec<Module>,
    ) {
        for (index, module) in source.iter().enumerate() {
            let path: Vec<String> = path.iter().chain(&module.inline_path).cloned().collect();
            let directory = module.inline_path.iter().fold(directory.clone(), |d, m| d.join(m));
            modules.push(Module {
                path: path.clone(),
                file: file.clone(),
                directory: directory.clone(),
                source: source.clone(),
                index,
            });
            for child in module.children.iter().filter(|child| !child.is_inline) {
                let (next, children) = match &child.path {
                    Some(path) => {
                        let next = file.parent().unwrap_or(Path::new("")).join(path);
                        let directory = next.parent().unwrap_or(Path::new("")).to_path_buf();
                        (next, directory)
                    }
                    None => {
                        (self.module_file(&directory, &child.name), directory.join(&child.name))
                    }
                };
                if !self.files.exists(&next) || !files.insert(next.clone()) {
                    continue;
                }
                let path = path.iter().chain([&child.name]).cloned().collect();
                match self.parse(&next) {
                    Ok(source) => self.add_modules(source, path, next, children, files, modules),
                    Err(error) => _ = self.broken.borrow_mut().insert(error.to_string()),
                }
            }
        }
    }
    /// The file of a module: the one that exists, or else the one to create.
    fn module_file(&self, directory: &Path, name: &str) -> PathBuf {
        let file = directory.join(format!("{name}.rs"));
        let in_directory = directory.join(name).join("mod.rs");
        if !self.files.exists(&file) && self.files.exists(&in_directory) {
            in_directory
        } else {
            file
        }
    }
    pub fn module(&self, path: &[String]) -> Result<Option<Module>> {
        Ok(self.modules()?.into_iter().find(|module| module.path == path))
    }
    /// The file of a module, which is created and declared when it does not exist yet.
    pub fn ensure_module(&mut self, path: &[String]) -> Result<PathBuf> {
        if let Some(module) = self.module(path)? {
            if module.is_inline() {
                return Err(Error::new(format!(
                    "The module `{}` is a part of {}. Move it into a file of its own first.",
                    path.join("::"),
                    module.file.display()
                )));
            }
            return Ok(module.file);
        }
        let (name, parent) = path.split_last().expect("the root always exists");
        self.ensure_module(parent)?;
        let parent = self.module(parent)?.expect("it was just created");
        let file = self.module_file(&parent.directory, name);
        if !self.files.exists(&file) {
            self.files.write(&file, "");
        }
        if parent.children.iter().any(|child| child.name == *name) {
            // Declared, but the file did not exist or could not be read
            self.parse(&file)?;
        } else {
            let text = parent.declare_module(&self.read(&parent.file)?, name);
            self.files.write(&parent.file, text);
        }
        Ok(file)
    }
    /// Adds an item at the end of a module.
    pub fn add_item(&mut self, module: &[String], imports: &[&str], code: &str) -> Result<()> {
        let file = self.ensure_module(module)?;
        let text = self.read(&file)?;
        let text = match text.trim_end() {
            "" => format!("{}\n", code.trim()),
            text => format!("{text}\n\n{}\n", code.trim()),
        };
        self.files.write(&file, text);
        for import in imports {
            self.import(module, import, false)?;
        }
        Ok(())
    }
    /// Adds an item in a module of its own, which its parent exports: `support::Ticket` is in
    /// `support::ticket`.
    pub fn add_exported_item(&mut self, name: &Name, imports: &[&str], code: &str) -> Result<()> {
        self.add_item(&name.module(), imports, code)?;
        let parent = self.module(&name.modules)?.expect("it contains the new module");
        if !parent.imports.contains_key(&name.name) && !parent.items.contains(&name.name) {
            let module = name.module();
            let path = format!("{}::{}", module.last().expect("it has a name"), name.name);
            self.import(&name.modules, &path, true)?;
        }
        Ok(())
    }
    fn import(&mut self, module: &[String], path: &str, is_public: bool) -> Result<()> {
        let module = self.module(module)?.expect("imports are added to existing modules");
        if module.has_import(path) {
            return Ok(());
        }
        let text = module.import(&self.read(&module.file)?, path, is_public);
        self.files.write(&module.file, text);
        Ok(())
    }

    // Definitions

    pub fn definitions(&self, kinds: &[Kind]) -> Result<Vec<Definition>> {
        let mut definitions = vec![];
        for module in self.modules()? {
            for definition in module.definitions.iter().filter(|d| kinds.contains(&d.kind)) {
                let mut definition = definition.clone();
                definition.module = module.path.clone();
                definitions.push(definition);
            }
        }
        Ok(definitions)
    }
    pub fn definition(&self, name: &Name, kinds: &[Kind]) -> Result<Option<Definition>> {
        Ok(self.definitions(kinds)?.into_iter().find(|definition| definition.full_name() == *name))
    }
    /// Changes the text of a definition. Fails when it does not exist. Imports that are not needed
    /// anymore are removed.
    pub fn edit(
        &mut self,
        name: &Name,
        kinds: &[Kind],
        change: impl FnOnce(&str, &Definition) -> String,
    ) -> Result<()> {
        let definition = self.definition(name, kinds)?;
        let definition =
            definition.ok_or_else(|| Error::new(format!("Could not find `{name}`.")))?;
        let before = self.read(&definition.file)?;
        let after = change(&before, &definition);
        self.files.write(&definition.file, after.as_str());

        let Some(module) = self.module(&definition.module)? else { return Ok(()) };
        // Something can only be unused now if it is mentioned less often
        let is_removed = |name: &&String| {
            before.matches(name.as_str()).count() > after.matches(name.as_str()).count()
        };
        let removed: Vec<&String> = module.imports.keys().filter(is_removed).collect();
        if removed.is_empty() {
            return Ok(());
        }
        let counts = source::identifiers(&after);
        for import in removed.into_iter().filter(|name| counts.get(*name) == Some(&1)) {
            let text = self.read(&definition.file)?;
            let module = self.module(&definition.module)?.expect("it was there before");
            self.files.write(&definition.file, module.remove_import(&text, import));
        }
        Ok(())
    }

    // Paths

    /// What a path or an upstream style name refers to. When it does not exist yet, it is assumed
    /// to be exported by its parent, like everything that the generators create.
    pub fn item(&self, text: &str) -> Result<Item> {
        let first = text.trim_start_matches("::").split("::").next().unwrap_or_default();
        if text.contains("::")
            && (["ash", "std"].contains(&first) || self.dependencies().iter().any(|d| d == first))
            && first != self.crate_name
        {
            return Ok(Item::External(text.to_owned()));
        }
        self.local_item(&Name::parse(text, &self.crate_name)?)
    }
    pub fn local_item(&self, name: &Name) -> Result<Item> {
        let modules = self.modules()?;
        let mut found = modules.iter().filter(|module| {
            module.items.contains(&name.name) && Name::defined_in(&module.path, &name.name) == *name
        });
        let mut path = name.modules.clone();
        if let Some(module) = found.next() {
            let parent = module.path.split_last().map(|(_, parent)| parent);
            let parent = parent.and_then(|path| modules.iter().find(|module| module.path == path));
            let is_exported = parent.is_some_and(|parent| {
                let export = parent.imports.get(&name.name);
                export.and_then(|path| resolve(parent, path)).is_some_and(|path| {
                    Name::defined_in(&path[..path.len() - 1], &name.name) == *name
                })
            });
            if !is_exported {
                path = module.path.clone();
            }
        }
        path.push(name.name.clone());
        Ok(Item::Local(path))
    }
    /// The code that refers to an item in a module. Imports the item, unless its name is taken.
    pub fn refer(&mut self, module: &[String], item: &Item) -> Result<String> {
        let path = match item {
            Item::External(path) => return Ok(path.clone()),
            Item::Local(path) => path,
        };
        let full = item.to_string();
        let (name, parent) = path.split_last().expect("items have a name");
        let Some(module) = self.module(module)? else { return Ok(full) };
        if let Some(import) = module.imports.get(name) {
            let is_same = resolve(&module, import).is_some_and(|import| {
                let import = Name::defined_in(&import[..import.len() - 1], name);
                import == Name::defined_in(parent, name)
            });
            return Ok(if is_same { name.clone() } else { full });
        }
        if module.items.contains(name) {
            let is_same = Name::defined_in(&module.path, name) == Name::defined_in(parent, name);
            return Ok(if is_same { name.clone() } else { full });
        }
        if module.is_inline() || PRELUDE.contains(&name.as_str()) {
            return Ok(full);
        }
        self.import(&module.path, &full, false)?;
        Ok(name.clone())
    }
    /// The name of what a path in a module refers to, if it is in this crate.
    pub fn resolve(&self, module: &[String], path: &str) -> Option<Name> {
        let module = self.module(module).ok()??;
        let path: Vec<String> = path.split("::").map(|part| part.trim().to_owned()).collect();
        let path = resolve(&module, &path)?;
        let (name, modules) = path.split_last()?;
        Some(Name::defined_in(modules, name))
    }
}

/// The path from the root of the crate. `None` for paths of other crates.
fn resolve(module: &Module, path: &[String]) -> Option<Vec<String>> {
    let (first, rest) = path.split_first()?;
    let of_parent = || module.path.split_last().map(|(_, parent)| parent.to_vec());
    let mut start = match first.as_str() {
        "crate" => vec![],
        "self" => module.path.clone(),
        "super" => of_parent()?,
        _ => match module.imports.get(first) {
            // `use self::x` and `use x` of a module `x` must not resolve to themselves
            Some(import) if import.first() != Some(first) => resolve(module, import)?,
            _ => {
                let is_child = module.children.iter().any(|child| child.name == *first);
                if !is_child && !module.items.contains(first) {
                    return None;
                }
                [module.path.clone(), vec![first.clone()]].concat()
            }
        },
    };
    start.extend(rest.iter().cloned());
    (!start.is_empty()).then_some(start)
}
