//! What is called, and what happens there. When the code does not say it, there is a node that says so: whoever reads the
//! page has to be able to rely on it that nothing is missing without a word.

use super::implicit::{Usual, only_keeps, own_types};
use super::index;
use super::names::{Found, Function, Owner, Scope, Way, last_name, names_of};
use super::rust::{Walker, code, matters, weight_of};
use super::source::{Probe, Weight};
use super::types::Type;
use super::values::{Callable, Variable};
use crate::blueprint::{Node, NodeBranch, NodeKind};
use crate::phrases::{self, Text};
use proc_macro2::{Delimiter, TokenStream, TokenTree};
use std::rc::Rc;
use syn::spanned::Spanned;
use syn::{Expr, ExprCall, ExprMethodCall, ExprPath, Ident};

/// How deep it is looked whether a function does something. What is further away is taken for something.
const MAX_PROBES: usize = 200;
/// So many functions are named when each of them could be meant.
const MAX_NAMES: usize = 5;

/// What a call leads to.
pub(super) enum Target {
    One(Function),
    /// One for each type that implements a trait, and whether a macro makes more of them.
    Each(Vec<Function>, bool),
    /// Any of these, but the code does not say which.
    Unsure(Vec<Function>),
    Unseen(Text),
    /// Nothing of the application.
    Elsewhere,
}
/// What methods of the standard library call: a trait that types of the application have, and its function.
fn behind(name: &str) -> Option<Usual> {
    Some(match name {
        "to_string" => ("Display", "fmt"),
        "into" => ("From", "from"),
        "try_into" => ("TryFrom", "try_from"),
        "parse" => ("FromStr", "from_str"),
        "next" => ("Iterator", "next"),
        "into_iter" => ("IntoIterator", "into_iter"),
        "default" => ("Default", "default"),
        "clone" => ("Clone", "clone"),
        _ => return None,
    })
}
/// Methods of the standard library that call a function right away, or not at all.
fn runs_it_here(name: &str) -> bool {
    const HERE: [&str; 34] = [
        "all",
        "and_then",
        "any",
        "find",
        "find_map",
        "filter",
        "get_or_insert_with",
        "get_or_init",
        "inspect",
        "inspect_err",
        "is_none_or",
        "is_ok_and",
        "is_some_and",
        "map_err",
        "map_or",
        "map_or_else",
        "map_while",
        "max_by_key",
        "min_by_key",
        "or_else",
        "or_insert_with",
        "partition",
        "position",
        "reduce",
        "retain",
        "skip_while",
        "sort_by",
        "sort_by_key",
        "sort_unstable_by_key",
        "take_while",
        "then",
        "try_fold",
        "unwrap_or_else",
        "zip",
    ];
    HERE.contains(&name)
}

impl Walker<'_> {
    pub(super) fn unseen(&mut self, reason: impl Into<Text>, at: &impl Spanned) -> Node {
        let node = self.node(NodeKind::Unseen, phrases::UNSEEN, at).code(code(at));
        Node { note: Some(reason.into()), ..node }
    }

    // ---------------------------------------------------------------------------------- Functions

    /// What a function does. Nothing when it only computes something, or calls itself.
    pub(super) fn follow(&mut self, function: &Function, at: &impl Spanned) -> Vec<Node> {
        let id = function.id();
        if self.path.contains(&id) {
            return vec![];
        }
        if !function.file.is_current {
            let changed =
                phrases::UNSEEN_CHANGED.with([("file", function.file.name.as_str().into())]);
            return vec![self.unseen(changed, at)];
        }
        let Some(block) = &function.block else {
            return vec![self.unseen(phrases::UNSEEN_NOT_FOUND, at)];
        };
        if self.probes {
            let kind = match self.weight(function) {
                Weight::Nothing => return vec![],
                Weight::Decides => NodeKind::Condition,
                Weight::Acts => NodeKind::Write,
            };
            return vec![Node::new(kind, Text::own(&function.name))];
        }
        if let Some(last) = self.is_over(at) {
            return last;
        }
        let depth = self.known.limits.depth;
        if self.path.len() >= depth {
            if !self.says_something(function) {
                return vec![];
            }
            let deep = phrases::UNSEEN_DEEP.with([("number", depth.to_string().into())]);
            return vec![self.unseen(deep, at)];
        }
        let mut inner = self.inner(function);
        let mut nodes = inner.block(block, true);
        // `fn load(text: &str) -> Result<Coupon> { from_str(text) }`
        let declared = self.known.sources.result(function);
        if declared.may_be_own() {
            let found = inner.type_of_block(block, |_| {});
            nodes.extend(inner.made_as(&declared, &found, &function.signature.ident));
        }
        nodes
    }
    /// Reads the body of a function, from the one that calls it.
    pub(super) fn inner(&self, function: &Function) -> Self {
        let scope = self.known.sources.scope_of(function);
        // A function in a block also knows what is imported there, and the other functions.
        let around = self
            .scope
            .as_ref()
            .filter(|scope| scope.functions.iter().any(|own| own.id() == function.id()));
        let scope = match around {
            Some(Scope { imports, functions, constants, aliases, .. }) => {
                let (imports, functions) = (imports.clone(), functions.clone());
                let (constants, aliases) = (constants.clone(), aliases.clone());
                Scope { imports, functions, constants, aliases, ..scope }
            }
            None => scope,
        };
        let mut inner = Walker {
            path: [&self.path[..], &[function.id()]].concat(),
            budget: self.budget.clone(),
            probes: self.probes,
            makes_errors: self.is_handler,
            ..Walker::new(self.known, Some(function.file.clone()), &function.file.name, 0)
        };
        if let Some(own) = &scope.own {
            inner.variables.insert("self".to_owned(), Variable::of(own.clone()));
        }
        inner.scope = Some(scope);
        inner.error = self.known.sources.result(function).behind().parameter(1);
        for input in &function.signature.inputs {
            if let syn::FnArg::Typed(input) = input {
                let type_ = inner.read_type(&input.ty);
                let is_function = matches!(type_, Type::Function);
                inner.bind(&input.pat, &type_);
                if is_function {
                    inner.set_callable(&input.pat, &Callable::Given);
                }
            }
        }
        inner
    }
    /// Whether a function does more than to compute something, however deep that is.
    pub(super) fn says_something(&self, function: &Function) -> bool {
        self.weight(function) > Weight::Nothing
    }
    /// Whether it matters which one of several functions is called.
    pub(super) fn acts(&self, function: &Function) -> bool {
        self.weight(function) == Weight::Acts
    }
    /// How much a function says.
    ///
    /// Each function is only read once, also when functions call each other in a circle: one that calls another one that is
    /// still being read waits until it is known what that one does.
    fn weight(&self, function: &Function) -> Weight {
        let (sources, id) = (&self.known.sources, function.id());
        let before = sources.probes.borrow().get(&id).copied();
        match before {
            Some(Probe::Known(known)) => return known,
            Some(Probe::Open(number)) => {
                sources.first_called.update(|first| first.min(number));
                return Weight::Nothing;
            }
            Some(Probe::Waits(number, known)) => {
                sources.first_called.update(|first| first.min(number));
                return known;
            }
            None => {}
        }
        let Some(block) = &function.block else { return Weight::Acts };
        let number = sources.open.get();
        if number > MAX_PROBES || !function.file.is_current {
            return Weight::Acts;
        }
        sources.open.set(number + 1);
        sources.probes.borrow_mut().insert(id.clone(), Probe::Open(number));
        let outer = sources.first_called.replace(usize::MAX);
        // The answer is the same wherever the question comes from.
        let mut inner = Walker { probes: true, path: vec![id.clone()], ..self.inner(function) };
        let found = weight_of(&inner.block(block, true));
        let first = sources.first_called.get();
        sources.open.set(number);

        let (mut probes, mut waiting) = (sources.probes.borrow_mut(), sources.waiting.borrow_mut());
        let is_known = found == Weight::Acts || first >= number;
        waiting.retain(|other| {
            let Some(Probe::Waits(own, known)) = probes.get(other).copied() else { return false };
            if own < number {
                return true;
            }
            match (is_known, found) {
                (true, Weight::Nothing) => _ = probes.insert(other.clone(), Probe::Known(known)),
                // They have to be read again, now that this one is known.
                (true, _) => _ = probes.remove(other),
                (false, _) => _ = probes.insert(other.clone(), Probe::Waits(first, known)),
            }
            !is_known
        });
        let own = if is_known { Probe::Known(found) } else { Probe::Waits(first, found) };
        if !is_known {
            waiting.push(id.clone());
        }
        probes.insert(id, own);
        sources.first_called.set(outer.min(if is_known { usize::MAX } else { first }));
        found
    }

    /// What a call does, with the functions that it was `given`.
    pub(super) fn run(
        &mut self,
        target: Target,
        name: &str,
        given: Vec<Vec<Node>>,
        at: &impl Spanned,
    ) -> Vec<Node> {
        let is_given = !given.is_empty();
        let mut node = match target {
            Target::One(function) => {
                // What is not shown does not count.
                let is_shown = function.about.is_some() || is_given;
                if !is_shown && !self.says_something(&function) {
                    return vec![];
                }
                let inside = self.follow(&function, at);
                if !is_shown && !inside.iter().any(matters) {
                    return vec![];
                }
                self.called(&function, inside, at)
            }
            Target::Each(functions, is_open) => {
                let about = functions.iter().find_map(|function| function.about.clone());
                let is_something = functions.iter().any(|function| self.says_something(function));
                if !is_something && about.is_none() && !is_given && !is_open {
                    return vec![];
                }
                let mut branches = vec![];
                for function in &functions {
                    let nodes = self.follow(function, at);
                    let label = Some(Text::Own(label_of(function)));
                    branches.push(NodeBranch { label, nodes });
                }
                if is_open {
                    let more = self.unseen(phrases::UNSEEN_MACRO, at);
                    let label = Some(phrases::OTHERWISE.into());
                    branches.push(NodeBranch { label, nodes: vec![more] });
                }
                let title = phrases::CALL.with([("name", name.into())]);
                let node = self.node(NodeKind::Call, title, at).code(code(at));
                Node { branches, ..node }
            }
            Target::Unsure(functions) => {
                if !is_given && !functions.iter().any(|function| self.acts(function)) {
                    return vec![];
                }
                self.unseen(one_of(&functions), at)
            }
            Target::Unseen(reason) => self.unseen(reason, at),
            Target::Elsewhere if !is_given => return vec![],
            Target::Elsewhere => {
                let title = phrases::CALL.with([("name", name.into())]);
                self.node(NodeKind::Call, title, at).code(code(at))
            }
        };
        for nodes in given {
            let label = phrases::GIVEN_TO.with([("name", name.into())]);
            node.branches.push(NodeBranch { label: Some(label), nodes });
        }
        vec![node]
    }
    pub(super) fn called(
        &mut self,
        function: &Function,
        inside: Vec<Node>,
        at: &impl Spanned,
    ) -> Node {
        let title = match &function.about {
            Some(about) => Text::own(about),
            // Nobody finds `add` in `total + till`.
            None if !code(at).contains(&function.name) => {
                phrases::CALL.with([("name", function.title().into())])
            }
            None => phrases::CALL.with([("name", function.name.as_str().into())]),
        };
        self.node(NodeKind::Call, title, at).code(code(at)).inside(None, inside)
    }

    /// What happens in the arguments of a call, and what the functions among them do when it calls them. `inputs` are the types
    /// of what a closure gets, by the number of the argument.
    pub(super) fn arguments<'e>(
        &mut self,
        args: impl IntoIterator<Item = &'e Expr>,
        inputs: &dyn Fn(usize) -> Vec<Type>,
    ) -> (Vec<Node>, Vec<Vec<Node>>) {
        let (mut nodes, mut given) = (vec![], vec![]);
        for (index, arg) in args.into_iter().enumerate() {
            match self.given(arg, &|| inputs(index)) {
                Some(inside) if inside.is_empty() => {}
                Some(inside) => given.push(inside),
                None => nodes.extend(self.inside(arg)),
            }
        }
        (nodes, given)
    }
    /// What an argument does, when it is a function.
    pub(super) fn given(
        &mut self,
        arg: &Expr,
        inputs: &dyn Fn() -> Vec<Type>,
    ) -> Option<Vec<Node>> {
        match arg {
            Expr::Closure(closure) => Some(self.closure(closure, &inputs())),
            Expr::Reference(inner) => matches!(&*inner.expr, Expr::Closure(_) | Expr::Path(_))
                .then(|| self.given(&inner.expr, inputs))?,
            Expr::Paren(inner) => self.given(&inner.expr, inputs),
            Expr::Group(inner) => self.given(&inner.expr, inputs),
            Expr::Cast(inner) => self.given(&inner.expr, inputs),
            Expr::Path(path) => {
                if let Some(name) = path.path.get_ident()
                    && let Some(variable) = self.variables.get(&name.to_string())
                {
                    return match variable.callable.clone() {
                        Some(Callable::Function(function)) => Some(self.run_if_something(
                            Target::One(function),
                            &name.to_string(),
                            arg,
                        )),
                        // It was shown where it was made, or where the caller gives it.
                        Some(Callable::Made | Callable::Given) => Some(vec![]),
                        None if matches!(variable.type_, Type::Function) => {
                            Some(vec![self.unseen(phrases::UNSEEN_VALUE, arg)])
                        }
                        None => None,
                    };
                }
                let names = names_of(&path.path);
                let name = names.last().filter(|name| !name.starts_with(char::is_uppercase));
                let target = name.map(|name| (name, self.target(path, None)));
                match target {
                    Some((
                        name,
                        target @ (Target::One(_) | Target::Each(..) | Target::Unsure(_)),
                    )) => Some(self.run_if_something(target, name, arg)),
                    _ if matches!(self.type_of(arg), Type::Function) => {
                        Some(vec![self.unseen(phrases::UNSEEN_VALUE, arg)])
                    }
                    _ => None,
                }
            }
            // `pick(kind)`, `self.on_close`
            _ if matches!(self.type_of(arg), Type::Function) => {
                let mut nodes = self.inside(arg);
                nodes.push(self.unseen(phrases::UNSEEN_VALUE, arg));
                Some(nodes)
            }
            _ => None,
        }
    }
    /// The function that is named without calling it.
    pub(super) fn function_named(&self, names: &[String]) -> Option<Function> {
        let is_function = names.last().is_some_and(|name| !name.starts_with(char::is_uppercase));
        let scope = self.scope.as_ref().filter(|_| is_function)?;
        match self.known.sources.function(scope, names, None) {
            Found::One(function) => Some(function),
            _ => None,
        }
    }
    fn run_if_something(&mut self, target: Target, name: &str, at: &impl Spanned) -> Vec<Node> {
        match &target {
            Target::One(function) if !self.says_something(function) => vec![],
            _ => self.run(target, name, vec![], at),
        }
    }

    // --------------------------------------------------------------------------- What is called

    /// What rust-analyzer says about a name, when it was asked before.
    fn indexed(&self, name: &Ident) -> Option<Target> {
        let sources = &self.known.sources;
        let (index, file) = (sources.index()?, self.file.as_ref()?);
        let start = name.span().start();
        let line = self.offset + u32::try_from(start.line).ok()?;
        let column = if start.line == 1 {
            self.column.map(|first| first + start.column)
        } else {
            Some(start.column)
        };
        match index.target(&file.path, line, column, &name.to_string())? {
            index::Target::Elsewhere => Some(Target::Elsewhere),
            index::Target::Here { file, .. } if sources.is_ash(&file) => Some(Target::Elsewhere),
            index::Target::Here { file, line } => {
                let function = sources.function_at(&file, line)?;
                match &*function.owner {
                    Owner::Trait { name: own, .. } => {
                        let scope =
                            Scope::new(function.file.program.clone(), function.module.clone());
                        let type_ = Type::Trait(vec![(scope, vec![own.clone()])]);
                        self.method_of(&type_, &function.name, None)
                    }
                    _ => Some(Target::One(function)),
                }
            }
        }
    }
    fn target_of(&self, found: Found, type_: Option<&Type>) -> Target {
        let is_of_trait = |function: &Function| {
            matches!(&*function.owner, Owner::Type { trait_: Some(_), .. } | Owner::Trait { .. })
        };
        match found {
            Found::One(function) => Target::One(function),
            Found::Several(functions) => {
                let mut labels: Vec<String> = functions.iter().map(label_of).collect();
                labels.sort();
                labels.dedup();
                // Not two traits with the same method, or a function that is compiled in one of two ways
                match functions.iter().all(is_of_trait) && labels.len() == functions.len() {
                    true => Target::Each(functions, false),
                    false => Target::Unsure(functions),
                }
            }
            Found::Open(functions) => Target::Each(functions, true),
            Found::Missing => match type_ {
                Some(Type::Trait(traits)) if !traits.is_empty() => {
                    let name = traits.first().and_then(|(_, path)| path.last()).cloned();
                    let name = name.unwrap_or_default();
                    Target::Unseen(phrases::UNSEEN_NO_IMPLEMENTATION.with([("name", name.into())]))
                }
                _ => Target::Unseen(phrases::UNSEEN_NOT_FOUND.into()),
            },
            Found::Unknown | Found::Elsewhere => Target::Elsewhere,
        }
    }
    fn method_of(&self, type_: &Type, name: &str, count: Option<usize>) -> Option<Target> {
        let found = self.known.sources.method(type_, name, count)?;
        let mut type_ = type_;
        while let Type::Other(_, inner) = type_ {
            type_ = inner.first()?;
        }
        Some(self.target_of(found, Some(type_)))
    }
    /// The function behind a path that is called, or only named when there are no `args`.
    pub(super) fn target(&self, function: &ExprPath, args: Option<&[&Expr]>) -> Target {
        let (path, names) = (&function.path, names_of(&function.path));
        if let Some(target) = path.segments.last().and_then(|last| self.indexed(&last.ident)) {
            return target;
        }
        let Some(scope) = &self.scope else {
            // Without the file, nobody knows whether it is a function of the application.
            let is_function =
                names.last().is_some_and(|name| !name.starts_with(char::is_uppercase));
            let is_known =
                names.len() > 1 && matches!(names[0].as_str(), "std" | "core" | "alloc" | "ash");
            let is_of_type =
                names.iter().rev().nth(1).is_some_and(|name| name.starts_with(char::is_uppercase));
            return match is_function && !is_known && !is_of_type {
                true => Target::Unseen(phrases::UNSEEN_NO_SOURCE.into()),
                false => Target::Elsewhere,
            };
        };
        let (sources, count) = (&self.known.sources, args.map(<[&Expr]>::len));
        let name = names.last().map(String::as_str).unwrap_or_default();
        // `<Till as Purse>::withdraw(&till)`, and `Purse::withdraw(&till)`, where the value says which type it is
        let (trait_, type_) = match &function.qself {
            Some(own) => (&names[..own.position], self.read_type(&own.ty)),
            None => {
                let first = args.and_then(<[&Expr]>::first);
                let type_ = first.map(|first| self.type_of(first)).unwrap_or_default();
                (&names[..names.len().saturating_sub(1)], type_)
            }
        };
        if !trait_.is_empty()
            && let Some(found) = sources.method_of_trait(scope, trait_, &type_, name)
        {
            return self.target_of(found, None);
        }
        if function.qself.is_some() {
            return self
                .method_of(&type_, name, count)
                .unwrap_or_else(|| self.candidates(&type_, name, count));
        }
        let found = sources.function(scope, &names, count);
        match found {
            // `static CHARGE: fn() = take;`
            Found::Elsewhere if !sources.constants(scope, &names).is_empty() => {
                Target::Unseen(phrases::UNSEEN_VALUE.into())
            }
            Found::Unknown => {
                let type_ = self.type_of_item(&names[..names.len().saturating_sub(1)]);
                // `Arc::new(till)` has nothing to do with what is in it.
                let type_ = match type_ {
                    Type::Other(name, _) => Type::named(&name),
                    type_ => type_,
                };
                self.behind(&type_, name, None)
                    .unwrap_or_else(|| self.candidates(&type_, name, count))
            }
            found => self.target_of(found, None),
        }
    }
    /// What a method of the standard library calls in the application: `Till.into()`.
    pub(super) fn behind(&self, type_: &Type, name: &str, wanted: Option<&Type>) -> Option<Target> {
        // `impl From<Till> for Receipt` has nothing to do with other types.
        let is_from = matches!(name, "into" | "try_into" | "parse");
        let of_type = if is_from { wanted.unwrap_or(&Type::Unknown) } else { type_ };
        let (mut found, is_certain) = self.usual(of_type, behind(name)?);
        found.retain(|function| !is_from || self.takes(function, type_) != Some(false));
        match found.len() {
            0 => None,
            1 if is_certain && (!is_from || self.takes(&found[0], type_) == Some(true)) => {
                found.pop().map(Target::One)
            }
            _ => Some(Target::Unsure(found)),
        }
    }
    /// What a name can mean on a type that has no such function, as far as the code says it.
    fn candidates(&self, type_: &Type, name: &str, count: Option<usize>) -> Target {
        let (Some(scope), sources) = (&self.scope, &self.known.sources) else {
            return Target::Elsewhere;
        };
        let place = if let Type::Own(place, _) = type_ { Some(place) } else { None };
        if place.is_some_and(|place| sources.is_made_by_ash(place)) {
            return Target::Elsewhere;
        }
        let found = sources.methods_named(&scope.program, name, count).into_iter();
        let found = found.map(|function| (sources.fits(&function, type_), function));
        let (sure, others): (Vec<_>, Vec<_>) = found.partition(|(fits, _)| *fits == Some(true));
        // A trait of the application can add a method to any type. Others are only possible when somebody else made the type
        // known, or when `Deref` is somewhere that nobody sees here.
        let is_possible = |fits: Option<bool>| fits.is_none() || !type_.is_foreign();
        let others = others.into_iter().filter(|(fits, _)| is_possible(*fits));
        let functions =
            |found: Vec<(Option<bool>, Function)>| found.into_iter().map(|(_, own)| own);
        let others: Vec<Function> = functions(others.collect()).collect();
        let mut sure: Vec<Function> = functions(sure).collect();
        if sure.len() == 1 && (others.is_empty() || type_.is_foreign()) {
            return sure.pop().map_or(Target::Elsewhere, Target::One);
        }
        sure.extend(others);
        if !sure.is_empty() {
            return Target::Unsure(sure);
        }
        let macros = match type_.is_foreign() {
            true => vec![],
            false => sources.macros_with(&scope.program, name, place),
        };
        let is_something = macros
            .into_iter()
            .any(|(scope, tokens)| self.tokens_say_something(&scope, tokens, &mut vec![]));
        match is_something {
            true => Target::Unseen(phrases::UNSEEN_MACRO.into()),
            false => Target::Elsewhere,
        }
    }
    /// The method that is called.
    pub(super) fn target_of_method(&self, call: &ExprMethodCall) -> Target {
        if let Some(target) = self.indexed(&call.method) {
            return target;
        }
        if self.scope.is_none() {
            return Target::Elsewhere;
        }
        let (name, type_) = (call.method.to_string(), self.type_of(&call.receiver));
        let count = Some(call.args.len() + 1);
        if let Some(target) = self.method_of(&type_, &name, count) {
            return target;
        }
        let wanted = call.turbofish.as_ref().and_then(|given| match given.args.first() {
            Some(syn::GenericArgument::Type(type_)) => Some(self.read_type(type_)),
            _ => None,
        });
        self.behind(&type_, &name, wanted.as_ref())
            .unwrap_or_else(|| self.candidates(&type_, &name, count))
    }
    /// What a loop over a value of the application calls for each round.
    pub(super) fn next_of(&mut self, value: &Type, at: &impl Spanned) -> Vec<Node> {
        if value.is_foreign() {
            return vec![];
        }
        let own = self.method_of(value, "into_iter", Some(1)).into_iter();
        let targets: Vec<Target> = own.chain(self.behind(value, "next", None)).collect();
        targets.into_iter().flat_map(|target| self.run(target, "next", vec![], at)).collect()
    }

    // ------------------------------------------------------------------------------------- Calls

    /// A function of the application, or of another crate that is not known here.
    pub(super) fn other_call(&mut self, function: &ExprPath, call: &ExprCall) -> Vec<Node> {
        let args: Vec<&Expr> = call.args.iter().collect();
        let names = names_of(&function.path);
        // Not `CHARGE()`, which is a constant with a function in it
        let is_constant = |scope: &Scope| !self.known.sources.constants(scope, &names).is_empty();
        let is_constructor = names.last().is_some_and(|name| name.starts_with(char::is_uppercase))
            && !self.scope.as_ref().is_some_and(is_constant);
        if is_constructor {
            // `Handler(take)` keeps the functions for later.
            let (mut nodes, given) = self.arguments(args, &|_| vec![]);
            nodes.extend(self.kept(given, call));
            nodes.extend(self.made(&self.type_of_item(&names), call));
            return nodes;
        }
        let target = self.target(function, Some(&args));
        let inputs = self.inputs_of(&target, args.len(), 0);
        let is_elsewhere = matches!(target, Target::Elsewhere);
        // Asked before the arguments, which can hide names.
        let types: Vec<Type> = match is_elsewhere {
            true => args.iter().map(|arg| self.type_of(arg)).collect(),
            false => vec![],
        };
        let (mut nodes, mut given) = self.arguments(args, &|index| inputs[index].clone());
        let name = names.last().cloned().unwrap_or_default();
        let mut made = vec![];
        if is_elsewhere {
            let path = self.full_path(&function.path);
            let of_type = path.iter().rev().nth(1).cloned().unwrap_or_default();
            let is_std = matches!(&path[..], [std, module, ..]
                if matches!(std.as_str(), "std" | "core" | "alloc") && module != "thread");
            let named = match function.path.segments.last().map(|last| &last.arguments) {
                Some(syn::PathArguments::AngleBracketed(given)) => self.types_named(given),
                _ => vec![],
            };
            let first = types.first().cloned().unwrap_or_default();
            match name.as_str() {
                "drop" if path.len() == 1 || is_std => {
                    for type_ in own_types(&first) {
                        nodes.extend(self.implied(&type_, ("Drop", "drop"), call));
                    }
                }
                // `String::from(till)`
                "from" | "try_from" => {
                    let name = if name == "from" { "into" } else { "try_into" };
                    let target = self.behind(&first, name, Some(&Type::named(&of_type)));
                    nodes.extend(
                        target.map(|own| self.run(own, name, vec![], call)).unwrap_or_default(),
                    );
                }
                _ if is_std || only_keeps(&of_type) => {}
                _ => {
                    let others = self.callbacks(&types, &named, call);
                    given.extend(Some(others).filter(|others| !others.is_empty()));
                }
            }
            let result = self.type_of_call(call);
            made = self.made_elsewhere(&result, &types, call);
        }
        let name = if is_elsewhere { names.join("::") } else { name };
        self.passes_over |= is_elsewhere && self.is_of_other_crate(&names);
        nodes.extend(self.run(target, &name, given, call));
        nodes.extend(made);
        nodes
    }
    /// The types that a call names: `register::<ChargeJob>()`.
    fn types_named(&self, given: &syn::AngleBracketedGenericArguments) -> Vec<Type> {
        let types = given.args.iter().filter_map(|argument| match argument {
            syn::GenericArgument::Type(type_) => Some(self.read_type(type_)),
            _ => None,
        });
        types.collect()
    }
    /// What the closures among the arguments get from a function of the application.
    fn inputs_of(&self, target: &Target, count: usize, offset: usize) -> Vec<Vec<Type>> {
        let function = match target {
            Target::One(function) => Some(function),
            Target::Each(functions, _) => functions.first(),
            _ => None,
        };
        let of_function = |index| match function {
            Some(function) => self.known.sources.inputs_of_closure(function, index + offset),
            None => vec![],
        };
        (0..count).map(of_function).collect()
    }
    /// Whether it is a function of a crate that the studio knows nothing about.
    fn is_of_other_crate(&self, names: &[String]) -> bool {
        let Some(scope) = &self.scope else { return false };
        let Way::Elsewhere(path) = self.known.sources.resolve(scope, names) else { return false };
        let is_known =
            |name: &str| matches!(name, "std" | "core" | "alloc") || name.starts_with("ash");
        path.len() > 1
            && !is_known(&path[0])
            && !path.iter().any(|name| name.starts_with(char::is_uppercase))
    }
    /// Functions that something keeps, so that nobody sees when they run.
    pub(super) fn kept(&mut self, given: Vec<Vec<Node>>, at: &impl Spanned) -> Vec<Node> {
        let kept = given.into_iter().map(|nodes| {
            let title = phrases::LOCAL_FUNCTION.with([("name", code(at).into())]);
            self.node(NodeKind::Hook, title, at).inside(None, nodes)
        });
        kept.collect()
    }
    /// A variable or parameter that is called.
    pub(super) fn call_of_variable(&mut self, name: &str, call: &ExprCall) -> Vec<Node> {
        let (mut nodes, given) = self.arguments(&call.args, &|_| vec![]);
        let callable = self.variables.get(name).and_then(|variable| variable.callable.clone());
        nodes.extend(match callable {
            Some(Callable::Function(function)) => {
                self.run(Target::One(function), name, given, call)
            }
            Some(Callable::Made) => {
                let title = phrases::CALL.with([("name", name.into())]);
                let node = self.node(NodeKind::Compute, title, call).code(code(call));
                [vec![node], given.concat()].concat()
            }
            Some(Callable::Given) => {
                let title = phrases::GIVEN_FUNCTION.with([("name", name.into())]);
                let node = self.node(NodeKind::Compute, title, call).code(code(call));
                [vec![node], given.concat()].concat()
            }
            None => self.run(Target::Unseen(phrases::UNSEEN_VALUE.into()), name, given, call),
        });
        nodes
    }
    /// A method that is not one of those that the walker knows by their names.
    pub(super) fn other_method(&mut self, call: &ExprMethodCall, target: Target) -> Vec<Node> {
        let name = call.method.to_string();
        let mut nodes = self.inside(&call.receiver);
        let is_own = !matches!(target, Target::Elsewhere);
        let type_ = self.type_of(&call.receiver);
        let first = || call.args.first().map(|first| self.type_of(first)).unwrap_or_default();
        let count = call.args.len();
        let inputs: Vec<Vec<Type>> = match is_own {
            true => self.inputs_of(&target, count, 1),
            false => (0..count).map(|index| type_.inputs_of(&name, index, first)).collect(),
        };
        let (inside, mut given) = self.arguments(&call.args, &|index| inputs[index].clone());
        nodes.extend(inside);
        let mut made = vec![];
        if is_own {
            if self.is_behind_deref(&type_, &target) {
                nodes.extend(self.implied(&type_, ("Deref", "deref"), &call.receiver));
            }
        } else {
            let mut types: Vec<Type> = call.args.iter().map(|arg| self.type_of(arg)).collect();
            let named: Vec<Type> =
                call.turbofish.iter().flat_map(|given| self.types_named(given)).collect();
            // `lazy.abs()`, when the type itself has no such method
            if let Type::Own(..) = type_.behind() {
                nodes.extend(self.implied(&type_, ("Deref", "deref"), &call.receiver));
            }
            let others = match type_.behind() {
                _ if matches!(name.as_str(), "clone" | "to_string" | "as_ref" | "borrow") => vec![],
                own @ Type::Own(..) => self.callbacks(std::slice::from_ref(own), &named, call),
                Type::Other(name, _) if only_keeps(name) => vec![],
                _ => self.callbacks(&types, &named, call),
            };
            given.extend(Some(others).filter(|others| !others.is_empty()));
            nodes.extend(self.compared(&type_, &types, &name, call));
            // A copy of it is a new one.
            if name == "clone" && matches!(type_, Type::Own(..)) {
                made = self.made(&type_, call);
            } else {
                types.push(type_.clone());
                let result = self.type_of_method(call);
                made = self.made_elsewhere(&result, &types, call);
            }
        }
        if !is_own && runs_it_here(&name) {
            nodes.extend(given.concat());
            if name == "map_err" {
                nodes.extend(self.new_error(call));
            }
            nodes.extend(made);
            return nodes;
        }
        nodes.extend(self.run(target, &name, given, call));
        nodes.extend(made);
        nodes
    }

    // ------------------------------------------------------------------------------------ Macros

    /// A macro of the application, whose code only the compiler sees.
    pub(super) fn own_macro(&mut self, path: &syn::Path, at: &impl Spanned) -> Option<Node> {
        let (scope, name) = (self.scope.clone()?, path.segments.last()?.ident.to_string());
        let sources = &self.known.sources;
        let library =
            names_of(path).first().and_then(|first| sources.library(&scope.program, first));
        let programs = std::iter::once(scope.program.clone()).chain(library);
        let rules = programs.into_iter().find_map(|program| sources.rules(&program, &name))?;
        let is_something = rules.into_iter().any(|(scope, tokens)| {
            self.tokens_say_something(&scope, tokens, &mut vec![name.clone()])
        });
        is_something.then(|| self.unseen(phrases::UNSEEN_MACRO, at))
    }
    /// Whether the rules of a macro call something of the application, or have SQL.
    fn tokens_say_something(
        &self,
        scope: &Scope,
        tokens: TokenStream,
        macros: &mut Vec<String>,
    ) -> bool {
        let sources = &self.known.sources;
        let tokens: Vec<TokenTree> = tokens.into_iter().collect();
        let is_punct = |index: usize, char: char| matches!(tokens.get(index), Some(TokenTree::Punct(punct)) if punct.as_char() == char);
        for (index, token) in tokens.iter().enumerate() {
            let is_called = matches!(tokens.get(index + 1), Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Parenthesis);
            let says_something = match token {
                TokenTree::Group(group) => self.tokens_say_something(scope, group.stream(), macros),
                TokenTree::Literal(literal) => {
                    let literal = syn::parse_str::<syn::LitStr>(&literal.to_string());
                    literal.is_ok_and(|text| super::sql::begins_sql(&text.value()))
                }
                TokenTree::Ident(name) if is_punct(index + 1, '!') => {
                    let name = name.to_string();
                    if matches!(name.as_str(), "bail" | "ensure" | "panic") {
                        return true;
                    }
                    let is_new = !macros.contains(&name);
                    macros.push(name.clone());
                    let rules = sources.rules(&scope.program, &name).filter(|_| is_new);
                    rules
                        .into_iter()
                        .flatten()
                        .any(|(scope, tokens)| self.tokens_say_something(&scope, tokens, macros))
                }
                TokenTree::Ident(name) if is_called && index > 0 && is_punct(index - 1, '.') => {
                    let Some(TokenTree::Group(args)) = tokens.get(index + 1) else { continue };
                    let list =
                        syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated;
                    let count =
                        syn::parse::Parser::parse2(list, args.stream()).map(|args| args.len());
                    let name = name.to_string();
                    let found = sources.methods_named(
                        &scope.program,
                        &name,
                        count.ok().map(|count| count + 1),
                    );
                    found.iter().any(|function| self.acts(function))
                }
                TokenTree::Ident(name) if is_called => {
                    // `$crate::till::take(..)`
                    let (mut path, mut at) = (vec![name.to_string()], index);
                    while at >= 3
                        && is_punct(at - 1, ':')
                        && let TokenTree::Ident(before) = &tokens[at - 3]
                    {
                        path.insert(0, before.to_string());
                        at -= 3;
                    }
                    match sources.function(scope, &path, None) {
                        // The rules refuse something.
                        _ if name == "Err" => true,
                        Found::One(function) => self.says_something(&function),
                        Found::Several(functions) | Found::Open(functions) => {
                            functions.iter().any(|own| self.says_something(own))
                        }
                        Found::Unknown => {
                            let name = name.to_string();
                            let found = sources.methods_named(&scope.program, &name, None);
                            found.iter().any(|own| self.says_something(own))
                        }
                        Found::Missing => true,
                        Found::Elsewhere => false,
                    }
                }
                TokenTree::Ident(name) => name == "return",
                TokenTree::Punct(_) => false,
            };
            if says_something {
                return true;
            }
        }
        false
    }
    /// `order = %order` or `?order`, as in the macros of `tracing`
    fn is_traced(&self, tokens: &[TokenTree]) -> bool {
        tokens.iter().take(3).any(|token| {
            matches!(token, TokenTree::Punct(punct) if matches!(punct.as_char(), '%' | '?'))
        })
    }
    fn traced_piece(&mut self, tokens: Vec<TokenTree>) -> Vec<Node> {
        let mark = tokens.iter().position(|token| {
            matches!(token, TokenTree::Punct(punct) if matches!(punct.as_char(), '%' | '?'))
        });
        let Some(mark) = mark else { return vec![] };
        let is_debug = matches!(&tokens[mark], TokenTree::Punct(punct) if punct.as_char() == '?');
        match syn::parse2::<Expr>(tokens.into_iter().skip(mark + 1).collect()) {
            Ok(value) => self.traced(&value, is_debug),
            Err(_) => vec![],
        }
    }
    /// What is in the input of a macro that is no list of expressions, such as `json!({ "paid": pay()? })`.
    pub(super) fn pieces(&mut self, tokens: TokenStream) -> Vec<Node> {
        let (mut nodes, mut piece) = (vec![], vec![]);
        let mut tokens = tokens.into_iter().peekable();
        loop {
            let token = tokens.next();
            let is_end = match &token {
                None => true,
                Some(TokenTree::Punct(punct)) => match punct.as_char() {
                    ',' | ';' => true,
                    // Not `::`
                    ':' => {
                        let is_joint = |token: Option<&TokenTree>| matches!(token, Some(TokenTree::Punct(other)) if other.as_char() == ':');
                        !is_joint(tokens.peek()) && !is_joint(piece.last())
                    }
                    '=' if matches!(tokens.peek(), Some(TokenTree::Punct(next)) if next.as_char() == '>') =>
                    {
                        tokens.next();
                        true
                    }
                    _ => false,
                },
                Some(_) => false,
            };
            if !is_end {
                piece.extend(token);
                continue;
            }
            let own: Vec<TokenTree> = std::mem::take(&mut piece);
            match syn::parse2::<Expr>(own.iter().cloned().collect()) {
                Ok(expr) => {
                    let inside = self.inside(&expr);
                    nodes.extend(inside.into_iter().filter(matters));
                }
                Err(_) if self.is_traced(&own) => nodes.extend(self.traced_piece(own)),
                Err(_) => {
                    for token in own {
                        if let TokenTree::Group(group) = token {
                            nodes.extend(self.pieces(group.stream()));
                        }
                    }
                }
            }
            if token.is_none() {
                return nodes;
            }
        }
    }
}

/// The type behind a trait, or the trait when it does it for all of them.
fn label_of(function: &Function) -> String {
    match &*function.owner {
        Owner::Type { type_, .. } => last_name(type_),
        _ => function.title(),
    }
}

/// `till::Till::take_one (src/till.rs:12) or ..`
pub(super) fn one_of(functions: &[Function]) -> Text {
    let name = |function: &Function| {
        format!("{} ({}:{})", function.title(), function.file.name, function.line())
    };
    let mut names: Vec<String> = functions.iter().take(MAX_NAMES).map(name).collect();
    if functions.len() > MAX_NAMES {
        names.push("…".to_owned());
    }
    phrases::UNSEEN_SEVERAL.with([("names", phrases::any(names))])
}

/// How much was shown, and whether that was everything.
#[derive(Default)]
pub(super) struct Budget {
    pub count: std::cell::Cell<usize>,
    pub is_cut: std::cell::Cell<bool>,
}
pub(super) type Shared = Rc<Budget>;
