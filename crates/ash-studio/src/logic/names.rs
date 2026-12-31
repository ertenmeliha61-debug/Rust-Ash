//! What a name in the code means, as the compiler sees it: the modules, the imports with their new names, and the types
//! that have a method.
//!
//! A name that two things have is never taken for the first one that was found. Then the page says which ones it can be.

use super::cfg::{attributes_of, is_left_out};
use super::source::{Defines, File, InnerItems, Program, Sources, first_line, is_of_ash};
use super::types::Type;
use proc_macro2::{TokenStream, TokenTree};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use syn::{
    Block, Expr, GenericParam, Generics, ImplItem, Item, ItemImpl, ItemTrait, Signature, Stmt,
    TraitItem, TypeParamBound, UseTree, Visibility, WherePredicate,
};

/// Something that a module defines.
#[derive(Clone)]
pub(super) struct Place {
    pub program: Rc<Program>,
    pub module: Vec<String>,
    pub name: String,
}
impl PartialEq for Place {
    fn eq(&self, other: &Place) -> bool {
        self.name == other.name && self.module == other.module && self.program == other.program
    }
}

/// Where some code is, which decides what its names mean.
#[derive(Clone)]
pub(super) struct Scope {
    pub program: Rc<Program>,
    pub module: Vec<String>,
    /// What `Self` is.
    pub own: Option<Type>,
    /// What is known about the parameters for types.
    pub generics: Rc<HashMap<String, Type>>,
    /// The imports in the blocks around the code, the innermost last.
    pub imports: Rc<Vec<Import>>,
    /// The functions in these blocks.
    pub functions: Rc<Vec<Function>>,
    pub constants: Rc<Vec<Constant>>,
    /// `type Fast = Purse;` in a block, and `Self::Output` for the `type Output = Purse;` of an `impl`
    pub aliases: Rc<Vec<(String, Rc<syn::Type>)>>,
}
/// A `static` or `const`.
#[derive(Clone)]
pub(super) struct Constant {
    pub name: String,
    pub file: Rc<File>,
    /// Where it was written.
    pub scope: Scope,
    pub type_: Rc<syn::Type>,
    pub expr: Rc<Expr>,
}
impl Scope {
    pub fn new(program: Rc<Program>, module: Vec<String>) -> Scope {
        Scope {
            program,
            module,
            own: None,
            generics: Rc::default(),
            imports: Rc::default(),
            functions: Rc::default(),
            constants: Rc::default(),
            aliases: Rc::default(),
        }
    }
    fn of(place: &Place) -> Scope {
        Scope::new(place.program.clone(), place.module.clone())
    }
    fn at(file: &File, module: &[String]) -> Scope {
        Scope::new(file.program.clone(), module.to_vec())
    }
}

/// `use a::b as c`. Without a name, it is `use a::b::*`.
#[derive(Clone)]
pub(super) struct Import {
    path: Vec<String>,
    name: Option<String>,
    /// Whether others that import everything from the module get it as well.
    is_public: bool,
}
fn imports(item: &syn::ItemUse) -> Vec<Import> {
    fn add(tree: &UseTree, path: &mut Vec<String>, found: &mut Vec<(Vec<String>, Option<String>)>) {
        match tree {
            UseTree::Path(inner) => {
                path.push(inner.ident.to_string());
                add(&inner.tree, path, found);
                path.pop();
            }
            // `use shop::{self}`
            UseTree::Name(name) if name.ident == "self" => {
                found.push((path.clone(), path.last().cloned()));
            }
            UseTree::Name(name) => {
                let name = name.ident.to_string();
                found.push(([&path[..], std::slice::from_ref(&name)].concat(), Some(name)));
            }
            UseTree::Rename(renamed) => {
                let mut full = path.clone();
                full.extend(Some(renamed.ident.to_string()).filter(|name| name != "self"));
                found.push((full, Some(renamed.rename.to_string())));
            }
            UseTree::Glob(_) => found.push((path.clone(), None)),
            UseTree::Group(group) => group.items.iter().for_each(|tree| add(tree, path, found)),
        }
    }
    let mut path = Vec::from_iter(item.leading_colon.map(|_| OTHER_CRATE.to_owned()));
    let mut found = vec![];
    add(&item.tree, &mut path, &mut found);
    let is_public = !matches!(item.vis, Visibility::Inherited);
    found.into_iter().map(|(path, name)| Import { path, name, is_public }).collect()
}
/// What `::jiff::Timestamp` begins with: it is a crate, and not a module that has the same name.
const OTHER_CRATE: &str = "::";

/// What a function is a part of.
#[derive(Clone)]
pub(super) enum Owner {
    Module,
    Type {
        type_: Box<syn::Type>,
        generics: Generics,
        trait_: Option<Vec<String>>,
        /// `type Output = Till;`
        types: Vec<(String, syn::Type)>,
    },
    Trait {
        name: String,
        generics: Generics,
    },
}
#[derive(Clone)]
pub(super) struct Function {
    pub file: Rc<File>,
    pub name: String,
    pub about: Option<String>,
    pub signature: Rc<Signature>,
    /// Nothing for a method of a trait that has none.
    pub block: Option<Rc<Block>>,
    pub module: Vec<String>,
    pub owner: Rc<Owner>,
}
impl Function {
    pub fn line(&self) -> u32 {
        u32::try_from(self.signature.ident.span().start().line).unwrap_or_default()
    }
    /// Whether it can be called with so many arguments, with the value of a method.
    fn fits(&self, count: Option<usize>) -> bool {
        count.is_none_or(|count| count == self.signature.inputs.len())
    }
    /// Different for every function.
    pub fn id(&self) -> String {
        let column = self.signature.ident.span().start().column;
        format!("{}:{}:{column}", self.file.path.display(), self.line())
    }
    /// `Till::take_one` or `zeta::pay`, for people.
    pub fn title(&self) -> String {
        let owner = match &*self.owner {
            Owner::Module => self.module.last().cloned(),
            Owner::Type { type_, .. } => Some(last_name(type_)),
            Owner::Trait { name, .. } => Some(name.clone()),
        };
        owner.map_or_else(|| self.name.clone(), |owner| format!("{owner}::{}", self.name))
    }
}
/// `Till` for `&shop::Till<P>`.
pub(super) fn last_name(type_: &syn::Type) -> String {
    match type_ {
        syn::Type::Path(path) => {
            path.path.segments.last().map(|last| last.ident.to_string()).unwrap_or_default()
        }
        syn::Type::Reference(inner) => last_name(&inner.elem),
        syn::Type::Paren(inner) => last_name(&inner.elem),
        syn::Type::Group(inner) => last_name(&inner.elem),
        _ => String::new(),
    }
}

/// What was found for a name.
#[derive(Clone)]
pub(super) enum Found {
    One(Function),
    /// Only one of these is called, and the code does not say which.
    Several(Vec<Function>),
    /// The same, and a macro makes more of them.
    Open(Vec<Function>),
    /// The way there leads into the application, but there is nothing.
    Missing,
    /// Something of a type that is not known here.
    Unknown,
    /// Something of another crate, or that makes a value.
    Elsewhere,
}
impl Found {
    pub fn of(mut functions: Vec<Function>) -> Option<Found> {
        match functions.len() {
            0 => None,
            1 => functions.pop().map(Found::One),
            _ => Some(Found::Several(functions)),
        }
    }
}
/// Where a path leads.
#[derive(Clone)]
pub(super) enum Way {
    Module(Rc<Program>, Vec<String>),
    /// Something in a module, and the names after it: `take_one` in `shop::Till::take_one`.
    Item(Place, Vec<String>),
    /// There are several, and a condition decides that nobody knows here.
    Unclear,
    Missing,
    /// Another crate, with the whole path to it when an import says it.
    Elsewhere(Vec<String>),
}

/// Calls `f` for the items of a module, of those inside, and of those in the bodies of functions.
fn visit<'a>(file: &'a File, f: &mut dyn FnMut(&[String], &'a Item)) {
    fn each<'a>(
        items: &mut dyn Iterator<Item = &'a Item>,
        module: &mut Vec<String>,
        has_inner: bool,
        f: &mut dyn FnMut(&[String], &'a Item),
    ) {
        for item in items {
            match item {
                item if is_left_out(attributes_of(item)) => {}
                Item::Mod(inner) => {
                    if let Some((_, items)) = &inner.content {
                        module.push(inner.ident.to_string());
                        each(&mut items.iter(), module, has_inner, f);
                        module.pop();
                    }
                }
                item => {
                    f(module, item);
                    if has_inner {
                        each(&mut InnerItems::of(item).into_iter(), module, has_inner, f);
                    }
                }
            }
        }
    }
    let has_inner = file.inner_types.is_some();
    each(&mut file.items.iter(), &mut file.module.clone(), has_inner, f);
}
fn name_of(item: &Item) -> Option<&syn::Ident> {
    match item {
        Item::Fn(item) => Some(&item.sig.ident),
        Item::Struct(item) => Some(&item.ident),
        Item::Enum(item) => Some(&item.ident),
        Item::Union(item) => Some(&item.ident),
        Item::Trait(item) => Some(&item.ident),
        Item::Type(item) => Some(&item.ident),
        Item::Static(item) => Some(&item.ident),
        Item::Const(item) => Some(&item.ident),
        _ => None,
    }
}
/// Whether a macro such as `resource!` defines something with this name.
fn is_defined_by(item: &Item, name: &str) -> bool {
    let Item::Macro(call) = item else { return false };
    let tokens = call.mac.tokens.clone().into_iter();
    let words: Vec<String> = tokens
        .filter_map(|token| match token {
            TokenTree::Ident(ident) => Some(ident.to_string()),
            _ => None,
        })
        .collect();
    // `pub Order, domain: Sales`, where only the first one is new
    let first = words.iter().find(|word| *word != "pub");
    let is_item = |pair: &[String]| {
        let word = pair[0].as_str();
        matches!(word, "struct" | "enum" | "trait" | "fn" | "type" | "static") && pair[1] == name
    };
    call.ident.is_none()
        && (first.is_some_and(|first| first == name) || words.windows(2).any(is_item))
}
/// Whether tokens have these names one after the other, in any depth. What is in between does not matter for `loose` ones, as
/// long as it is before the next block.
fn has_words(tokens: TokenStream, wanted: &[&str], loose: bool) -> bool {
    let (mut next, mut is_there) = (0, false);
    for token in tokens {
        match token {
            TokenTree::Ident(ident) if ident == wanted[next] => {
                next += 1;
                if next == wanted.len() {
                    return true;
                }
            }
            TokenTree::Group(group) => {
                is_there |= has_words(group.stream(), wanted, loose);
                next = if loose && group.delimiter() != proc_macro2::Delimiter::Brace {
                    next
                } else {
                    0
                };
            }
            _ if loose => {}
            TokenTree::Ident(ident) => next = usize::from(ident == wanted[0]),
            _ => next = 0,
        }
    }
    is_there
}
fn free_function(file: &Rc<File>, module: &[String], function: &syn::ItemFn) -> Function {
    Function {
        file: file.clone(),
        name: function.sig.ident.to_string(),
        about: first_line(&function.attrs),
        signature: Rc::new(function.sig.clone()),
        block: Some(Rc::new((*function.block).clone())),
        module: module.to_vec(),
        owner: Rc::new(Owner::Module),
    }
}
fn methods_of_impl(
    file: &Rc<File>,
    module: &[String],
    own: &ItemImpl,
    name: Option<&str>,
) -> Vec<Function> {
    let owner = Rc::new(Owner::Type {
        type_: own.self_ty.clone(),
        generics: own.generics.clone(),
        trait_: own.trait_.as_ref().map(|(_, trait_, _)| names_of(trait_)),
        types: own
            .items
            .iter()
            .filter_map(|item| match item {
                ImplItem::Type(item) => Some((item.ident.to_string(), item.ty.clone())),
                _ => None,
            })
            .collect(),
    });
    let methods = own.items.iter().filter_map(|item| match item {
        ImplItem::Fn(function) if name.is_none_or(|name| function.sig.ident == name) => {
            Some(function)
        }
        _ => None,
    });
    let function = |function: &syn::ImplItemFn| Function {
        file: file.clone(),
        name: function.sig.ident.to_string(),
        about: first_line(&function.attrs),
        signature: Rc::new(function.sig.clone()),
        block: Some(Rc::new(function.block.clone())),
        module: module.to_vec(),
        owner: owner.clone(),
    };
    methods.map(function).collect()
}
fn methods_of_trait(
    file: &Rc<File>,
    module: &[String],
    own: &ItemTrait,
    name: &str,
) -> Option<Function> {
    let function = own.items.iter().find_map(|item| match item {
        TraitItem::Fn(function) if function.sig.ident == name => Some(function),
        _ => None,
    })?;
    Some(Function {
        file: file.clone(),
        name: name.to_owned(),
        about: first_line(&function.attrs),
        signature: Rc::new(function.sig.clone()),
        block: function.default.clone().map(Rc::new),
        module: module.to_vec(),
        owner: Rc::new(Owner::Trait {
            name: own.ident.to_string(),
            generics: own.generics.clone(),
        }),
    })
}

/// What is looked for in a module.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Wanted {
    /// Something that has a value, and not a module with the same name.
    is_value: bool,
    /// Only what others see: `use shop::*` does not give what is private in there.
    is_public: bool,
}
/// A name in a module of a program.
pub(super) type Step = (PathBuf, Vec<String>, String, Wanted);
/// What was looked up for the same question. Nothing for what is still being looked up, so that imports that lead in a circle
/// end, and so that no module is looked through twice.
type Seen = HashMap<Step, Option<Option<Way>>>;

fn is_public(item: &Item) -> bool {
    let visibility = match item {
        Item::Const(item) => &item.vis,
        Item::Enum(item) => &item.vis,
        Item::Fn(item) => &item.vis,
        Item::Mod(item) => &item.vis,
        Item::Static(item) => &item.vis,
        Item::Struct(item) => &item.vis,
        Item::Trait(item) => &item.vis,
        Item::Type(item) => &item.vis,
        Item::Union(item) => &item.vis,
        _ => return true,
    };
    !matches!(visibility, Visibility::Inherited)
}
impl Way {
    fn is_same(&self, other: &Way) -> bool {
        match (self, other) {
            (Way::Module(program, module), Way::Module(other, inner)) => {
                program == other && module == inner
            }
            (Way::Item(place, rest), Way::Item(other, names)) => place == other && rest == names,
            (Way::Elsewhere(path), Way::Elsewhere(other)) => path == other,
            (Way::Missing, Way::Missing) | (Way::Unclear, Way::Unclear) => true,
            _ => false,
        }
    }
}

impl Sources {
    /// Calls `f` with every item directly in a module that can be compiled.
    pub(super) fn with_items(
        &self,
        program: &Program,
        module: &[String],
        f: &mut dyn FnMut(&Rc<File>, &Item),
    ) {
        for file in self.files_of(program, module) {
            let mut modules = vec![&file.items];
            for name in &module[file.module.len()..] {
                let named = modules.into_iter().flatten().filter_map(|item| match item {
                    Item::Mod(own) if own.ident == name => {
                        Some((is_left_out(&own.attrs), &own.content.as_ref()?.1))
                    }
                    _ => None,
                });
                let named: Vec<_> = named.collect();
                // Whoever asks from inside of `#[cfg(test)]` is compiled.
                let is_any = named.iter().all(|(is_left_out, _)| *is_left_out);
                let named = named.into_iter().filter(|(is_left_out, _)| is_any || !is_left_out);
                modules = named.map(|(_, items)| items).collect();
            }
            let items = modules.into_iter().flatten();
            items.filter(|item| !is_left_out(attributes_of(item))).for_each(|item| f(&file, item));
        }
    }
    fn is_module(&self, program: &Program, module: &[String], is_public: bool) -> bool {
        let Some((name, parent)) = module.split_last() else { return true };
        let (mut is_there, mut is_seen) = (program.has_module(module), !is_public);
        if is_there && is_seen {
            return true;
        }
        self.with_items(program, parent, &mut |_, item| {
            if matches!(item, Item::Mod(inner) if inner.ident == name) {
                is_there = true;
                is_seen |= self::is_public(item);
            }
        });
        is_there && is_seen
    }
    /// What a module knows by a name.
    fn lookup(
        &self,
        program: &Rc<Program>,
        module: &[String],
        name: &str,
        wanted: Wanted,
        seen: &mut Seen,
    ) -> Option<Way> {
        let step: Step = (program.root.clone(), module.to_vec(), name.to_owned(), wanted);
        if let Some(known) = self.ways.borrow().get(&step) {
            return known.clone();
        }
        if let Some(known) = seen.get(&step) {
            return known.clone().flatten();
        }
        let is_first = seen.is_empty();
        seen.insert(step.clone(), None);
        let found = self.lookup_new(program, module, name, wanted, seen);
        seen.insert(step.clone(), Some(found.clone()));
        // In a circle, "nothing" is only an answer for the one who asks.
        if found.is_some() || is_first {
            self.ways.borrow_mut().insert(step, found.clone());
        }
        found
    }
    fn lookup_new(
        &self,
        program: &Rc<Program>,
        module: &[String],
        name: &str,
        wanted: Wanted,
        seen: &mut Seen,
    ) -> Option<Way> {
        let inner = [module, &[name.to_owned()]].concat();
        let as_module = self
            .is_module(program, &inner, wanted.is_public)
            .then(|| Way::Module(program.clone(), inner));
        if as_module.is_some() && !wanted.is_value {
            return as_module;
        }
        let (mut is_item, mut found) = (false, vec![]);
        self.with_items(program, module, &mut |file, item| {
            is_item |= file.inner_types.as_ref().is_some_and(|types| types.contains(name));
            match item {
                Item::Use(item) => found.extend(imports(item)),
                item => {
                    let is_it =
                        name_of(item).is_some_and(|own| own == name) || is_defined_by(item, name);
                    is_item |= is_it && (is_public(item) || !wanted.is_public);
                }
            }
        });
        if is_item {
            let place =
                Place { program: program.clone(), module: module.to_vec(), name: name.to_owned() };
            return Some(Way::Item(place, vec![]));
        }
        found.retain(|import| import.is_public || !wanted.is_public);
        self.imported(&found, program, module, name, wanted, seen).or(as_module)
    }
    fn imported(
        &self,
        imports: &[Import],
        program: &Rc<Program>,
        module: &[String],
        name: &str,
        wanted: Wanted,
        seen: &mut Seen,
    ) -> Option<Way> {
        // The last one is the innermost.
        let named = imports.iter().rev().filter(|import| import.name.as_deref() == Some(name));
        let is_value = wanted.is_value;
        let mut ways = named.map(|import| self.way(program, module, &import.path, is_value, seen));
        if let Some(first) = ways.next() {
            // The same name for a function and a type, or two variants of one thing
            let is_clear = ways.all(|other| other.is_same(&first));
            return Some(if is_clear { first } else { Way::Unclear });
        }
        drop(ways);
        imports.iter().filter(|import| import.name.is_none()).find_map(|import| {
            match self.way(program, module, &import.path, false, seen) {
                Way::Module(from, inner) => {
                    // `use super::*` also gives what is private.
                    let is_inside = from == *program && module.starts_with(&inner);
                    let wanted = Wanted { is_value, is_public: !is_inside };
                    self.lookup(&from, &inner, name, wanted, seen)
                }
                // `use Event::*`
                Way::Item(place, rest) if rest.is_empty() && self.has_variant(&place, name) => {
                    Some(Way::Item(place, vec![name.to_owned()]))
                }
                _ => None,
            }
        })
    }
    fn has_variant(&self, place: &Place, name: &str) -> bool {
        let mut is_there = false;
        self.with_items(&place.program, &place.module, &mut |_, item| {
            is_there |= matches!(item, Item::Enum(item) if item.ident == place.name.as_str()
                && item.variants.iter().any(|variant| variant.ident == name));
        });
        is_there
    }
    fn way(
        &self,
        program: &Rc<Program>,
        module: &[String],
        path: &[String],
        is_value: bool,
        seen: &mut Seen,
    ) -> Way {
        let Some((first, rest)) = path.split_first() else {
            return Way::Module(program.clone(), module.to_vec());
        };
        let library =
            |name: &str| self.library(program, name).map(|library| Way::Module(library, vec![]));
        let start = match first.as_str() {
            "crate" => Way::Module(program.clone(), vec![]),
            "self" => Way::Module(program.clone(), module.to_vec()),
            "super" => {
                Way::Module(program.clone(), module[..module.len().saturating_sub(1)].to_vec())
            }
            OTHER_CRATE => {
                let Some((name, rest)) = rest.split_first() else { return Way::Missing };
                return match library(name) {
                    Some(library) => self.go_on(library, rest, is_value, seen),
                    None => Way::Elsewhere(path[1..].to_vec()),
                };
            }
            name => {
                let wanted = Wanted { is_value: is_value && rest.is_empty(), is_public: false };
                match self.lookup(program, module, name, wanted, seen).or_else(|| library(name)) {
                    Some(way) => way,
                    None => return Way::Elsewhere(path.to_vec()),
                }
            }
        };
        self.go_on(start, rest, is_value, seen)
    }
    fn go_on(&self, mut way: Way, rest: &[String], is_value: bool, seen: &mut Seen) -> Way {
        for (index, name) in rest.iter().enumerate() {
            way = match way {
                Way::Module(program, module) if name == "super" => {
                    Way::Module(program, module[..module.len().saturating_sub(1)].to_vec())
                }
                Way::Module(program, module) => {
                    let is_value = is_value && index + 1 == rest.len();
                    let wanted = Wanted { is_value, is_public: false };
                    match self.lookup(&program, &module, name, wanted, seen) {
                        Some(way) => way,
                        None => return Way::Missing,
                    }
                }
                Way::Item(place, mut names) => {
                    names.extend_from_slice(&rest[index..]);
                    return Way::Item(place, names);
                }
                Way::Elsewhere(mut path) => {
                    path.extend_from_slice(&rest[index..]);
                    return Way::Elsewhere(path);
                }
                way @ (Way::Missing | Way::Unclear) => return way,
            };
        }
        way
    }
    /// Where a path in some code leads.
    pub(super) fn resolve(&self, scope: &Scope, path: &[String]) -> Way {
        self.resolve_as(scope, path, false)
    }
    /// The same for the name of a function or constant, which a module can have as well.
    pub(super) fn resolve_value(&self, scope: &Scope, path: &[String]) -> Way {
        self.resolve_as(scope, path, true)
    }
    fn resolve_as(&self, scope: &Scope, path: &[String], is_value: bool) -> Way {
        let Some((first, rest)) = path.split_first() else { return Way::Missing };
        let mut seen = HashMap::new();
        let (program, module) = (&scope.program, &scope.module);
        let is_plain = !matches!(first.as_str(), "crate" | "self" | "super" | OTHER_CRATE);
        let is_last = Wanted { is_value: is_value && rest.is_empty(), is_public: false };
        let near = is_plain
            .then(|| self.imported(&scope.imports, program, module, first, is_last, &mut seen))
            .flatten();
        match near {
            Some(way) => self.go_on(way, rest, is_value, &mut seen),
            None => self.way(program, module, path, is_value, &mut HashMap::new()),
        }
    }
    /// A path without the names that imports have given to it: `ash::read` for `read` after `use ash::read`.
    pub(super) fn full_path(&self, scope: &Scope, path: &[String]) -> Vec<String> {
        match self.resolve(scope, path) {
            Way::Elsewhere(path) => path,
            Way::Item(place, rest) => {
                let module = place.module.last().cloned();
                module.into_iter().chain([place.name]).chain(rest).collect()
            }
            _ => path.to_vec(),
        }
    }

    // --------------------------------------------------------------------------------- Functions

    /// The function that a path calls: `refund`, `checkout::refund`, `Till::take_one` or `Self::refund`. With the number of the
    /// arguments, when it is known.
    pub(super) fn function(&self, scope: &Scope, path: &[String], count: Option<usize>) -> Found {
        if let [name] = path
            && let Some(own) = scope.functions.iter().rev().find(|function| function.name == *name)
        {
            return Found::One(own.clone());
        }
        let of_type = path.first().and_then(|first| self.type_in_scope(scope, first));
        match (of_type, path) {
            (Some(type_), [_, name]) => {
                let nothing = if type_.is_foreign() { Found::Elsewhere } else { Found::Unknown };
                return self.method(&type_, name, count).unwrap_or(nothing);
            }
            // `P::Gateway::charge()`
            (Some(_), [_, _, ..]) => return Found::Unknown,
            _ => {}
        }
        let (place, rest) = match self.resolve_value(scope, path) {
            Way::Item(place, rest) => (place, rest),
            Way::Missing => return Found::Missing,
            Way::Unclear => return Found::Unknown,
            Way::Elsewhere(_) if self.has_no_origin(scope, path) => return Found::Missing,
            // `UserId::forget_all()`, when a macro has made the type
            Way::Elsewhere(found) if found == path && self.is_unknown_type(scope, &path[0]) => {
                return Found::Unknown;
            }
            Way::Module(..) | Way::Elsewhere(_) => return Found::Elsewhere,
        };
        match &rest[..] {
            [] => {
                let mut functions = vec![];
                self.with_items(&place.program, &place.module, &mut |file, item| {
                    if let Item::Fn(function) = item
                        && function.sig.ident == place.name.as_str()
                    {
                        functions.push(free_function(file, &place.module, function));
                    }
                });
                // `function!(charge);` has made it.
                let is_type = place.name.starts_with(char::is_uppercase);
                let nothing = if is_type { Found::Elsewhere } else { Found::Missing };
                Found::of(functions).unwrap_or(nothing)
            }
            [name] => {
                let type_ = self.type_of_place(&place, vec![]);
                let nothing = if type_.is_foreign() { Found::Elsewhere } else { Found::Unknown };
                self.method(&type_, name, count).unwrap_or(nothing)
            }
            _ => Found::Elsewhere,
        }
    }
    /// `Self`, a parameter for types, or another name that only a function has for one.
    pub(super) fn type_in_scope(&self, scope: &Scope, name: &str) -> Option<Type> {
        if name == "Self" {
            return scope.own.clone();
        }
        let of_block = || {
            let (_, type_) = scope.aliases.iter().rev().find(|(own, _)| own == name)?;
            // It can not be the name of itself.
            let aliases = scope.aliases.iter().filter(|(own, _)| own != name).cloned().collect();
            Some(self.type_(&Scope { aliases: Rc::new(aliases), ..scope.clone() }, type_))
        };
        scope.generics.get(name).cloned().or_else(of_block)
    }
    /// Whether a function has a name that nothing defines and nothing imports, as far as the code says it. A macro has made it
    /// then, and it is a part of the application.
    fn has_no_origin(&self, scope: &Scope, path: &[String]) -> bool {
        let [name] = path else { return false };
        let is_usual = name == "drop" || name.starts_with(char::is_uppercase);
        if is_usual
            || !matches!(self.resolve_value(scope, path), Way::Elsewhere(found) if found == path)
        {
            return false;
        }
        !self.imports_everything(scope)
    }
    /// Whether `use other::*` can give a name that nobody knows here. It is known what the prelude of Ash has.
    fn imports_everything(&self, scope: &Scope) -> bool {
        let mut found = scope.imports.to_vec();
        self.with_items(&scope.program, &scope.module, &mut |_, item| {
            if let Item::Use(item) = item {
                found.extend(imports(item));
            }
        });
        let can_have_it = |import: &Import| match self.resolve(scope, &import.path) {
            Way::Elsewhere(path) => {
                path.first().is_some_and(|name| !is_of_ash(name) && name != "std" && name != "core")
            }
            _ => false,
        };
        found.iter().filter(|import| import.name.is_none()).any(can_have_it)
    }
    /// Whether nothing says where the name of a type comes from. Then it can be one of the application.
    pub(super) fn is_unknown_type(&self, scope: &Scope, name: &str) -> bool {
        /// The preludes of Rust and Ash.
        const KNOWN: [&str; 58] = [
            "Action",
            "ActionInput",
            "AsMut",
            "AsRef",
            "AshError",
            "Atom",
            "Box",
            "BulkResult",
            "Changeset",
            "Clone",
            "Context",
            "Copy",
            "Default",
            "Domain",
            "DomainModule",
            "DoubleEndedIterator",
            "Drop",
            "Eq",
            "Err",
            "ErrorClass",
            "ErrorKind",
            "Ets",
            "ExactSizeIterator",
            "Expr",
            "Extend",
            "Filter",
            "Fn",
            "FnMut",
            "FnOnce",
            "From",
            "FromIterator",
            "Inline",
            "Into",
            "IntoIterator",
            "Iterator",
            "Keyword",
            "LoadStatement",
            "Map",
            "None",
            "Ok",
            "Option",
            "Opts",
            "Ord",
            "PolicyAuthorizer",
            "PubSub",
            "Query",
            "ReactorModule",
            "Record",
            "Resource",
            "ResourceModule",
            "Result",
            "Some",
            "String",
            "SubjectRef",
            "ToOwned",
            "ToString",
            "Type",
            "TypeRef",
        ];
        let is_known =
            matches!(name, "Value" | "Vec" | "TryFrom" | "TryInto" | "Send" | "Sync" | "Self")
                || KNOWN.contains(&name)
                || !name.starts_with(char::is_uppercase);
        let path = [name.to_owned()];
        !is_known && matches!(self.resolve(scope, &path), Way::Elsewhere(found) if found == path)
    }
    /// The function whose name is at a line of a file.
    pub(super) fn function_at(&self, path: &Path, line: u32) -> Option<Function> {
        let file = self.read(path)?;
        let mut found = None;
        visit(&file, &mut |module, item| {
            let functions = match item {
                Item::Fn(function) => vec![free_function(&file, module, function)],
                Item::Impl(own) => methods_of_impl(&file, module, own, None),
                Item::Trait(own) => {
                    let names = own.items.iter().filter_map(|item| match item {
                        TraitItem::Fn(function) => Some(function.sig.ident.to_string()),
                        _ => None,
                    });
                    names.filter_map(|name| methods_of_trait(&file, module, own, &name)).collect()
                }
                _ => vec![],
            };
            found = found.take().or_else(|| functions.into_iter().find(|own| own.line() == line));
        });
        found
    }
    /// All functions of types and traits with a name that a call could mean. The value of a method is one of the arguments.
    pub(super) fn methods_named(
        &self,
        program: &Rc<Program>,
        name: &str,
        count: Option<usize>,
    ) -> Vec<Function> {
        let mut found = vec![];
        let programs = self.programs(program);
        for file in programs.iter().flat_map(|one| self.having(one, Defines::Function(name))) {
            visit(&file, &mut |module, item| match item {
                Item::Impl(own) => {
                    let is_usual =
                        own.trait_.as_ref().is_some_and(|(_, trait_, _)| is_usual(trait_));
                    if !is_usual {
                        found.extend(methods_of_impl(&file, module, own, Some(name)));
                    }
                }
                Item::Trait(own) => {
                    let method = methods_of_trait(&file, module, own, name);
                    found.extend(method.filter(|method| method.block.is_some()));
                }
                _ => {}
            });
        }
        found.retain(|function| function.fits(count));
        found
    }
    /// The functions of a trait of the standard library that types of the application have: `fmt` of `Display`. With the type,
    /// when it is known.
    pub(super) fn usual_methods(
        &self,
        program: &Rc<Program>,
        type_: Option<&Type>,
        (trait_, name): (&str, &str),
    ) -> Vec<Function> {
        let mut found = vec![];
        let programs = self.programs(program);
        for file in
            programs.iter().flat_map(|one| self.having(one, Defines::Implementation(trait_)))
        {
            visit(&file, &mut |module, item| {
                let Item::Impl(own) = item else { return };
                let is_it = own.trait_.as_ref().is_some_and(|(_, path, _)| {
                    path.segments.last().is_some_and(|last| last.ident == trait_)
                });
                let is_of_type = || {
                    let own = self.type_of_impl(&Scope::at(&file, module), own);
                    type_.is_none_or(|type_| type_.is_same(&own))
                };
                if is_it && is_of_type() {
                    found.extend(methods_of_impl(&file, module, own, Some(name)));
                }
            });
        }
        found
    }
    /// The types of all fields of a type, also of those in the variants of an `enum`.
    pub(super) fn fields_of(&self, place: &Place) -> Vec<Type> {
        let mut found = vec![];
        let scope = Scope::of(place);
        self.with_items(&place.program, &place.module, &mut |_, item| match item {
            Item::Struct(item) if item.ident == place.name.as_str() => {
                found.extend(item.fields.iter().map(|field| self.type_(&scope, &field.ty)));
            }
            Item::Enum(item) if item.ident == place.name.as_str() => {
                let fields = item.variants.iter().flat_map(|variant| &variant.fields);
                found.extend(fields.map(|field| self.type_(&scope, &field.ty)));
            }
            _ => {}
        });
        found
    }
    /// The functions that a type has for traits of other crates, which can call them when they get such a value or make one. Not
    /// those that run where the code says so in another way.
    pub(super) fn functions_for_others(&self, type_: &Type) -> Vec<Function> {
        const OTHERS: [&str; 13] = [
            "AsMut",
            "AsRef",
            "Borrow",
            "BorrowMut",
            "Clone",
            "Deref",
            "DerefMut",
            "Drop",
            "From",
            "Into",
            "ToOwned",
            "TryFrom",
            "TryInto",
        ];
        let Type::Own(place, _) = type_ else { return vec![] };
        let key =
            (place.program.root.clone(), format!("{}::{}", place.module.join("::"), place.name));
        if let Some(known) = self.for_others.borrow().get(&key) {
            return known.clone();
        }
        let mut found = vec![];
        self.each_implementation(place, &mut |file, module, own| {
            let Some((_, trait_, _)) = &own.trait_ else { return };
            let trait_ = names_of(trait_);
            let is_left_out = trait_.last().is_some_and(|last| OTHERS.contains(&last.as_str()));
            let way = self.resolve(&Scope::at(file, module), &trait_);
            if !is_left_out && matches!(way, Way::Elsewhere(_)) {
                found.extend(methods_of_impl(file, module, own, None));
            }
        });
        self.for_others.borrow_mut().insert(key, found.clone());
        found
    }
    /// What macros of the application contain that can make a function, for a type when it is known.
    pub(super) fn macros_with(
        &self,
        program: &Rc<Program>,
        name: &str,
        type_: Option<&Place>,
    ) -> Vec<(Scope, TokenStream)> {
        let mut found = vec![];
        let programs = self.programs(program);
        for file in programs.iter().flat_map(|one| self.having(one, Defines::Function(name))) {
            visit(&file, &mut |module, item| {
                if let Item::Macro(own) = item
                    && has_words(own.mac.tokens.clone(), &["fn", name], false)
                {
                    found.push((Scope::at(&file, module), own.mac.tokens.clone()));
                }
            });
        }
        let Some(type_) = type_ else { return found };
        // `getters!(Till { balance });`, next to the type
        self.with_items(&type_.program, &type_.module, &mut |file, item| {
            let Item::Macro(call) = item else { return };
            let Some(macro_) = call.mac.path.segments.last() else { return };
            let has_type = has_words(call.mac.tokens.clone(), &[&type_.name], true);
            if call.ident.is_none() && has_type {
                let rules = self.rules(&file.program, &macro_.ident.to_string());
                found.extend(rules.into_iter().flatten());
            }
        });
        found
    }
    /// The method of a type. `None` when it has none of this name, as far as the code says it.
    pub(super) fn method(&self, type_: &Type, name: &str, count: Option<usize>) -> Option<Found> {
        let Type::Own(place, _) = type_.behind() else {
            return self.method_of(type_, name, count, &mut vec![]);
        };
        // Long chains of calls ask for the same ones again and again.
        let module = place.module.join("::");
        let key =
            (place.program.root.clone(), format!("{module}::{}.{name}/{count:?}", place.name));
        if let Some(known) = self.methods.borrow().get(&key) {
            return known.clone();
        }
        let found = self.method_of(type_, name, count, &mut vec![]);
        self.methods.borrow_mut().insert(key, found.clone());
        found
    }
    fn method_of(
        &self,
        type_: &Type,
        name: &str,
        count: Option<usize>,
        seen: &mut Vec<Place>,
    ) -> Option<Found> {
        match type_ {
            Type::Own(place, _) => {
                // `Deref` can lead in a circle.
                if seen.contains(place) {
                    return None;
                }
                seen.push(place.clone());
                let (mut own, mut of_traits, mut traits) = (vec![], vec![], vec![]);
                let mut behind = None;
                self.each_implementation(place, &mut |file, module, one| {
                    let mut methods = methods_of_impl(file, module, one, Some(name));
                    methods.retain(|method| method.fits(count));
                    let scope = Scope::at(file, module);
                    match &one.trait_ {
                        None => own.extend(methods),
                        Some((_, trait_, _)) => {
                            let trait_ = names_of(trait_);
                            if trait_.last().is_some_and(|last| last == "Deref") {
                                let target = one.items.iter().find_map(|item| match item {
                                    ImplItem::Type(item) if item.ident == "Target" => {
                                        Some(&item.ty)
                                    }
                                    _ => None,
                                });
                                behind = target.map(|target| self.type_(&scope, target));
                            }
                            if methods.is_empty() {
                                traits.push((scope, trait_));
                            }
                            of_traits.extend(methods);
                        }
                    }
                });
                let usual = |(scope, path): &(Scope, Vec<String>)| {
                    let method = self.trait_method(scope, path, name)?;
                    (method.block.is_some() && method.fits(count)).then_some(method)
                };
                Found::of(own)
                    .or_else(|| Found::of(of_traits))
                    .or_else(|| Found::of(traits.iter().filter_map(usual).collect()))
                    .or_else(|| self.method_of(&behind?, name, count, seen))
            }
            Type::Trait(traits) => traits.iter().find_map(|(scope, path)| {
                let Way::Item(place, _) = self.resolve(scope, path) else {
                    // A trait of another crate, which types of the application can have
                    let (found, is_open) = self.implementations(scope, path, name);
                    return if is_open { Some(Found::Open(found)) } else { Found::of(found) };
                };
                if seen.contains(&place) {
                    return None;
                }
                seen.push(place.clone());
                let Some(default) = self.trait_method(scope, path, name) else {
                    let parents = self.supertraits(&place);
                    return self.method_of(&Type::Trait(parents), name, count, seen);
                };
                let (found, is_open) = self.implementations(scope, path, name);
                match Found::of(found.clone()) {
                    _ if is_open => Some(Found::Open(found)),
                    Some(found) => Some(found),
                    None if default.block.is_some() => Some(Found::One(default)),
                    None => Some(Found::Missing),
                }
            }),
            // `Box<Till>`, or `State<Till>` of a web framework
            Type::Other(outer, inner) if super::types::is_pointer(outer) => {
                inner.first().and_then(|inner| self.method_of(inner, name, count, seen))
            }
            _ => None,
        }
    }
    pub(super) fn has_deref(&self, type_: &Type) -> bool {
        let Type::Own(place, _) = type_ else { return false };
        let mut has_it = false;
        self.each_implementation(place, &mut |_, _, own| {
            let is_deref =
                |path: &syn::Path| path.segments.last().is_some_and(|last| last.ident == "Deref");
            has_it |= own.trait_.as_ref().is_some_and(|(_, path, _)| is_deref(path));
        });
        has_it
    }
    fn supertraits(&self, place: &Place) -> Vec<(Scope, Vec<String>)> {
        let mut found = vec![];
        self.with_items(&place.program, &place.module, &mut |_, item| {
            if let Item::Trait(own) = item
                && own.ident == place.name.as_str()
            {
                let paths = own.supertraits.iter().filter_map(|bound| match bound {
                    TypeParamBound::Trait(bound) => Some(names_of(&bound.path)),
                    _ => None,
                });
                found.extend(paths.map(|path| (Scope::of(place), path)));
            }
        });
        found
    }
    fn trait_method(&self, scope: &Scope, path: &[String], name: &str) -> Option<Function> {
        let Way::Item(place, _) = self.resolve(scope, path) else { return None };
        let mut found = None;
        self.with_items(&place.program, &place.module, &mut |file, item| {
            if let Item::Trait(own) = item
                && own.ident == place.name.as_str()
            {
                found = found.take().or_else(|| methods_of_trait(file, &place.module, own, name));
            }
        });
        found
    }
    /// The methods with which the types of the application implement a trait, and whether a macro makes more of them.
    fn implementations(&self, scope: &Scope, path: &[String], name: &str) -> (Vec<Function>, bool) {
        let wanted = self.resolve(scope, path);
        let last = match &wanted {
            Way::Item(place, _) => Some(&place.name),
            Way::Elsewhere(path) => path.last(),
            _ => path.last(),
        };
        let Some(last) = last else { return (vec![], false) };
        let (mut found, mut is_open) = (vec![], false);
        for file in self.files_with_implementation(&scope.program, last) {
            visit(&file, &mut |module, item| {
                if let Item::Macro(own) = item {
                    is_open |= has_words(own.mac.tokens.clone(), &["impl", last, "for"], true);
                }
                let Item::Impl(own) = item else { return };
                let Some((_, trait_, _)) = &own.trait_ else { return };
                let (trait_, scope) = (names_of(trait_), Scope::at(&file, module));
                let is_it = match (&wanted, self.resolve(&scope, &trait_)) {
                    (Way::Item(wanted, _), Way::Item(own, _)) => *wanted == own,
                    (Way::Elsewhere(_), Way::Elsewhere(own)) => own.last() == Some(last),
                    _ => false,
                };
                if is_it {
                    let methods = methods_of_impl(&file, module, own, Some(name));
                    let is_default = methods.is_empty();
                    found.extend(methods);
                    let default =
                        is_default.then(|| self.trait_method(&scope, &trait_, name)).flatten();
                    found.extend(default.filter(|default| default.block.is_some()));
                }
            });
        }
        // Several types can use what the trait does itself.
        let mut seen = vec![];
        found.retain(|function| {
            let id = function.id();
            let is_new = !seen.contains(&id);
            seen.push(id);
            is_new
        });
        (found, is_open)
    }
    /// The files that implement a trait, or something for a type, by whatever name they have for it.
    fn files_with_implementation(&self, near: &Rc<Program>, name: &str) -> Vec<Rc<File>> {
        let mut found: Vec<Rc<File>> = vec![];
        for program in self.programs(near) {
            for name in program.names_for(name) {
                for file in self.having(&program, Defines::Implementation(&name)) {
                    if !found.iter().any(|other| other.path == file.path) {
                        found.push(file);
                    }
                }
            }
        }
        found
    }
    fn each_implementation(
        &self,
        place: &Place,
        f: &mut dyn FnMut(&Rc<File>, &[String], &ItemImpl),
    ) {
        for file in self.files_with_implementation(&place.program, &place.name) {
            visit(&file, &mut |module, item| {
                let Item::Impl(own) = item else { return };
                let type_ = self.type_of_impl(&Scope::at(&file, module), own);
                if matches!(type_, Type::Own(own, _) if own == *place) {
                    f(&file, module, own);
                }
            });
        }
    }
    /// Whether `resource!` or another macro of Ash defines it. Ash knows what its functions do.
    pub(super) fn is_made_by_ash(&self, place: &Place) -> bool {
        const MACROS: [&str; 8] = [
            "domain",
            "enum_type",
            "new_type",
            "reactor",
            "resource",
            "resource_fragment",
            "signals",
            "typed_struct",
        ];
        let mut is_it = false;
        self.with_items(&place.program, &place.module, &mut |_, item| {
            is_it |= is_defined_by(item, &place.name)
                && matches!(item, Item::Macro(call) if call.mac.path.segments.last()
                    .is_some_and(|last| MACROS.contains(&last.ident.to_string().as_str())));
        });
        is_it
    }
    /// The type that an `impl` is for.
    fn type_of_impl(&self, scope: &Scope, own: &ItemImpl) -> Type {
        let mut generics = HashMap::new();
        self.add_generics(scope, &own.generics, &mut generics);
        self.type_(&Scope { generics: Rc::new(generics), ..scope.clone() }, &own.self_ty)
    }
    /// The types that implement a trait of the application. A parameter such as `T` is what is asked of it.
    fn types_of_trait(&self, wanted: &Place) -> Vec<Type> {
        let mut found = vec![];
        for file in self.files_with_implementation(&wanted.program, &wanted.name) {
            visit(&file, &mut |module, item| {
                let Item::Impl(own) = item else { return };
                let Some((_, trait_, _)) = &own.trait_ else { return };
                let scope = Scope::at(&file, module);
                let way = self.resolve(&scope, &names_of(trait_));
                if matches!(way, Way::Item(place, _) if place == *wanted) {
                    found.push(self.type_of_impl(&scope, own));
                }
            });
        }
        found
    }
    /// Whether a value of a type has a function. Nothing when the code does not say it.
    pub(super) fn fits(&self, function: &Function, type_: &Type) -> Option<bool> {
        let scope = Scope::at(&function.file, &function.module);
        match &*function.owner {
            Owner::Type { type_: own, generics, .. } => {
                let mut known = HashMap::new();
                self.add_generics(&scope, generics, &mut known);
                let own = self.type_(&Scope { generics: Rc::new(known), ..scope }, own);
                self.is_for(&own, type_, 0)
            }
            // What the trait does itself, for all types that have it
            Owner::Trait { name, .. } => match self.resolve(&scope, std::slice::from_ref(name)) {
                Way::Item(place, _) => self.has_trait(type_, &place, 0),
                _ => None,
            },
            Owner::Module => Some(false),
        }
    }
    fn has_trait(&self, type_: &Type, trait_: &Place, depth: usize) -> Option<bool> {
        let types = self.types_of_trait(trait_);
        let mut answers = types.iter().map(|own| self.is_for(own, type_, depth + 1));
        let mut is_certain = true;
        let is_there = answers.any(|answer| {
            is_certain &= answer.is_some();
            answer == Some(true)
        });
        if is_there { Some(true) } else { is_certain.then_some(false) }
    }
    /// Whether an `impl` for the first type is one for the second one, or for what that points to.
    fn is_for(&self, own: &Type, type_: &Type, depth: usize) -> Option<bool> {
        /// `impl<T: A> B for T` and `impl<T: B> A for T` ask for each other.
        const MAX_DEPTH: usize = 6;
        if depth > MAX_DEPTH {
            return None;
        }
        let is_it = match (own, type_) {
            (_, Type::Unknown) => None,
            (Type::Trait(bounds), _) => {
                let mut whole = Some(true);
                for (scope, path) in bounds {
                    let one = match self.resolve(scope, path) {
                        Way::Item(place, _) => self.has_trait(type_, &place, depth + 1),
                        _ => None,
                    };
                    whole = match (whole, one) {
                        (Some(false), _) | (_, Some(false)) => Some(false),
                        (Some(true), Some(true)) => Some(true),
                        _ => None,
                    };
                }
                whole
            }
            // `impl<T> Audit for T`
            (Type::Other(name, _), _) if name.is_empty() => Some(true),
            (Type::Own(own, _), Type::Own(other, _)) => Some(own == other),
            (Type::Own(..), _) | (_, Type::Own(..)) => type_.is_certain().then_some(false),
            (Type::Other(_, inner), Type::Other(_, given)) => match own.is_named_like(type_) {
                Some(true) => {
                    // `impl<R: Repo> Repo for Arc<R>`
                    let mut parts = inner.iter().zip(given).map(|(own, given)| match own {
                        Type::Trait(_) => self.is_for(own, given, depth + 1),
                        _ => Some(true),
                    });
                    parts.find(|part| *part != Some(true)).unwrap_or(Some(true))
                }
                other => other,
            },
            _ => type_.is_certain().then_some(false),
        };
        let behind = type_.behind();
        match is_it {
            Some(false) if !std::ptr::eq(behind, type_) => self.is_for(own, behind, depth + 1),
            is_it => is_it,
        }
    }
    /// The function of a trait for one type: `Purse::withdraw(&till)` or `<Till as Purse>::withdraw(&till)`, also when the type
    /// has a method with the same name.
    pub(super) fn method_of_trait(
        &self,
        scope: &Scope,
        path: &[String],
        type_: &Type,
        name: &str,
    ) -> Option<Found> {
        let Way::Item(place, _) = self.resolve(scope, path) else { return None };
        if !matches!(self.type_of_place(&place, vec![]), Type::Trait(_)) {
            return None;
        }
        let default = self.trait_method(scope, path, name)?;
        let (mut found, is_open) = self.implementations(scope, path, name);
        let is_own = |function: &Function| {
            matches!(&*function.owner, Owner::Type { .. })
                && self.fits(function, type_) == Some(true)
        };
        if let Some(own) = found.iter().find(|function| is_own(function)) {
            return Some(Found::One(own.clone()));
        }
        found.retain(|function| self.fits(function, type_) != Some(false));
        Some(match found.len() {
            1 if !is_open => return found.pop().map(Found::One),
            0 if !is_open && default.block.is_some() => Found::One(default),
            0 if !is_open => Found::Missing,
            _ if is_open => Found::Open(found),
            _ => Found::Several(found),
        })
    }

    // ------------------------------------------------------------------------------------- Types

    /// The functions with which a type implements a trait of Ash, in the order in which they were written. The type has the
    /// name that Rust gives it, `shop::till::Pay`. The second part is whether it is a type of the application.
    pub(super) fn implementation(
        &self,
        from: &Rc<File>,
        type_: &str,
    ) -> (Vec<Vec<Function>>, bool) {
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
        let type_ = type_.split('<').next().unwrap_or(type_);
        let path: Vec<&str> = type_.split("::").flat_map(|part| part.split('.')).collect();
        let Some((name, module)) = path.split_last() else { return (vec![], false) };
        let library = module.first().and_then(|first| self.library(&from.program, first));
        let programs = std::iter::once(from.program.clone()).chain(library);
        let mut types: Vec<(Vec<String>, Vec<Function>)> = vec![];
        let mut is_there = false;
        for program in programs {
            for file in self.having(&program, Defines::Implementation(name)) {
                visit(&file, &mut |place, item| {
                    let Item::Impl(own) = item else { return };
                    let Some((_, trait_, _)) = &own.trait_ else { return };
                    if last_name(&own.self_ty) != *name || is_usual(trait_) {
                        return;
                    }
                    is_there = true;
                    let scope = Scope::new(file.program.clone(), place.to_vec());
                    let home = match self.type_(&scope, &own.self_ty) {
                        Type::Own(place, _) => place.module,
                        _ => place.to_vec(),
                    };
                    let mut found = methods_of_impl(&file, place, own, None);
                    found.retain(|function| {
                        !OTHERS.contains(&function.name.as_str())
                            && !function.name.starts_with("is_")
                            && !function.name.starts_with("has_")
                    });
                    match types.iter_mut().find(|(other, _)| *other == home) {
                        Some((_, functions)) => functions.extend(found),
                        None => types.push((home, found)),
                    }
                });
            }
        }
        // The first name is that of the crate.
        let is_it = |home: &[String]| module.get(1..).is_some_and(|module| home == module);
        if types.iter().any(|(home, _)| is_it(home)) {
            types.retain(|(home, _)| is_it(home));
        }
        let mut found: Vec<Vec<Function>> =
            types.into_iter().map(|(_, functions)| functions).collect();
        for functions in &mut found {
            // The same once more, for a single statement.
            if functions.iter().any(|function| !function.name.starts_with("atomic")) {
                functions.retain(|function| !function.name.starts_with("atomic"));
            }
        }
        found.retain(|functions| !functions.is_empty());
        (found, is_there)
    }

    /// Whether a name that Rust gives to a type begins with a crate of the application.
    pub(super) fn is_of_application(&self, from: &File, type_: &str) -> bool {
        let Some((first, _)) = type_.split_once("::") else { return false };
        let name = |path: &std::path::Path| {
            let name = path.file_stem().map(|name| name.to_string_lossy().replace('-', "_"));
            name.is_some_and(|name| name == first)
        };
        name(&from.program.root) || self.library(&from.program, first).is_some()
    }

    /// What is in the body of a function: its parameters for types, and what `Self` is.
    pub(super) fn scope_of(&self, function: &Function) -> Scope {
        let mut scope = Scope::new(function.file.program.clone(), function.module.clone());
        let mut generics = HashMap::new();
        match &*function.owner {
            Owner::Module => {}
            Owner::Type { type_, generics: own, types, .. } => {
                self.add_generics(&scope, own, &mut generics);
                scope.generics = Rc::new(generics.clone());
                scope.own = Some(self.type_(&scope, type_));
                let named = |(name, type_): &(String, syn::Type)| {
                    (format!("Self::{name}"), Rc::new(type_.clone()))
                };
                scope.aliases = Rc::new(types.iter().map(named).collect());
            }
            Owner::Trait { name, generics: own } => {
                self.add_generics(&scope, own, &mut generics);
                scope.own = Some(Type::Trait(vec![(scope.clone(), vec![name.clone()])]));
            }
        }
        self.add_generics(&scope, &function.signature.generics, &mut generics);
        scope.generics = Rc::new(generics);
        scope
    }
    pub(super) fn add_generics(
        &self,
        scope: &Scope,
        generics: &Generics,
        to: &mut HashMap<String, Type>,
    ) {
        let params = || {
            generics.params.iter().filter_map(|param| match param {
                GenericParam::Type(param) => Some(param),
                _ => None,
            })
        };
        // `I: Iterator<Item = T>` can be before `T: Closes`.
        for _ in 0..2 {
            let known = [&*scope.generics, &*to].into_iter().flatten();
            let known = known.map(|(name, type_)| (name.clone(), type_.clone())).collect();
            let scope = Scope { generics: Rc::new(known), ..scope.clone() };
            for param in params() {
                let mut bounds: Vec<&TypeParamBound> = param.bounds.iter().collect();
                let conditions = generics.where_clause.iter().flat_map(|clause| &clause.predicates);
                for condition in conditions {
                    if let WherePredicate::Type(condition) = condition
                        && param.ident == last_name(&condition.bounded_ty)
                    {
                        bounds.extend(&condition.bounds);
                    }
                }
                to.insert(param.ident.to_string(), self.type_of_bounds(&scope, bounds));
            }
        }
    }
    /// The imports, functions and constants of a block.
    pub(super) fn enter(&self, scope: &mut Scope, block: &Block, file: Option<&Rc<File>>) {
        let (mut found, mut functions, mut constants) = (vec![], vec![], vec![]);
        let mut aliases = vec![];
        let outer = scope.clone();
        for statement in &block.stmts {
            let Stmt::Item(item) = statement else { continue };
            match item {
                item if is_left_out(attributes_of(item)) => {}
                Item::Use(item) => found.extend(imports(item)),
                Item::Type(item) => {
                    aliases.push((item.ident.to_string(), Rc::new((*item.ty).clone())));
                }
                Item::Fn(function) => {
                    functions.extend(file.map(|file| free_function(file, &scope.module, function)));
                }
                item => constants.extend(file.and_then(|file| constant(item, file, &outer))),
            }
        }
        if !found.is_empty() {
            scope.imports = Rc::new([&scope.imports[..], &found[..]].concat());
        }
        if !functions.is_empty() {
            scope.functions = Rc::new([&scope.functions[..], &functions[..]].concat());
        }
        if !aliases.is_empty() {
            scope.aliases = Rc::new([&scope.aliases[..], &aliases[..]].concat());
        }
        if !constants.is_empty() {
            scope.constants = Rc::new([&scope.constants[..], &constants[..]].concat());
        }
    }

    // ----------------------------------------------------------------------- Constants and macros

    /// The constants that a path can mean. There are several when each type has its own, as in `T::TABLE`.
    pub(super) fn constants(&self, scope: &Scope, path: &[String]) -> Vec<Constant> {
        if let [name] = path
            && let Some(own) = scope.constants.iter().rev().find(|constant| constant.name == *name)
        {
            return vec![own.clone()];
        }
        let of_type = path.first().and_then(|first| self.type_in_scope(scope, first));
        if let (Some(type_), [_, name]) = (of_type, path) {
            return self.constants_of(&type_, name);
        }
        let Way::Item(place, rest) = self.resolve_value(scope, path) else { return vec![] };
        if let [name] = &rest[..] {
            return self.constants_of(&self.type_of_place(&place, vec![]), name);
        }
        let mut found = vec![];
        self.with_items(&place.program, &place.module, &mut |file, item| {
            let own = constant(item, file, &Scope::of(&place)).into_iter();
            let own = own.chain(thread_locals(item, file, &Scope::of(&place)));
            found.extend(own.filter(|own| own.name == place.name));
        });
        found
    }
    /// `const TABLE: &str = ..` in an `impl`, or in a trait.
    fn constants_of(&self, type_: &Type, name: &str) -> Vec<Constant> {
        let of_impl = |file: &Rc<File>, module: &[String], own: &ItemImpl| {
            own.items.iter().find_map(|item| match item {
                ImplItem::Const(item) if item.ident == name => Some(Constant {
                    name: name.to_owned(),
                    file: file.clone(),
                    scope: Scope { own: Some(type_.clone()), ..Scope::at(file, module) },
                    type_: Rc::new(item.ty.clone()),
                    expr: Rc::new(item.expr.clone()),
                }),
                _ => None,
            })
        };
        let of_trait = |scope: &Scope, path: &[String]| {
            let Way::Item(place, _) = self.resolve(scope, path) else { return None };
            let mut found = None;
            self.with_items(&place.program, &place.module, &mut |file, item| {
                let Item::Trait(own) = item else { return };
                if own.ident != place.name.as_str() {
                    return;
                }
                found = own.items.iter().find_map(|item| match item {
                    TraitItem::Const(item) if item.ident == name => Some(Constant {
                        name: name.to_owned(),
                        file: file.clone(),
                        scope: Scope { own: Some(type_.clone()), ..Scope::of(&place) },
                        type_: Rc::new(item.ty.clone()),
                        expr: Rc::new(item.default.clone()?.1),
                    }),
                    _ => None,
                });
            });
            found
        };
        match type_ {
            Type::Own(place, _) => {
                let (mut found, mut traits) = (vec![], vec![]);
                self.each_implementation(place, &mut |file, module, own| {
                    found.extend(of_impl(file, module, own));
                    let path = own.trait_.as_ref().map(|(_, trait_, _)| names_of(trait_));
                    traits.extend(path.map(|path| (Scope::at(file, module), path)));
                });
                if found.is_empty() {
                    found.extend(traits.iter().filter_map(|(scope, path)| of_trait(scope, path)));
                }
                found
            }
            Type::Trait(traits) => {
                let mut found = vec![];
                for (scope, path) in traits {
                    found.extend(of_trait(scope, path));
                    let Way::Item(wanted, _) = self.resolve(scope, path) else { continue };
                    for file in self.files_with_implementation(&scope.program, &wanted.name) {
                        visit(&file, &mut |module, item| {
                            let Item::Impl(own) = item else { return };
                            let Some((_, trait_, _)) = &own.trait_ else { return };
                            let way = self.resolve(&Scope::at(&file, module), &names_of(trait_));
                            if matches!(way, Way::Item(place, _) if place == wanted) {
                                found.extend(of_impl(&file, module, own));
                            }
                        });
                    }
                }
                found
            }
            _ => vec![],
        }
    }
    /// What the rules of a macro of the application contain. `None` when it is not one.
    pub(super) fn rules(
        &self,
        program: &Rc<Program>,
        name: &str,
    ) -> Option<Vec<(Scope, TokenStream)>> {
        let mut found = vec![];
        for file in self.having(program, Defines::Macro(name)) {
            visit(&file, &mut |module, item| {
                if let Item::Macro(own) = item
                    && own.ident.as_ref().is_some_and(|ident| ident == name)
                {
                    let scope = Scope::new(file.program.clone(), module.to_vec());
                    found.push((scope, own.mac.tokens.clone()));
                }
            });
        }
        (!found.is_empty()).then_some(found)
    }
}
fn constant(item: &Item, file: &Rc<File>, scope: &Scope) -> Option<Constant> {
    let (name, type_, expr) = match item {
        Item::Const(item) => (&item.ident, &item.ty, &item.expr),
        Item::Static(item) => (&item.ident, &item.ty, &item.expr),
        _ => return None,
    };
    Some(Constant {
        name: name.to_string(),
        file: file.clone(),
        scope: scope.clone(),
        type_: Rc::new((**type_).clone()),
        expr: Rc::new((**expr).clone()),
    })
}
fn with_end(tokens: &TokenStream) -> TokenStream {
    let end = TokenTree::from(proc_macro2::Punct::new(';', proc_macro2::Spacing::Alone));
    tokens.clone().into_iter().chain([end]).collect()
}
/// `thread_local! { static LEDGER: Ledger = open_ledger(); }`
fn thread_locals(item: &Item, file: &Rc<File>, scope: &Scope) -> Vec<Constant> {
    let Item::Macro(call) = item else { return vec![] };
    if call.mac.path.segments.last().is_none_or(|last| last.ident != "thread_local") {
        return vec![];
    }
    let tokens = &call.mac.tokens;
    // The last one does not need the semicolon.
    let parsed = syn::parse2::<syn::File>(tokens.clone())
        .or_else(|_| syn::parse2::<syn::File>(with_end(tokens)));
    let items = parsed.map(|parsed| parsed.items).unwrap_or_default();
    items.iter().filter_map(|item| constant(item, file, scope)).collect()
}
pub(super) fn names_of(path: &syn::Path) -> Vec<String> {
    let start = path.leading_colon.map(|_| OTHER_CRATE.to_owned());
    start.into_iter().chain(path.segments.iter().map(|segment| segment.ident.to_string())).collect()
}
/// The traits of the standard library that many types have. Nobody calls their methods to get something done.
fn is_usual(path: &syn::Path) -> bool {
    const USUAL: [&str; 24] = [
        "Display",
        "Debug",
        "Clone",
        "Default",
        "From",
        "TryFrom",
        "Into",
        "AsRef",
        "Borrow",
        "Deref",
        "DerefMut",
        "PartialEq",
        "PartialOrd",
        "Ord",
        "Eq",
        "Hash",
        "Iterator",
        "IntoIterator",
        "FromStr",
        "Serialize",
        "Deserialize",
        "Error",
        "Index",
        "ToSql",
    ];
    path.segments.last().is_some_and(|last| USUAL.contains(&last.ident.to_string().as_str()))
}
