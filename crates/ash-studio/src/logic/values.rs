//! What is known about the variables of a function: the record or query in them, their type, and the function that a call
//! of them runs.

use super::names::{Found, Function, Way, names_of};
use super::rust::{Walker, code, literal_text};
use super::types::Type;
use ash::{Atom, Resource};
use proc_macro2::{TokenStream, TokenTree};
use syn::{Expr, Member, Pat};

/// What is known about a variable.
#[derive(Clone, Default)]
pub(super) struct Variable {
    /// The resource of the record or query in it.
    pub resource: Option<Resource>,
    /// The action of a changeset, of an input, or of options.
    pub action: Option<Atom>,
    /// Whether there is an action, but not in the code.
    pub is_any_action: bool,
    /// The code of a query or changeset, which is only shown where it is used.
    pub code: Option<String>,
    pub type_: Type,
    pub callable: Option<Callable>,
    pub sql: Option<Sql>,
}
impl Variable {
    pub fn of(type_: Type) -> Variable {
        Variable { type_, ..Variable::default() }
    }
}
/// What a call of a variable runs.
#[derive(Clone)]
pub(super) enum Callable {
    Function(Function),
    /// A closure, which was shown where it was made.
    Made,
    /// A parameter. What the caller gives is shown there.
    Given,
}
/// How much of the SQL in a variable is known.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Sql {
    Whole,
    /// It was said already that something is missing.
    Part,
}

impl Walker<'_> {
    pub(super) fn read_type(&self, type_: &syn::Type) -> Type {
        self.scope.as_ref().map(|scope| self.known.sources.type_(scope, type_)).unwrap_or_default()
    }
    /// Remembers the names in a pattern, also when nothing is known about them: they hide others that have the same name.
    pub(super) fn bind(&mut self, pat: &Pat, type_: &Type) {
        self.bind_all(pat, &Variable::of(type_.clone()));
    }
    pub(super) fn bind_all(&mut self, pat: &Pat, value: &Variable) {
        let of = |type_: Type| Variable { type_, resource: value.resource, ..Variable::default() };
        match pat {
            Pat::Ident(name) => {
                self.variables.insert(name.ident.to_string(), value.clone());
                if let Some((_, inner)) = &name.subpat {
                    self.bind_all(inner, value);
                }
            }
            Pat::Type(typed) => {
                let type_ = self.read_type(&typed.ty);
                // `Vec<_>`
                let type_ = type_.filled(&value.type_);
                self.bind_all(&typed.pat, &Variable { type_, ..value.clone() });
            }
            Pat::Reference(inner) => self.bind_all(&inner.pat, value),
            Pat::Paren(inner) => self.bind_all(&inner.pat, value),
            Pat::Tuple(items) => {
                for (index, item) in items.elems.iter().enumerate() {
                    self.bind_all(item, &of(value.type_.part(index)));
                }
            }
            Pat::Slice(items) => {
                items.elems.iter().for_each(|item| self.bind_all(item, &of(value.type_.element())));
            }
            Pat::Or(cases) => cases.cases.iter().for_each(|case| self.bind_all(case, value)),
            Pat::TupleStruct(items) => {
                let names = names_of(&items.path);
                let name = names.last().map(String::as_str).unwrap_or_default();
                for (index, item) in items.elems.iter().enumerate() {
                    let type_ = match name {
                        "Some" | "Ok" if names.len() == 1 => value.type_.unwrapped(),
                        "Err" if names.len() == 1 => value.type_.behind().parameter(1),
                        _ => self.part_of_pattern(&names, &value.type_, &index.to_string()),
                    };
                    self.bind_all(item, &of(type_));
                }
            }
            Pat::Struct(fields) => {
                let names = names_of(&fields.path);
                for field in &fields.fields {
                    let name = match &field.member {
                        Member::Named(name) => name.to_string(),
                        Member::Unnamed(index) => index.index.to_string(),
                    };
                    let type_ = self.part_of_pattern(&names, &value.type_, &name);
                    self.bind_all(&field.pat, &of(type_));
                }
            }
            _ => {}
        }
    }
    fn part_of_pattern(&self, names: &[String], type_: &Type, field: &str) -> Type {
        let (type_, variant) =
            match self.scope.as_ref().map(|scope| self.known.sources.resolve(scope, names)) {
                Some(Way::Item(place, rest)) => {
                    let own = match type_ {
                        Type::Own(..) => type_.clone(),
                        _ => self.known.sources.type_of_place(&place, vec![]),
                    };
                    (own, rest.first().cloned())
                }
                // `State(app)` of a web framework
                Some(Way::Elsewhere(_)) if !matches!(type_, Type::Own(..)) => {
                    return type_.parameter(0);
                }
                _ => (type_.clone(), names.last().filter(|_| names.len() > 1).cloned()),
            };
        self.known.sources.field(&type_, variant.as_deref(), field)
    }
    /// The names in `if let Some(till) = till && ..`
    pub(super) fn bind_condition(&mut self, condition: &Expr) {
        match condition {
            Expr::Let(inner) => {
                let value = self.value_of(&inner.expr);
                self.bind_all(&inner.pat, &value);
            }
            Expr::Binary(inner) if matches!(inner.op, syn::BinOp::And(_)) => {
                self.bind_condition(&inner.left);
                self.bind_condition(&inner.right);
            }
            Expr::Paren(inner) => self.bind_condition(&inner.expr),
            _ => {}
        }
    }
    /// What a loop over a value gets: also for `impl Iterator` of the application.
    pub(super) fn element_of(&self, type_: &Type) -> Type {
        match type_.behind() {
            own @ Type::Own(..) => match self.known.sources.method(own, "next", Some(1)) {
                Some(Found::One(function)) => self.known.sources.result(&function).unwrapped(),
                _ => Type::Unknown,
            },
            _ => type_.element(),
        }
    }
    /// What the names in a pattern get to know about the value that they are taken from.
    pub(super) fn value_of(&self, expr: &Expr) -> Variable {
        let Variable { resource, .. } = self.about(expr);
        Variable { resource, ..Variable::of(self.type_of(expr)) }
    }
    pub(super) fn set_callable(&mut self, pat: &Pat, callable: &Callable) {
        match pat {
            Pat::Ident(name) => {
                if let Some(variable) = self.variables.get_mut(&name.ident.to_string()) {
                    variable.callable = Some(callable.clone());
                }
            }
            Pat::Type(typed) => self.set_callable(&typed.pat, callable),
            _ => {}
        }
    }

    // ------------------------------------------------------------------------------------- Types

    pub(super) fn type_of(&self, expr: &Expr) -> Type {
        let (Some(scope), sources) = (&self.scope, &self.known.sources) else {
            return Type::Unknown;
        };
        match expr {
            Expr::Lit(literal) => match literal.lit {
                syn::Lit::Str(_) => Type::named("str"),
                _ => Type::number(),
            },
            // An operator of the application can give anything.
            Expr::Binary(inner) => {
                let usual = super::implicit::behind_operator(&inner.op);
                let is_compared = matches!(usual, None | Some(("PartialEq" | "PartialOrd", _)));
                match (self.type_of(&inner.left), usual) {
                    _ if is_compared => Type::number(),
                    (own @ Type::Own(..), Some((_, name))) => {
                        match sources.method(&own, name, Some(2)) {
                            Some(Found::One(function)) => sources.result(&function),
                            _ => Type::Unknown,
                        }
                    }
                    (left, _) => left,
                }
            }
            Expr::Range(_) | Expr::Let(_) => Type::other(),
            Expr::Closure(_) => Type::Function,
            Expr::Reference(inner) => self.type_of(&inner.expr),
            Expr::Paren(inner) => self.type_of(&inner.expr),
            Expr::Group(inner) => self.type_of(&inner.expr),
            Expr::Unary(inner) => match (&inner.op, self.type_of(&inner.expr)) {
                // It is a reference, or `Deref` leads to another type.
                (syn::UnOp::Deref(_), type_ @ Type::Own(..)) if sources.has_deref(&type_) => {
                    Type::Unknown
                }
                (_, type_) => type_,
            },
            Expr::Await(inner) => match self.type_of(&inner.base) {
                // What it gives is in its `impl Future`.
                own @ Type::Own(..) if sources.method(&own, "poll", None).is_some() => {
                    Type::Unknown
                }
                type_ => type_,
            },
            Expr::Try(inner) => self.type_of(&inner.expr).unwrapped(),
            // `tills[1..]` is the same as `tills`.
            Expr::Index(inner) if matches!(*inner.index, Expr::Range(_)) => {
                self.type_of(&inner.expr)
            }
            Expr::Index(inner) => self.type_of(&inner.expr).indexed(),
            Expr::Cast(inner) => sources.type_(scope, &inner.ty),
            Expr::Tuple(items) => {
                Type::Tuple(items.elems.iter().map(|item| self.type_of(item)).collect())
            }
            Expr::Array(items) => {
                let first = items
                    .elems
                    .first()
                    .map(|first| self.type_of(first))
                    .unwrap_or_else(Type::other);
                Type::Other("Vec".to_owned(), vec![first])
            }
            Expr::Block(inner) => self.type_of_block(&inner.block, |_| {}),
            Expr::Unsafe(inner) => self.type_of_block(&inner.block, |_| {}),
            Expr::Async(inner) => self.type_of_block(&inner.block, |_| {}),
            Expr::If(choice) => {
                let then = self.type_of_block(&choice.then_branch, |inner| {
                    inner.bind_condition(&choice.cond);
                });
                match (then, &choice.else_branch) {
                    (Type::Unknown, Some((_, otherwise))) => self.type_of(otherwise),
                    (then, _) => then,
                }
            }
            // All cases have the same type.
            Expr::Match(choice) => {
                let value = self.value_of(&choice.expr);
                let types = choice.arms.iter().map(|arm| {
                    let mut inner = self.clone();
                    inner.bind_all(&arm.pat, &value);
                    inner.type_of(&arm.body)
                });
                types.into_iter().find(|type_| !matches!(type_, Type::Unknown)).unwrap_or_default()
            }
            Expr::Struct(own) => self.type_of_item(&names_of(&own.path)),
            Expr::Field(inner) => {
                let name = match &inner.member {
                    Member::Named(name) => name.to_string(),
                    Member::Unnamed(index) => index.index.to_string(),
                };
                sources.field(&self.type_of(&inner.base), None, &name)
            }
            Expr::Macro(call) => match call.mac.path.segments.last() {
                Some(last) if last.ident == "vec" => {
                    let list =
                        syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated;
                    let items = call.mac.parse_body_with(list);
                    let first = items.ok().and_then(|items| Some(self.type_of(items.first()?)));
                    Type::wrapped("Vec", first.unwrap_or_default())
                }
                Some(last) if last.ident == "format" => Type::named("String"),
                _ if sources
                    .rules(&scope.program, &names_of(&call.mac.path).pop().unwrap_or_default())
                    .is_some() =>
                {
                    Type::Unknown
                }
                _ => Type::other(),
            },
            Expr::Path(path) => {
                let names = names_of(&path.path);
                if let [name] = &names[..]
                    && let Some(variable) = self.variables.get(name)
                {
                    return variable.type_.clone();
                }
                if let Some(own) = sources.constants(scope, &names).first() {
                    return sources.type_(&own.scope, &own.type_);
                }
                match self.function_named(&names) {
                    Some(_) => Type::Function,
                    None => self.type_of_item(&names),
                }
            }
            Expr::Call(call) => self.type_of_call(call),
            Expr::MethodCall(call) => self.type_of_method(call),
            _ => Type::Unknown,
        }
    }
    /// What a method returns.
    pub(super) fn type_of_method(&self, call: &syn::ExprMethodCall) -> Type {
        let sources = &self.known.sources;
        let (name, receiver) = (call.method.to_string(), self.type_of(&call.receiver));
        match sources.method(&receiver, &name, Some(call.args.len() + 1)) {
            Some(Found::One(function)) => return sources.result(&function),
            Some(Found::Several(functions) | Found::Open(functions)) => {
                let first = functions.first();
                return first.map(|own| sources.result(own)).unwrap_or_default();
            }
            _ => {}
        }
        if let Some(turbofish) = &call.turbofish {
            let given = turbofish.args.first().and_then(|first| match first {
                syn::GenericArgument::Type(type_) => Some(self.read_type(type_)),
                _ => None,
            });
            return match (name.as_str(), given) {
                ("collect" | "sum" | "product", Some(given)) => given,
                ("parse", Some(given)) => Type::wrapped("Result", given),
                _ => self.type_of_parameters(turbofish),
            };
        }
        if name == "parse" {
            let program = self.scope.as_ref().map(|scope| &scope.program);
            let own = program.map(|one| sources.usual_methods(one, None, ("FromStr", "from_str")));
            let is_foreign = own.is_none_or(|own| own.is_empty());
            let error = if is_foreign { Type::other() } else { Type::Unknown };
            return Type::Other("Result".to_owned(), vec![Type::Unknown, error]);
        }
        if name == "collect"
            && let element @ Type::Own(..) = receiver.element()
        {
            return Type::wrapped("Vec", element);
        }
        let is_same = matches!(
            name.as_str(),
            "clone" | "as_ref" | "as_mut" | "borrow" | "borrow_mut" | "by_ref" | "to_owned"
        );
        if is_same && !matches!(receiver, Type::Other(..)) {
            return receiver;
        }
        // Rust finds out what these give.
        let is_open = matches!(
            name.as_str(),
            "collect" | "into" | "parse" | "product" | "sum" | "try_into" | "unwrap_or_default"
        );
        if let Some(known) = self.type_from_closure(&receiver, &name, &call.args) {
            return known;
        }
        match receiver.after(&name) {
            Some(known) => known,
            None if is_open || self.has_own(&call.args) => Type::Unknown,
            // `purses.sort_them()` can give a purse.
            None if receiver.is_foreign() && !receiver.may_be_own() => Type::foreign(),
            None if !receiver.may_be_own() => Type::other(),
            None => Type::Unknown,
        }
    }
    /// The type of the last expression of a block, where its own variables hide others.
    pub(super) fn type_of_block(
        &self,
        block: &syn::Block,
        prepare: impl FnOnce(&mut Self),
    ) -> Type {
        let mut inner = self.clone();
        prepare(&mut inner);
        if let Some(scope) = &mut inner.scope {
            self.known.sources.enter(scope, block, self.file.as_ref());
        }
        for statement in &block.stmts {
            match statement {
                syn::Stmt::Local(local) => {
                    let value = local.init.as_ref().map(|init| inner.value_of(&init.expr));
                    inner.bind_all(&local.pat, &value.unwrap_or_default());
                }
                syn::Stmt::Expr(expr, None) => return inner.type_of(expr),
                _ => {}
            }
        }
        Type::Unknown
    }
    /// What a method gives that takes its result from a closure: `till.map(|till| till.number)`.
    fn type_from_closure<'e>(
        &self,
        receiver: &Type,
        name: &str,
        args: impl IntoIterator<Item = &'e Expr>,
    ) -> Option<Type> {
        let args: Vec<&Expr> = args.into_iter().collect();
        if matches!(name, "fold" | "try_fold") {
            return args.first().map(|first| self.type_of(first));
        }
        let Type::Other(outer, _) = receiver else { return None };
        let (index, last) = args.iter().enumerate().next_back()?;
        if name == "zip" {
            let both = vec![receiver.element(), self.type_of(last).element()];
            return Some(Type::wrapped("Iter", Type::Tuple(both)));
        }
        let is_known = matches!(
            name,
            "and_then"
                | "filter_map"
                | "flat_map"
                | "map"
                | "map_err"
                | "map_or"
                | "map_or_else"
                | "then"
        );
        if !is_known {
            return None;
        }
        let result = match last {
            Expr::Closure(closure) => {
                let inputs = receiver.inputs_of(name, index, Type::default);
                let mut inner = self.clone();
                for (index, input) in closure.inputs.iter().enumerate() {
                    inner.bind(input, &inputs.get(index).cloned().unwrap_or_default());
                }
                inner.type_of(&closure.body)
            }
            // `.map_err(AshError::from_std)`
            Expr::Path(path) if name == "map_err" => {
                let names = names_of(&path.path);
                match self.function_named(&names) {
                    Some(function) => self.known.sources.result(&function),
                    None => self.type_of_item(&names[..names.len().saturating_sub(1)]),
                }
            }
            // `.filter_map(Result::ok)`, `.map(Purse::new)`
            Expr::Path(path) => match (&names_of(&path.path)[..], self.scope.as_ref()) {
                ([.., outer, _], _) if outer == "Result" || outer == "Option" => {
                    Type::wrapped("Option", receiver.element().unwrapped())
                }
                (names, Some(scope)) => match self.known.sources.function(scope, names, None) {
                    Found::One(function) => self.known.sources.result(&function),
                    _ => Type::Unknown,
                },
                _ => Type::Unknown,
            },
            _ => return None,
        };
        Some(match name {
            // The error stays the same.
            "map" if outer == "Result" => {
                Type::Other("Result".to_owned(), vec![result, receiver.behind().parameter(1)])
            }
            "map" => Type::wrapped(outer, result),
            "map_err" => {
                Type::Other("Result".to_owned(), vec![receiver.behind().parameter(0), result])
            }
            "filter_map" => Type::wrapped("Iter", result.unwrapped()),
            "flat_map" => Type::wrapped("Iter", result.element()),
            "then" => Type::wrapped("Option", result),
            _ => result,
        })
    }
    /// Whether something of the application, or a closure, is among the arguments: the result can be one then as well.
    fn has_own<'e>(&self, args: impl IntoIterator<Item = &'e Expr>) -> bool {
        args.into_iter().any(|arg| self.type_of(arg).may_be_own())
    }
    fn type_of_parameters(&self, given: &syn::AngleBracketedGenericArguments) -> Type {
        let types = given.args.iter().filter_map(|argument| match argument {
            syn::GenericArgument::Type(type_) => Some(self.read_type(type_)),
            _ => None,
        });
        let types: Vec<Type> = types.collect();
        // `load::<Till>()` can give a `Till`, or a `Result` with it.
        if types.iter().any(Type::may_be_own) { Type::Unknown } else { Type::other() }
    }
    /// The type of `Till`, `Till { .. }` or `Event::Paid`.
    pub(super) fn type_of_item(&self, names: &[String]) -> Type {
        let Some(scope) = &self.scope else { return Type::Unknown };
        if let Some(first) = names.first() {
            match self.known.sources.type_in_scope(scope, first) {
                Some(own) if names.len() == 1 => return own,
                // `Self::Gateway` is another type, and `Self::Paid` a variant.
                Some(own @ Type::Own(..)) if first == "Self" => return own,
                Some(_) => return Type::Unknown,
                None if self.known.sources.is_unknown_type(scope, first) => return Type::Unknown,
                None => {}
            }
        }
        match self.known.sources.resolve(scope, names) {
            Way::Item(place, _) => self.known.sources.type_of_place(&place, vec![]),
            Way::Elsewhere(_) => Type::other(),
            Way::Missing | Way::Unclear | Way::Module(..) => Type::Unknown,
        }
    }
    pub(super) fn type_of_call(&self, call: &syn::ExprCall) -> Type {
        let (Expr::Path(function), Some(scope)) = (&*call.func, &self.scope) else {
            return Type::Unknown;
        };
        let names = names_of(&function.path);
        let types: Vec<Type> = call.args.iter().map(|arg| self.type_of(arg)).collect();
        let first = || types.first().cloned().unwrap_or_else(Type::other);
        if let [name] = &names[..] {
            match name.as_str() {
                "Some" => return Type::Other("Option".to_owned(), vec![first()]),
                "Ok" => return Type::Other("Result".to_owned(), vec![first()]),
                name if self.variables.contains_key(name) => return Type::Unknown,
                _ => {}
            }
        }
        match self.known.sources.function(scope, &names, Some(types.len())) {
            Found::One(function) => return self.known.sources.result(&function),
            Found::Several(functions) | Found::Open(functions) => {
                let result = |own| self.known.sources.result(own);
                return functions.first().map(result).unwrap_or_default();
            }
            Found::Missing => return Type::Unknown,
            Found::Unknown | Found::Elsewhere => {}
        }
        match self.known.sources.resolve(scope, &names) {
            // `Till(1)`, `Till::default()`
            Way::Item(place, rest) => match self.known.sources.type_of_place(&place, vec![]) {
                // `type Shared<T> = Arc<T>;`
                Type::Other(outer, _) if rest == ["new"] && types.len() == 1 => {
                    Type::Other(outer, vec![first()])
                }
                type_ => type_,
            },
            Way::Elsewhere(path) => {
                let parameters = function.path.segments.last().map(|last| &last.arguments);
                if let Some(syn::PathArguments::AngleBracketed(given)) = parameters {
                    return self.type_of_parameters(given);
                }
                let names: Vec<&str> = path.iter().map(String::as_str).collect();
                match names[..] {
                    [.., "channel" | "sync_channel" | "unbounded_channel" | "unbounded"] => {
                        let of = |name| Type::wrapped(name, Type::Unknown);
                        Type::Tuple(vec![of("Sender"), of("Receiver")])
                    }
                    [.., "iter", "once" | "repeat"] => Type::wrapped("Iter", first()),
                    // `Arc::clone(&till)`, `std::mem::take(&mut till)`
                    [.., outer, name] if name == "clone" || outer == "mem" && name != "swap" => {
                        first()
                    }
                    // `Arc::new(till)`
                    [.., outer, new] if new == "new" && types.len() == 1 => {
                        Type::wrapped(outer, first())
                    }
                    // `HashMap::new()`
                    [.., outer, new]
                        if matches!(new, "new" | "with_capacity" | "default")
                            && outer.starts_with(char::is_uppercase)
                            && !types.iter().any(Type::may_be_own) =>
                    {
                        Type::new_of(outer)
                    }
                    _ if types.iter().any(Type::may_be_own) => Type::Unknown,
                    _ => Type::other(),
                }
            }
            _ => Type::Unknown,
        }
    }

    // --------------------------------------------------------------------------------- What is what

    /// What an expression is about: the resource of a query, record or changeset, and its action.
    pub(super) fn about(&self, expr: &Expr) -> Variable {
        match expr {
            Expr::Path(path) => {
                let names = self.full_path(&path.path);
                let Some(name) = names.last() else { return Variable::default() };
                if let Some(known) =
                    path.path.get_ident().and_then(|name| self.variables.get(&name.to_string()))
                {
                    return known.clone();
                }
                Variable { resource: self.known.resource_by_name(name), ..Variable::default() }
            }
            Expr::Reference(inner) => self.about(&inner.expr),
            Expr::Try(inner) => self.about(&inner.expr),
            Expr::Paren(inner) => self.about(&inner.expr),
            // `order.clone()`, `Order::query().filter(..)`
            // `Opts::new().action("open")`
            Expr::MethodCall(call) if call.method == "action" && call.args.len() == 1 => {
                self.with_action(self.about(&call.receiver), &call.args[0])
            }
            // `opts! { action: "open" }`
            Expr::Macro(call)
                if names_of(&call.mac.path).last().is_some_and(|name| name == "opts") =>
            {
                match option_of(&call.mac.tokens, "action") {
                    Some(action) => self.with_action(Variable::default(), &action),
                    None => Variable::default(),
                }
            }
            Expr::MethodCall(call) => {
                let about = self.about(&call.receiver);
                let is_same = !matches!(
                    call.method.to_string().as_str(),
                    "value" | "field" | "get_attribute" | "get_argument" | "len" | "is_empty"
                );
                match is_same {
                    true => Variable {
                        code: about.code.map(|_| code(expr)),
                        callable: None,
                        sql: None,
                        ..about
                    },
                    false => Variable::default(),
                }
            }
            Expr::Call(call) => {
                let Expr::Path(function) = &*call.func else { return Variable::default() };
                let path = self.full_path(&function.path);
                let names: Vec<&str> = path.iter().map(String::as_str).collect();
                match names[..] {
                    [.., resource, "query"] => {
                        let resource = self.known.resource_by_name(resource);
                        Variable {
                            code: resource.map(|_| code(expr)),
                            resource,
                            ..Variable::default()
                        }
                    }
                    // `Changeset::new(Order)`, `Query::new(Order)`
                    [.., "Changeset" | "ActionInput" | "Query", "new"] => Variable {
                        resource: call.args.first().and_then(|arg| self.about(arg).resource),
                        ..Variable::default()
                    },
                    [.., "Changeset" | "ActionInput", name] if name.starts_with("for_") => {
                        let resource = call.args.first().and_then(|arg| self.about(arg).resource);
                        let about =
                            Variable { resource, code: Some(code(expr)), ..Variable::default() };
                        match call.args.get(1) {
                            Some(action) => self.with_action(about, action),
                            None => about,
                        }
                    }
                    // The records that a query gives are of the same resource.
                    [
                        "ash",
                        "read" | "read_one" | "read_first" | "get" | "get_optional" | "first"
                        | "load" | "reload" | "create" | "create_input" | "update" | "update_input",
                    ] => {
                        let resource = call.args.first().and_then(|arg| self.about(arg).resource);
                        Variable { resource, ..Variable::default() }
                    }
                    _ => Variable::default(),
                }
            }
            _ => Variable::default(),
        }
    }
    pub(super) fn with_action(&self, about: Variable, name: &Expr) -> Variable {
        let action = self.name_in(name).map(|name| Atom::new(&name));
        Variable { is_any_action: action.is_none(), action, ..about }
    }
    /// A name that the code says: `"open"`, `atom!("open")`, or a constant with one of these.
    fn name_in(&self, expr: &Expr) -> Option<String> {
        match expr {
            Expr::Lit(_) => literal_text(expr),
            Expr::Reference(inner) => self.name_in(&inner.expr),
            Expr::Macro(call) if call.mac.path.segments.last()?.ident == "atom" => {
                literal_text(&call.mac.parse_body().ok()?)
            }
            Expr::Call(call) => match &*call.func {
                Expr::Path(path)
                    if names_of(&path.path).ends_with(&["Atom".into(), "new".into()]) =>
                {
                    self.name_in(call.args.first()?)
                }
                _ => None,
            },
            Expr::Path(path) => {
                let names = names_of(&path.path);
                match &self.known.sources.constants(self.scope.as_ref()?, &names)[..] {
                    [constant] => self.known.sources.text(constant),
                    _ => None,
                }
            }
            _ => None,
        }
    }
    /// A path as it would be without imports that shorten it.
    pub(super) fn full_path(&self, path: &syn::Path) -> Vec<String> {
        let names = names_of(path);
        match &self.scope {
            Some(scope) => self.known.sources.full_path(scope, &names),
            None => names,
        }
    }
}
/// The value of one of the options in `opts! { name: value, .. }`.
fn option_of(tokens: &TokenStream, name: &str) -> Option<Expr> {
    let mut parts = tokens.clone().into_iter();
    loop {
        // Commas inside of a value belong to a group, except for those of closures and types.
        let option: Vec<TokenTree> = parts
            .by_ref()
            .take_while(|part| !matches!(part, TokenTree::Punct(sign) if sign.as_char() == ','))
            .collect();
        match &option[..] {
            [] => return None,
            [TokenTree::Ident(own), TokenTree::Punct(sign), value @ ..]
                if own == name && sign.as_char() == ':' =>
            {
                return syn::parse2(value.iter().cloned().collect()).ok();
            }
            _ => {}
        }
    }
}
