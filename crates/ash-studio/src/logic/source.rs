//! Finds functions and constants in the source code of the application, by the names that other code uses.
//!
//! The studio runs where the application is developed, so the files are there. Those that were changed after
//! the program was built are left out: what the page shows has to be what the program does.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;
use syn::{
    Attribute, Block, Expr, GenericArgument, ImplItem, Item, Lit, Meta, PathArguments, ReturnType,
    Signature, Type,
};

/// More files than this are not looked through.
const MAX_FILES: usize = 5000;

pub(super) struct File {
    /// As `file!()` gives it.
    pub name: String,
    pub path: PathBuf,
    text: String,
    items: Vec<Item>,
}
/// A function with a body.
#[derive(Clone)]
pub(super) struct Function {
    pub file: Rc<File>,
    pub name: String,
    pub about: Option<String>,
    pub signature: Signature,
    pub block: Block,
}

#[derive(Default)]
pub(crate) struct Sources {
    files: RefCell<HashMap<PathBuf, Option<Rc<File>>>>,
    /// The files of a crate, by one of its folders.
    folders: RefCell<HashMap<PathBuf, Rc<Vec<PathBuf>>>>,
    built: Option<SystemTime>,
}
impl Sources {
    pub fn new() -> Self {
        let program = std::env::current_exe().and_then(std::fs::metadata);
        let built = program.and_then(|program| program.modified()).ok();
        Sources { built, ..Sources::default() }
    }

    /// A file by the name that `file!()` gives it, which begins at the folder where the program was built.
    pub(super) fn file(&self, name: &str) -> Option<Rc<File>> {
        let found = |folder: &Path| Some(folder.join(name)).filter(|path| path.is_file());
        let path = Path::new(name);
        let path = match path.is_absolute() {
            true => Some(path.to_owned()).filter(|path| path.is_file()),
            false => {
                let folders = [std::env::current_dir().ok(), std::env::current_exe().ok()];
                let mut folders = folders.iter().flatten().flat_map(|folder| folder.ancestors());
                folders.find_map(found)
            }
        };
        self.read(&path?, name)
    }
    fn read(&self, path: &Path, name: &str) -> Option<Rc<File>> {
        if let Some(file) = self.files.borrow().get(path) {
            return file.clone();
        }
        let is_current = || {
            let changed = std::fs::metadata(path).and_then(|file| file.modified()).ok()?;
            Some(self.built.is_none_or(|built| changed <= built))
        };
        let read = || {
            let text = std::fs::read_to_string(path).ok()?;
            let items = syn::parse_file(&text).ok()?.items;
            Some(Rc::new(File { name: name.to_owned(), path: path.to_owned(), text, items }))
        };
        let file = is_current().filter(|current| *current).and_then(|_| read());
        self.files.borrow_mut().insert(path.to_owned(), file.clone());
        file
    }
    /// All files that belong to the same program as this one.
    fn around(&self, file: &File) -> Rc<Vec<PathBuf>> {
        let is_crate = |folder: &&Path| folder.join("Cargo.toml").is_file();
        let root = file.path.ancestors().skip(1).find(is_crate).unwrap_or(&file.path);
        // `src`, or `examples/shop`
        let mut parts = file.path.strip_prefix(root).unwrap_or(&file.path).components();
        let first = parts.next().map(|part| part.as_os_str().to_owned()).unwrap_or_default();
        let second = parts.next().map(|part| root.join(&first).join(part));
        let folder = match second {
            Some(second) if first != "src" && second.is_dir() => second,
            _ => root.join(&first),
        };
        if let Some(files) = self.folders.borrow().get(&folder) {
            return files.clone();
        }
        let mut found = vec![];
        let mut waiting = vec![folder.clone()];
        while let Some(folder) = waiting.pop() {
            let entries = std::fs::read_dir(&folder).into_iter().flatten().flatten();
            for path in entries.map(|entry| entry.path()) {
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
        let files = Rc::new(found);
        self.folders.borrow_mut().insert(folder, files.clone());
        files
    }
    /// The files that can have something, this one first.
    fn having(&self, file: &Rc<File>, text: &str) -> Vec<Rc<File>> {
        let mut files = vec![file.clone()];
        // Names of files begin at the same folder.
        let depth = Path::new(&file.name).components().count();
        let base: PathBuf = {
            let all: Vec<_> = file.path.components().collect();
            all[..all.len().saturating_sub(depth)].iter().collect()
        };
        for path in self.around(file).iter().filter(|path| **path != file.path) {
            let is_known = self.files.borrow().contains_key(path);
            // Most files do not have to be parsed.
            let has_text = || std::fs::read_to_string(path).is_ok_and(|other| other.contains(text));
            if is_known || has_text() {
                let name = path.strip_prefix(&base).unwrap_or(path).display().to_string();
                files.extend(self.read(path, &name));
            }
        }
        files.retain(|file| file.text.contains(text));
        files
    }

    /// The function that a path in the code of a file calls: `refund`, `checkout::refund` or `Self::refund`.
    /// Nothing when several could be meant.
    pub(super) fn function(&self, from: &Rc<File>, path: &[String]) -> Option<Function> {
        let (name, place) = path.split_last()?;
        let place =
            place.last().filter(|place| !matches!(place.as_str(), "self" | "super" | "crate"));
        let mut candidates = vec![];
        for file in self.having(from, &format!("fn {name}")) {
            let stem = file.path.file_stem().map(|stem| stem.to_string_lossy().into_owned());
            let is_folder = matches!(stem.as_deref(), Some("mod" | "main" | "lib"));
            let folder = file.path.parent().and_then(|folder| folder.file_name());
            let module = match is_folder {
                true => folder.map(|folder| folder.to_string_lossy().into_owned()),
                false => stem,
            };
            let is_own = Rc::ptr_eq(&file, from);
            visit(&file.items, module.as_deref(), &mut |owner, item| {
                if item.signature.ident != name.as_str() {
                    return;
                }
                let fits = match (place.map(String::as_str), &owner) {
                    // One of the same file, or one that was imported by its name
                    (None, Owner::Module(_)) => true,
                    (None, Owner::Type { .. }) => false,
                    (Some("Self"), Owner::Type { .. }) => is_own,
                    (Some(place), Owner::Module(module)) => *module == Some(place),
                    (Some(place), Owner::Type { name, .. }) => *name == place,
                };
                if fits {
                    candidates.push((is_own, item.with(&file)));
                }
            });
            if place.is_none() && !candidates.is_empty() {
                break;
            }
        }
        if candidates.iter().any(|(is_own, _)| *is_own) {
            candidates.retain(|(is_own, _)| *is_own);
        }
        match candidates.len() {
            1 => candidates.pop().map(|(_, function)| function),
            _ => None,
        }
    }
    /// The functions with which a type implements a trait of Ash, in the order in which they were written.
    pub(super) fn implementation(&self, from: &Rc<File>, type_: &str) -> Vec<Function> {
        /// What only describes the type.
        const OTHERS: [&str; 15] = [
            "name",
            "opts",
            "init",
            "describe",
            "supports",
            "check_type",
            "requires_original_data",
            "temporal_safe",
            "nested",
            "as_any",
            "load",
            "select",
            "type_",
            "constraints",
            "verify",
        ];
        for file in self.having(from, &format!("for {type_}")) {
            let mut found = vec![];
            visit(&file.items, None, &mut |owner, item| {
                let name = item.signature.ident.to_string();
                let is_one = matches!(owner, Owner::Type { name, is_trait: true } if name == type_);
                let says_something = !OTHERS.contains(&name.as_str())
                    && !name.starts_with("is_")
                    && !name.starts_with("has_");
                if is_one && says_something {
                    found.push(item.with(&file));
                }
            });
            // The same once more, for a single statement.
            if found.iter().any(|function| !function.name.starts_with("atomic")) {
                found.retain(|function| !function.name.starts_with("atomic"));
            }
            if !found.is_empty() {
                return found;
            }
        }
        vec![]
    }
    /// The text of `const SQL: &str = "SELECT .."`, or of the file that it includes.
    pub(super) fn text(&self, from: &Rc<File>, name: &str) -> Option<String> {
        self.having(from, &format!(" {name}: "))
            .into_iter()
            .find_map(|file| constant(&file.items, name).and_then(|expr| literal(expr, &file)))
    }
    /// Whether something is `static PAYMENTS: LazyLock<Remote>`, or a function that returns a `&Remote`.
    pub(super) fn is_of_type(&self, from: &Rc<File>, path: &[String], type_: &str) -> bool {
        let [name] = path else { return false };
        let is_static = |file: Rc<File>| {
            static_type(&file.items, name).is_some_and(|found| mentions(found, type_))
        };
        self.having(from, &format!("static {name}: ")).into_iter().any(is_static)
            || self.function(from, path).is_some_and(|function| match &function.signature.output {
                ReturnType::Type(_, found) => mentions(found, type_),
                ReturnType::Default => false,
            })
    }
}

/// What a function is a part of.
enum Owner<'a> {
    Module(Option<&'a str>),
    Type { name: &'a str, is_trait: bool },
}
struct Found<'a> {
    signature: &'a Signature,
    block: &'a Block,
    attributes: &'a [Attribute],
}
impl Found<'_> {
    fn with(&self, file: &Rc<File>) -> Function {
        Function {
            file: file.clone(),
            name: self.signature.ident.to_string(),
            about: first_line(self.attributes),
            signature: self.signature.clone(),
            block: self.block.clone(),
        }
    }
}
fn visit(items: &[Item], module: Option<&str>, f: &mut dyn FnMut(Owner<'_>, Found<'_>)) {
    for item in items {
        match item {
            Item::Fn(function) => f(
                Owner::Module(module),
                Found {
                    signature: &function.sig,
                    block: &function.block,
                    attributes: &function.attrs,
                },
            ),
            Item::Mod(inner) => {
                if let Some((_, items)) = &inner.content {
                    visit(items, Some(&inner.ident.to_string()), f);
                }
            }
            Item::Impl(implementation) => {
                let Type::Path(path) = &*implementation.self_ty else { continue };
                let Some(name) = path.path.segments.last().map(|last| last.ident.to_string())
                else {
                    continue;
                };
                for item in &implementation.items {
                    let ImplItem::Fn(function) = item else { continue };
                    let is_trait = implementation.trait_.is_some();
                    f(
                        Owner::Type { name: &name, is_trait },
                        Found {
                            signature: &function.sig,
                            block: &function.block,
                            attributes: &function.attrs,
                        },
                    );
                }
            }
            _ => {}
        }
    }
}
fn static_type<'a>(items: &'a [Item], name: &str) -> Option<&'a Type> {
    items.iter().find_map(|item| match item {
        Item::Static(constant) if constant.ident == name => Some(&*constant.ty),
        Item::Mod(inner) => static_type(&inner.content.as_ref()?.1, name),
        _ => None,
    })
}
/// Whether a type is another one, a reference to it, or something like `LazyLock` with it inside.
fn mentions(type_: &Type, name: &str) -> bool {
    match type_ {
        Type::Reference(inner) => mentions(&inner.elem, name),
        Type::Path(path) => path.path.segments.iter().any(|segment| {
            segment.ident == name
                || matches!(&segment.arguments, PathArguments::AngleBracketed(inner)
                if inner.args.iter().any(|arg| {
                    matches!(arg, GenericArgument::Type(type_) if mentions(type_, name))
                }))
        }),
        _ => false,
    }
}
fn constant<'a>(items: &'a [Item], name: &str) -> Option<&'a Expr> {
    items.iter().find_map(|item| match item {
        Item::Const(constant) if constant.ident == name => Some(&*constant.expr),
        Item::Static(constant) if constant.ident == name => Some(&*constant.expr),
        Item::Mod(inner) => constant(&inner.content.as_ref()?.1, name),
        _ => None,
    })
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
fn first_line(attributes: &[Attribute]) -> Option<String> {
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
