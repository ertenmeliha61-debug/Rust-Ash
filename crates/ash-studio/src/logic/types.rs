//! What is known about the type of a value, as far as it helps to find the methods of the application.
//!
//! This is not the type checker of Rust. It follows what is written down: the types of parameters, fields, constants and
//! results. For everything else the type is `Unknown`, and then the page says that it does not know what is called.

use super::names::{Constant, Function, Place, Scope, Way, names_of};
use super::source::Sources;
use std::collections::HashMap;
use std::rc::Rc;
use syn::{Expr, Fields, GenericArgument, Item, PathArguments, ReturnType, TypeParamBound};

#[derive(Clone, Default)]
pub(super) enum Type {
    /// It could be one of the application.
    #[default]
    Unknown,
    /// One of the application, with its parameters.
    Own(Place, Vec<Type>),
    /// Whatever implements these traits, which are named in a scope.
    Trait(Vec<(Scope, Vec<String>)>),
    /// One of another crate, with its parameters.
    Other(String, Vec<Type>),
    Tuple(Vec<Type>),
    /// Something that can be called.
    Function,
}
/// Types of other crates have no name here when only Rust knows it.
const NO_NAME: &str = "";
/// What a closure in a definition gets, which has a type of Ash.
const OF_ASH: &str = "ash";
const NUMBER: &str = "number";

impl Type {
    /// Something of another crate, as far as one can see. What Rust has found out itself can still be another type.
    pub fn other() -> Type {
        Type::named(NO_NAME)
    }
    /// Something of another crate for sure.
    pub fn foreign() -> Type {
        Type::named("_")
    }
    pub fn of_ash() -> Type {
        Type::named(OF_ASH)
    }
    pub fn number() -> Type {
        Type::named(NUMBER)
    }
    pub fn named(name: &str) -> Type {
        Type::Other(name.to_owned(), vec![])
    }
    /// What `HashMap::new()` gives. Only Rust knows what is in it.
    pub fn new_of(name: &str) -> Type {
        let unknown = if is_container(name) { vec![Type::Unknown; 2] } else { vec![] };
        Type::Other(name.to_owned(), unknown)
    }
    pub fn wrapped(name: &str, inner: Type) -> Type {
        Type::Other(name.to_owned(), vec![inner])
    }
    /// Whether it is certain that a method of it is not one that the application has written for this type.
    pub fn is_foreign(&self) -> bool {
        match self {
            Type::Other(name, inner) => {
                let is_behind =
                    || is_pointer(name) && !inner.is_empty() && self.behind().is_foreign();
                name != NO_NAME && (is_container(name) || !self.may_be_own() || is_behind())
            }
            Type::Tuple(_) | Type::Function => true,
            Type::Unknown | Type::Own(..) | Type::Trait(_) => false,
        }
    }
    /// Whether something of the application could come out of it.
    pub fn may_be_own(&self) -> bool {
        match self {
            Type::Unknown | Type::Own(..) | Type::Trait(_) | Type::Function => true,
            Type::Other(_, inner) | Type::Tuple(inner) => inner.iter().any(Type::may_be_own),
        }
    }
    /// Whether two types are the same, without a look at their parameters.
    pub fn is_same(&self, other: &Type) -> bool {
        const NUMBERS: [&str; 16] = [
            NUMBER, "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128",
            "usize", "f32", "f64", "bool",
        ];
        match (self, other) {
            (Type::Own(own, _), Type::Own(other, _)) => own == other,
            (Type::Other(own, _), Type::Other(other, _)) => {
                let is_number = |name: &String| NUMBERS.contains(&name.as_str());
                own == other
                    || own == OF_ASH
                    || own == "String" && other == "str"
                    || is_number(own) && is_number(other) && (own == NUMBER || other == NUMBER)
            }
            _ => false,
        }
    }
    /// Whether it is only known that another crate has made it.
    pub fn is_from_elsewhere(&self) -> bool {
        matches!(self, Type::Other(name, _) if name == NO_NAME)
    }
    /// Whether it is written down what it is.
    pub fn is_certain(&self) -> bool {
        match self {
            Type::Other(name, _) => name != NO_NAME,
            Type::Unknown | Type::Trait(_) => false,
            _ => true,
        }
    }
    /// Whether it is another name for the same type of other crates. Nothing when only these crates know it.
    pub fn is_named_like(&self, other: &Type) -> Option<bool> {
        let is_known = |type_: &Type| match type_ {
            Type::Other(name, _) => {
                is_container(name)
                    || is_pointer(name)
                    || type_.is_same(&Type::number())
                    || matches!(name.as_str(), "String" | "str" | "Uuid" | "PathBuf" | "Duration")
            }
            _ => true,
        };
        if other.is_same(self) {
            return Some(true);
        }
        // `PgPool` is `Pool<Postgres>`.
        (is_known(self) || is_known(other)).then_some(false).filter(|_| other.is_certain())
    }
    /// Whether a method for the other type can be called on this one, maybe through a reference like `Arc`.
    pub fn is_like(&self, other: &Type) -> bool {
        self.is_same(other) || self.behind().is_same(other)
    }
    /// A parameter of the type.
    pub fn parameter(&self, index: usize) -> Type {
        match self {
            Type::Other(name, inner) => {
                inner.get(index).cloned().unwrap_or_else(|| match name.as_str() {
                    NO_NAME => Type::other(),
                    name if is_container(name) && inner.is_empty() => Type::Unknown,
                    _ if inner.is_empty() => Type::foreign(),
                    _ => Type::other(),
                })
            }
            _ => Type::Unknown,
        }
    }
    /// The type with what is known about the parts that are only written as `_`.
    pub fn filled(self, given: &Type) -> Type {
        let all = |parts: Vec<Type>, given: &[Type]| match parts.len() == given.len() {
            true => parts.into_iter().zip(given).map(|(part, given)| part.filled(given)).collect(),
            false => parts,
        };
        match (self, given) {
            (Type::Unknown, given) => given.clone(),
            (Type::Tuple(parts), Type::Tuple(given)) => Type::Tuple(all(parts, given)),
            (Type::Other(name, parts), Type::Other(_, given)) => {
                Type::Other(name, all(parts, given))
            }
            (type_, _) => type_,
        }
    }
    /// What it points to, however often: `Till` for `Arc<Box<Till>>`.
    pub fn behind(&self) -> &Type {
        let mut type_ = self;
        while let Type::Other(name, inner) = type_
            && let Some(first) = inner.first().filter(|_| is_pointer(name))
        {
            type_ = first;
        }
        type_
    }
    /// What is in an `Option` or `Result`, also behind a pointer: `self.till.lock().unwrap().as_ref()`.
    pub fn unwrapped(&self) -> Type {
        match self.behind() {
            behind @ Type::Other(name, _) if name == "Option" || name == "Result" => {
                behind.parameter(0)
            }
            _ => self.parameter(0),
        }
    }
    /// What `self[index]` is.
    pub fn indexed(&self) -> Type {
        let behind = self.behind();
        match behind {
            Type::Other(name, _) => behind.parameter(usize::from(is_map(name))),
            _ => Type::Unknown,
        }
    }
    /// What a loop over it gets.
    pub fn element(&self) -> Type {
        let behind = self.behind();
        match behind {
            Type::Other(name, inner) if is_map(name) && inner.len() == 2 => {
                Type::Tuple(inner.clone())
            }
            Type::Other(name, _) if is_container(name) || !behind.may_be_own() => {
                behind.parameter(0)
            }
            _ => Type::Unknown,
        }
    }
    pub fn part(&self, index: usize) -> Type {
        match self {
            Type::Tuple(parts) => parts.get(index).cloned().unwrap_or_default(),
            Type::Other(name, _) if name == NO_NAME => Type::other(),
            Type::Other(..) if !self.may_be_own() => Type::foreign(),
            _ => Type::Unknown,
        }
    }
    /// What the closure gets that is one of the arguments of a method.
    pub fn inputs_of(&self, method: &str, index: usize, first: impl Fn() -> Type) -> Vec<Type> {
        let element = || self.element();
        match method {
            "map_err" | "or_else" | "unwrap_or_else" | "inspect_err" | "is_err_and" => {
                vec![self.parameter(1)]
            }
            "map_or_else" if index == 0 => vec![self.parameter(1)],
            "fold" | "try_fold" => vec![first(), element()],
            "scan" => vec![Type::Unknown, element()],
            "sort_by" | "sort_unstable_by" | "max_by" | "min_by" | "reduce" | "dedup_by"
            | "is_sorted_by" => vec![element(), element()],
            "retain" | "retain_mut" => match element() {
                Type::Tuple(parts) => parts,
                element => vec![element],
            },
            _ => vec![element()],
        }
    }
    /// What a method of the standard library returns. `None` for a method that is not known.
    pub fn after(&self, method: &str) -> Option<Type> {
        let Type::Other(name, _) = self else { return None };
        let option = |inner: Type| Type::wrapped("Option", inner);
        let result = |inner: Type| Type::Other("Result".to_owned(), vec![inner, Type::Unknown]);
        let guard = || Some(Type::wrapped("Guard", self.parameter(0)));
        match (name.as_str(), method) {
            (
                "Mutex" | "RwLock" | "FairMutex" | "ReentrantMutex",
                "lock" | "read" | "write" | "try_lock" | "try_read" | "try_write" | "get_mut"
                | "into_inner" | "blocking_lock" | "blocking_read" | "blocking_write"
                | "lock_owned" | "read_owned" | "write_owned",
            )
            | ("RefCell", "borrow" | "borrow_mut" | "get_mut" | "try_borrow" | "try_borrow_mut")
            | ("OnceCell" | "OnceLock", "get_or_init" | "get_or_try_init")
            | (
                "Entry",
                "or_insert" | "or_insert_with" | "or_default" | "or_insert_with_key"
                | "insert_entry",
            ) => return guard(),
            ("RefCell" | "Cell", "take" | "replace" | "into_inner" | "get") => {
                return Some(self.parameter(0));
            }
            ("OnceCell" | "OnceLock", "get" | "get_mut" | "take" | "into_inner") => {
                return Some(option(self.parameter(0)));
            }
            ("Weak", "upgrade") => return Some(option(self.parameter(0))),
            ("Option", "get_or_insert_with" | "get_or_insert" | "insert") => {
                return Some(self.parameter(0));
            }
            ("Receiver" | "UnboundedReceiver", "recv" | "try_recv" | "recv_timeout") => {
                return Some(result(self.parameter(0)));
            }
            // The lock of the standard library is in a `Result`, and that of others is not.
            ("Guard", "unwrap" | "expect" | "unwrap_or_else" | "ok" | "map_err" | "context") => {
                return Some(self.clone());
            }
            ("str", "to_owned") => return Some(Type::named("String")),
            (_, "clone" | "by_ref" | "to_owned") => return Some(self.clone()),
            // `Rc<RefCell<Till>>`, and `as_ref` for the `Option` in a guard
            (name, _) if is_pointer(name) => {
                let is_same = matches!(method, "as_ref" | "as_mut" | "borrow" | "deref");
                let behind = self.behind();
                return match behind.after(method) {
                    None if is_same => Some(self.clone()),
                    known => known,
                };
            }
            (_, "as_ref" | "as_mut" | "borrow") => return Some(self.clone()),
            _ => {}
        }
        let is_map = is_map(name);
        let value = || self.parameter(usize::from(is_map));
        let item = || if is_map { self.element() } else { self.parameter(0) };
        let several = |inner: Type| Type::wrapped("Iter", inner);
        let list = |inner: Type| Type::wrapped("Vec", inner);
        Some(match method {
            "unwrap" | "expect" | "unwrap_or" | "unwrap_or_else" | "unwrap_or_default" => {
                self.parameter(0)
            }
            "unwrap_err" | "expect_err" => self.parameter(1),
            "ok_or" | "ok_or_else" | "map_err" | "context" | "with_context" => {
                result(self.parameter(0))
            }
            "ok" => option(self.parameter(0)),
            "err" => option(self.parameter(1)),
            "as_deref" | "as_deref_mut" | "cloned" | "copied" | "or" | "or_else" | "filter"
            | "take" | "iter" | "iter_mut" | "into_iter" | "drain" | "rev" | "skip" | "step_by"
            | "to_vec" | "chain" | "inspect" | "inspect_err" | "take_while" | "skip_while"
            | "peekable" | "fuse" | "cycle" | "and_modify" | "as_slice" | "as_mut_slice"
            | "into_boxed_slice" | "into_vec" | "split_off" | "into_sorted_vec" => self.clone(),
            "chunks" | "chunks_exact" | "chunks_mut" | "windows" | "rchunks" | "chunk_by" => {
                several(list(item()))
            }
            "flatten" => match item() {
                inner @ Type::Other(..) => several(inner.element()),
                _ => Type::Unknown,
            },
            "partition" => Type::Tuple(vec![list(item()), list(item())]),
            "unzip" => Type::Tuple(vec![list(item().part(0)), list(item().part(1))]),
            "entry" => Type::wrapped("Entry", value()),
            "keys" | "into_keys" => several(self.parameter(0)),
            "values" | "values_mut" | "into_values" => several(value()),
            "get" | "get_mut" | "remove" | "insert" if is_map => option(value()),
            "remove" | "swap_remove" => self.parameter(0),
            "split_first" | "split_last" => option(Type::Tuple(vec![item(), list(item())])),
            "split_at" => Type::Tuple(vec![list(item()), list(item())]),
            "first" | "last" | "next" | "pop" | "get" | "get_mut" | "find" | "nth"
            | "pop_front" | "pop_back" | "front" | "back" | "peek" | "min_by_key"
            | "max_by_key" | "last_mut" | "first_mut" | "next_back" | "max" | "min" | "max_by"
            | "min_by" | "reduce" | "first_key_value" | "last_key_value" | "pop_first"
            | "pop_last" | "get_key_value" => option(item()),
            "enumerate" => several(Type::Tuple(vec![Type::number(), item()])),
            "len" | "is_empty" | "is_some" | "is_none" | "is_ok" | "is_err" | "contains"
            | "contains_key" | "count" => Type::number(),
            "to_string" => Type::named("String"),
            _ => return None,
        })
    }
}
fn is_map(name: &str) -> bool {
    matches!(name, "HashMap" | "BTreeMap" | "IndexMap" | "DashMap" | "FxHashMap" | "AHashMap")
}
/// Types that have the methods of what is in them.
pub(super) fn is_pointer(name: &str) -> bool {
    const POINTERS: [&str; 22] = [
        "Arc",
        "Box",
        "Cow",
        "Data",
        "Extension",
        "Form",
        "Guard",
        "Json",
        "LazyCell",
        "LazyLock",
        "ManuallyDrop",
        "MappedMutexGuard",
        "MutexGuard",
        "Path",
        "Pin",
        "Query",
        "Rc",
        "Ref",
        "RefMut",
        "RwLockReadGuard",
        "RwLockWriteGuard",
        "State",
    ];
    POINTERS.contains(&name)
}
/// Types whose methods are never those of what is in them.
pub(super) fn is_container(name: &str) -> bool {
    const CONTAINERS: [&str; 24] = [
        "BTreeSet",
        "BinaryHeap",
        "Cell",
        "Entry",
        "HashSet",
        "IndexSet",
        "Iter",
        "JoinHandle",
        "JoinSet",
        "Mutex",
        "OnceCell",
        "OnceLock",
        "Option",
        "PhantomData",
        "Receiver",
        "RefCell",
        "Result",
        "RwLock",
        "Sender",
        "SyncSender",
        "UnboundedSender",
        "Vec",
        "VecDeque",
        "Weak",
    ];
    CONTAINERS.contains(&name) || is_map(name)
}

impl Sources {
    pub(super) fn type_(&self, scope: &Scope, type_: &syn::Type) -> Type {
        match type_ {
            syn::Type::Reference(inner) => self.type_(scope, &inner.elem),
            syn::Type::Paren(inner) => self.type_(scope, &inner.elem),
            syn::Type::Group(inner) => self.type_(scope, &inner.elem),
            syn::Type::Slice(inner) => Type::wrapped("Vec", self.type_(scope, &inner.elem)),
            syn::Type::Array(inner) => Type::wrapped("Vec", self.type_(scope, &inner.elem)),
            syn::Type::Tuple(items) => {
                Type::Tuple(items.elems.iter().map(|item| self.type_(scope, item)).collect())
            }
            syn::Type::BareFn(_) => Type::Function,
            syn::Type::TraitObject(object) => {
                self.type_of_bounds(scope, object.bounds.iter().collect())
            }
            syn::Type::ImplTrait(object) => {
                self.type_of_bounds(scope, object.bounds.iter().collect())
            }
            // `<T as Trait>::Output`
            syn::Type::Path(path) if path.qself.is_some() => Type::Unknown,
            syn::Type::Path(path) => self.type_of_path(scope, &path.path),
            _ => Type::Unknown,
        }
    }
    fn type_of_path(&self, scope: &Scope, path: &syn::Path) -> Type {
        let names = names_of(path);
        let known = names.first().and_then(|name| self.type_in_scope(scope, name));
        match (known, &names[..]) {
            (Some(known), [_]) => return known,
            // `Self::Output`, `T::Item`
            (Some(_), names) => {
                return self.type_in_scope(scope, &names.join("::")).unwrap_or_default();
            }
            (None, [name]) if name == "Self" || self.is_unknown_type(scope, name) => {
                return Type::Unknown;
            }
            _ => {}
        }
        let arguments = path.segments.last().map(|last| &last.arguments);
        let parameters = match arguments {
            Some(PathArguments::AngleBracketed(inner)) => inner
                .args
                .iter()
                .filter_map(|argument| match argument {
                    GenericArgument::Type(type_) => Some(self.type_(scope, type_)),
                    _ => None,
                })
                .collect(),
            _ => vec![],
        };
        match self.resolve(scope, &names) {
            Way::Item(place, rest) if rest.is_empty() => self.type_of_place(&place, parameters),
            Way::Item(..) | Way::Missing | Way::Unclear | Way::Module(..) => Type::Unknown,
            Way::Elsewhere(path) => {
                let name = path.last().cloned().unwrap_or_default();
                let mut parameters = parameters;
                // `Result<Till>` of Ash and of others always has the same error.
                if name == "Result" && parameters.len() == 1 {
                    let is_of_ash = path.len() == 1 || path[0] == "ash";
                    parameters.push(Type::named(if is_of_ash { "AshError" } else { "Error" }));
                }
                // `Box<dyn Fn(&Event)>` is called like a function.
                match parameters.first() {
                    Some(Type::Function) if is_pointer(&name) => Type::Function,
                    _ => Type::Other(name, parameters),
                }
            }
        }
    }
    /// The type that is defined somewhere, or what stands behind a name for another one.
    pub(super) fn type_of_place(&self, place: &Place, parameters: Vec<Type>) -> Type {
        let (mut aliases, mut is_trait) = (vec![], false);
        self.with_items(&place.program, &place.module, &mut |_, item| match item {
            Item::Type(item) if item.ident == place.name.as_str() => aliases.push(item.clone()),
            Item::Trait(item) if item.ident == place.name.as_str() => is_trait = true,
            _ => {}
        });
        let scope = Scope::new(place.program.clone(), place.module.clone());
        if is_trait {
            return Type::Trait(vec![(scope, vec![place.name.clone()])]);
        }
        if aliases.is_empty() {
            return Type::Own(place.clone(), parameters);
        }
        // Two variants of a program can be the names of each other.
        let names = || format!("type {}::{}", place.module.join("::"), place.name);
        self.once(names(), || {
            let mut types = aliases.iter().map(|alias| {
                let given = |(index, param): (usize, &syn::TypeParam)| {
                    let usual = || Some(self.type_(&scope, param.default.as_ref()?));
                    let type_ = parameters.get(index).cloned().or_else(usual);
                    (param.ident.to_string(), type_.unwrap_or_default())
                };
                let generics = alias.generics.type_params().enumerate().map(given).collect();
                self.type_(&Scope { generics: Rc::new(generics), ..scope.clone() }, &alias.ty)
            });
            let first = types.next()?;
            types.all(|other| other.is_same(&first)).then_some(first)
        })
        .unwrap_or_default()
    }
    /// Asks a question about names, but not again while it is being answered.
    fn once<T>(&self, name: String, answer: impl FnOnce() -> Option<T>) -> Option<T> {
        if self.asked.borrow().contains(&name) {
            return None;
        }
        self.asked.borrow_mut().push(name);
        let found = answer();
        self.asked.borrow_mut().pop();
        found
    }
    pub(super) fn type_of_bounds(&self, scope: &Scope, bounds: Vec<&TypeParamBound>) -> Type {
        const ONLY_MARKS: [&str; 8] =
            ["Send", "Sync", "Sized", "Unpin", "Copy", "Clone", "Debug", "Default"];
        let mut traits = vec![];
        for bound in bounds {
            let TypeParamBound::Trait(bound) = bound else { continue };
            let names = names_of(&bound.path);
            match names.last().map(String::as_str).unwrap_or_default() {
                "Fn" | "FnMut" | "FnOnce" => return Type::Function,
                // `impl Future<Output = Till>`, `impl Iterator<Item = Till>`
                "Future" | "IntoFuture" => return self.associated(scope, &bound.path),
                "Iterator" | "IntoIterator" | "Stream" => {
                    return Type::wrapped("Iter", self.associated(scope, &bound.path));
                }
                name if ONLY_MARKS.contains(&name) => {}
                _ => traits.push((scope.clone(), names)),
            }
        }
        // Without a trait, there is no method to call.
        if traits.is_empty() { Type::other() } else { Type::Trait(traits) }
    }
    fn associated(&self, scope: &Scope, path: &syn::Path) -> Type {
        let Some(PathArguments::AngleBracketed(inner)) =
            path.segments.last().map(|last| &last.arguments)
        else {
            return Type::Unknown;
        };
        let found = inner.args.iter().find_map(|argument| match argument {
            GenericArgument::AssocType(own) => Some(self.type_(scope, &own.ty)),
            _ => None,
        });
        found.unwrap_or_default()
    }
    /// What a function gives to the closure that is one of its arguments: `Event` for `impl Fn(&Event)`.
    pub(super) fn inputs_of_closure(&self, function: &Function, index: usize) -> Vec<Type> {
        fn of_bounds<'b>(
            bounds: impl IntoIterator<Item = &'b TypeParamBound>,
        ) -> Option<Vec<syn::Type>> {
            bounds.into_iter().find_map(|bound| {
                let TypeParamBound::Trait(bound) = bound else { return None };
                match &bound.path.segments.last()?.arguments {
                    PathArguments::Parenthesized(inner) => {
                        Some(inner.inputs.iter().cloned().collect())
                    }
                    _ => None,
                }
            })
        }
        fn of_type(type_: &syn::Type, generics: &syn::Generics) -> Option<Vec<syn::Type>> {
            match type_ {
                syn::Type::Reference(inner) => of_type(&inner.elem, generics),
                syn::Type::Paren(inner) => of_type(&inner.elem, generics),
                syn::Type::ImplTrait(own) => of_bounds(&own.bounds),
                syn::Type::TraitObject(own) => of_bounds(&own.bounds),
                syn::Type::BareFn(own) => {
                    Some(own.inputs.iter().map(|input| input.ty.clone()).collect())
                }
                syn::Type::Path(path) => {
                    let last = path.path.segments.last()?;
                    let own = generics.type_params().find(|param| param.ident == last.ident);
                    if let Some(own) = own {
                        let conditions = generics.where_clause.iter().flat_map(|c| &c.predicates);
                        let conditions = conditions.filter_map(|condition| match condition {
                            syn::WherePredicate::Type(one)
                                if super::names::last_name(&one.bounded_ty)
                                    == *own.ident.to_string() =>
                            {
                                Some(&one.bounds)
                            }
                            _ => None,
                        });
                        return of_bounds(&own.bounds).or_else(|| of_bounds(conditions.flatten()));
                    }
                    // `Box<dyn Fn(&Event)>`
                    let PathArguments::AngleBracketed(inner) = &last.arguments else { return None };
                    inner.args.iter().find_map(|argument| match argument {
                        GenericArgument::Type(type_) => of_type(type_, generics),
                        _ => None,
                    })
                }
                _ => None,
            }
        }
        let Some(syn::FnArg::Typed(input)) = function.signature.inputs.iter().nth(index) else {
            return vec![];
        };
        let types = of_type(&input.ty, &function.signature.generics).unwrap_or_default();
        let scope = self.scope_of(function);
        types.iter().map(|type_| self.type_(&scope, type_)).collect()
    }
    /// What a function returns. Futures are the same as what they give.
    pub(super) fn result(&self, function: &Function) -> Type {
        match &function.signature.output {
            ReturnType::Type(_, type_) => self.type_(&self.scope_of(function), type_),
            ReturnType::Default => Type::Tuple(vec![]),
        }
    }
    /// The type of a field, by its name or number. For an `enum`, that of a variant: `Paid.0`.
    pub(super) fn field(&self, type_: &Type, variant: Option<&str>, name: &str) -> Type {
        let (place, parameters) = match type_ {
            Type::Own(place, parameters) => (place, parameters),
            Type::Other(outer, inner) if is_pointer(outer) && !inner.is_empty() => {
                return self.field(&inner[0], variant, name);
            }
            Type::Tuple(_) => return name.parse().map_or(Type::Unknown, |index| type_.part(index)),
            Type::Other(..) => return type_.part(0),
            _ => return Type::Unknown,
        };
        let of_fields = |fields: &Fields| {
            let is_it = |(index, field): &(usize, &syn::Field)| match &field.ident {
                Some(ident) => ident == name,
                None => index.to_string() == name,
            };
            fields.iter().enumerate().find(is_it).map(|(_, field)| field.ty.clone())
        };
        let mut found: Vec<(syn::Type, syn::Generics)> = vec![];
        self.with_items(&place.program, &place.module, &mut |_, item| {
            let (fields, generics) = match item {
                Item::Struct(item) if item.ident == place.name.as_str() => {
                    (Some(&item.fields), &item.generics)
                }
                Item::Enum(item) if item.ident == place.name.as_str() => {
                    let one = item
                        .variants
                        .iter()
                        .find(|own| variant.is_some_and(|name| own.ident == name));
                    (one.map(|one| &one.fields), &item.generics)
                }
                _ => return,
            };
            found.extend(fields.and_then(of_fields).map(|type_| (type_, generics.clone())));
        });
        let mut types = found
            .into_iter()
            .map(|(type_, generics)| self.type_of_field(place, parameters, &type_, &generics));
        let Some(first) = types.next() else { return Type::Unknown };
        if types.all(|other| other.is_same(&first)) { first } else { Type::Unknown }
    }
    fn type_of_field(
        &self,
        place: &Place,
        parameters: &[Type],
        type_: &syn::Type,
        generics: &syn::Generics,
    ) -> Type {
        let mut scope = Scope::new(place.program.clone(), place.module.clone());
        let mut known = HashMap::new();
        self.add_generics(&scope, generics, &mut known);
        // What was given for a parameter is better than what is asked of it.
        let names = generics.type_params().map(|param| param.ident.to_string());
        known.extend(
            names
                .zip(parameters.iter().cloned())
                .filter(|(_, type_)| !matches!(type_, Type::Unknown)),
        );
        scope.generics = Rc::new(known);
        self.type_(&scope, type_)
    }
    /// The text of `const SQL: &str = "SELECT .."`, or of the file that it includes.
    pub(super) fn text(&self, constant: &Constant) -> Option<String> {
        super::source::literal(&constant.expr, &constant.file).or_else(|| match &*constant.expr {
            // `const A: &str = B;`
            Expr::Path(path) => {
                let name = format!("{} {}", constant.file.path.display(), constant.name);
                self.once(name, || {
                    let behind = self.constants(&constant.scope, &names_of(&path.path));
                    behind.first().filter(|_| behind.len() == 1).and_then(|one| self.text(one))
                })
            }
            _ => None,
        })
    }
}
