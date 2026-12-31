//! Code of the application that runs without a call of its own: operators, `From` behind a `?`, `Display` in a text, `Drop`,
//! and what other crates do with a value that they get.
//!
//! Nearly all of it only computes something, and then nothing is said about it. The rest is what nobody expects in a review.

use super::calls::Target;
use super::names::{Found, Function, Owner, last_name};
use super::rust::{Walker, code};
use super::types::{Type, is_container, is_pointer};
use crate::blueprint::{Node, NodeKind};
use crate::phrases;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{BinOp, Expr, ExprTry, Lit, Token, UnOp};

/// A trait that other code calls, and its function.
pub(super) type Usual = (&'static str, &'static str);
/// Traits that are mostly derived. What that makes calls the same for all fields.
const DERIVED: [&str; 7] = ["Clone", "Debug", "Default", "Hash", "Ord", "PartialEq", "PartialOrd"];
pub(super) fn behind_operator(op: &BinOp) -> Option<Usual> {
    Some(match op {
        BinOp::Add(_) => ("Add", "add"),
        BinOp::Sub(_) => ("Sub", "sub"),
        BinOp::Mul(_) => ("Mul", "mul"),
        BinOp::Div(_) => ("Div", "div"),
        BinOp::Rem(_) => ("Rem", "rem"),
        BinOp::BitAnd(_) => ("BitAnd", "bitand"),
        BinOp::BitOr(_) => ("BitOr", "bitor"),
        BinOp::BitXor(_) => ("BitXor", "bitxor"),
        BinOp::Shl(_) => ("Shl", "shl"),
        BinOp::Shr(_) => ("Shr", "shr"),
        BinOp::Eq(_) | BinOp::Ne(_) => ("PartialEq", "eq"),
        BinOp::Lt(_) | BinOp::Le(_) | BinOp::Gt(_) | BinOp::Ge(_) => ("PartialOrd", "partial_cmp"),
        BinOp::AddAssign(_) => ("AddAssign", "add_assign"),
        BinOp::SubAssign(_) => ("SubAssign", "sub_assign"),
        BinOp::MulAssign(_) => ("MulAssign", "mul_assign"),
        BinOp::DivAssign(_) => ("DivAssign", "div_assign"),
        BinOp::RemAssign(_) => ("RemAssign", "rem_assign"),
        BinOp::BitAndAssign(_) => ("BitAndAssign", "bitand_assign"),
        BinOp::BitOrAssign(_) => ("BitOrAssign", "bitor_assign"),
        BinOp::BitXorAssign(_) => ("BitXorAssign", "bitxor_assign"),
        BinOp::ShlAssign(_) => ("ShlAssign", "shl_assign"),
        BinOp::ShrAssign(_) => ("ShrAssign", "shr_assign"),
        _ => return None,
    })
}
/// Whether the code does not say enough about a type to leave out others.
pub(super) fn is_unclear(type_: &Type) -> bool {
    !type_.is_foreign() && !matches!(type_, Type::Own(..) | Type::Trait(_))
}

impl Walker<'_> {
    /// The functions that a trait of another crate has for a type and that do something. The second part is whether it can only
    /// be one of them.
    pub(super) fn usual(&self, type_: &Type, usual: Usual) -> (Vec<Function>, bool) {
        let Some(scope) = &self.scope else { return (vec![], true) };
        let sources = &self.known.sources;
        let type_ = type_.behind();
        let is_clear = !is_unclear(type_);
        let mut found = sources.usual_methods(&scope.program, is_clear.then_some(type_), usual);
        if found.is_empty() && DERIVED.contains(&usual.0) {
            found = self.usual_of_fields(type_, usual, &mut vec![]);
        }
        found.retain(|function| self.acts(function));
        (found, is_clear)
    }
    /// What `#[derive(Clone)]` calls: the same for all fields.
    fn usual_of_fields(&self, type_: &Type, usual: Usual, seen: &mut Vec<Type>) -> Vec<Function> {
        let (Type::Own(place, _), Some(scope)) = (type_, &self.scope) else { return vec![] };
        if seen.iter().any(|other| other.is_same(type_)) {
            return vec![];
        }
        seen.push(type_.clone());
        let sources = &self.known.sources;
        let mut found = vec![];
        for field in sources.fields_of(place).iter().flat_map(own_types) {
            let own = sources.usual_methods(&scope.program, Some(&field), usual);
            match own.is_empty() {
                true => found.extend(self.usual_of_fields(&field, usual, seen)),
                false => found.extend(own),
            }
        }
        found
    }
    /// What happens when something uses a trait of a type without saying so.
    pub(super) fn implied(&mut self, type_: &Type, usual: Usual, at: &impl Spanned) -> Vec<Node> {
        let (found, is_certain) = self.usual(type_, usual);
        match is_certain {
            // Those of several fields are all called.
            true => found
                .into_iter()
                .flat_map(|own| self.run(Target::One(own), usual.1, vec![], at))
                .collect(),
            false if found.is_empty() => vec![],
            false => self.run(Target::Unsure(found), usual.1, vec![], at),
        }
    }
    /// `total + till`, `till == other` or `total += till`
    pub(super) fn operator(&mut self, op: &BinOp, left: &Expr, at: &impl Spanned) -> Vec<Node> {
        match behind_operator(op) {
            Some(usual) => self.implied(&self.type_of(left), usual, at),
            None => vec![],
        }
    }
    /// `-till`, `!till` or `*till`
    pub(super) fn unary(&mut self, op: &UnOp, value: &Expr, at: &impl Spanned) -> Vec<Node> {
        let usual = match op {
            UnOp::Deref(_) => ("Deref", "deref"),
            UnOp::Not(_) => ("Not", "not"),
            UnOp::Neg(_) => ("Neg", "neg"),
            _ => return vec![],
        };
        self.implied(&self.type_of(value), usual, at)
    }
    /// What `?` calls to make the error of the function out of another one.
    pub(super) fn question(&mut self, at: &ExprTry) -> Vec<Node> {
        let type_ = self.type_of(&at.expr);
        let failed = match type_.behind() {
            Type::Other(name, _) if name == "Option" => return vec![],
            Type::Other(name, _) if name == "Result" => type_.behind().parameter(1),
            Type::Unknown => Type::Unknown,
            // `Poll`, or one of another crate
            _ => return vec![],
        };
        let wanted = self.error.clone();
        if !is_unclear(&failed) && failed.is_same(&wanted) {
            return vec![];
        }
        let (mut found, is_certain) = self.usual(&wanted, ("From", "from"));
        found.retain(|function| self.takes(function, &failed) != Some(false));
        let target = match found.len() {
            0 => return vec![],
            1 if is_certain && self.takes(&found[0], &failed) == Some(true) => {
                found.pop().map_or(Target::Elsewhere, Target::One)
            }
            _ => Target::Unsure(found),
        };
        self.run(target, "from", vec![], at)
    }
    /// Whether the first argument of a function can have a type.
    pub(super) fn takes(&self, function: &Function, type_: &Type) -> Option<bool> {
        let Some(syn::FnArg::Typed(input)) = function.signature.inputs.first() else { return None };
        let sources = &self.known.sources;
        let input = sources.type_(&sources.scope_of(function), &input.ty);
        // What only other crates have made is not of the application.
        if type_.is_from_elsewhere() && matches!(input, Type::Own(..)) {
            return Some(false);
        }
        (!is_unclear(&input) && !is_unclear(type_)).then(|| type_.is_like(&input))
    }

    // ------------------------------------------------------------------------------------- Texts

    /// What `format!("{till} and {:?}", other)` calls for each place. `args` are those of the macro.
    pub(super) fn formatted(&mut self, args: &Punctuated<Expr, Token![,]>) -> Vec<Node> {
        let text = args.iter().enumerate().find_map(|(index, arg)| match arg {
            Expr::Lit(literal) => match &literal.lit {
                Lit::Str(text) => Some((index, text.value(), arg)),
                _ => None,
            },
            _ => None,
        });
        let Some((index, text, at)) = text else { return vec![] };
        let others: Vec<&Expr> = args.iter().skip(index + 1).collect();
        let named = |name: &str| {
            others.iter().find_map(|arg| match arg {
                Expr::Assign(own) if code(&own.left) == name => Some(&*own.right),
                _ => None,
            })
        };
        let (mut nodes, mut next) = (vec![], 0);
        for place in text.replace("{{", "").split('{').skip(1) {
            let place = place.split('}').next().unwrap_or_default();
            let (name, format) = place.split_once(':').unwrap_or((place, ""));
            let name = name.trim();
            let value = match name.parse::<usize>() {
                _ if name.is_empty() => {
                    next += 1;
                    others.get(next - 1).copied()
                }
                Ok(index) => others.get(index).copied(),
                Err(_) => named(name),
            };
            let type_ = match (value, self.variables.get(name)) {
                (Some(value), _) => self.type_of(value),
                (None, Some(variable)) => variable.type_.clone(),
                (None, None) => continue,
            };
            let usual = if format.contains('?') { ("Debug", "fmt") } else { ("Display", "fmt") };
            match value {
                Some(value) => nodes.extend(self.implied(&type_, usual, value)),
                None => nodes.extend(self.implied(&type_, usual, at)),
            }
        }
        nodes
    }
    /// `%till` and `?till` in the macros of `tracing`
    pub(super) fn traced(&mut self, value: &Expr, is_debug: bool) -> Vec<Node> {
        let usual = if is_debug { ("Debug", "fmt") } else { ("Display", "fmt") };
        let mut nodes = self.inside(value);
        nodes.extend(self.implied(&self.type_of(value), usual, value));
        nodes
    }

    // -------------------------------------------------------------------------------------- Drop

    /// Says at the place where a value is made what happens when nobody needs it any more. Where that is depends on who has it
    /// then, but it is always after this.
    pub(super) fn made(&mut self, type_: &Type, at: &impl Spanned) -> Vec<Node> {
        let Type::Own(place, _) = type_ else { return vec![] };
        let (mut found, _) = self.usual(type_, ("Drop", "drop"));
        let Some(function) = found.pop() else { return vec![] };
        let title = phrases::DROPPED.with([("name", place.name.as_str().into())]);
        let node = self.node(NodeKind::Hook, title, at);
        let inside = self.follow(&function, at);
        vec![node.inside(None, inside)]
    }
    /// The same for a value of the application that another crate makes: `from_str::<Till>(text)`.
    pub(super) fn made_elsewhere(
        &mut self,
        result: &Type,
        given: &[Type],
        at: &impl Spanned,
    ) -> Vec<Node> {
        let mut nodes = vec![];
        for type_ in own_types(result) {
            let is_new = !given
                .iter()
                .flat_map(own_types)
                .any(|own| own.is_same(&type_) || is_unclear(&own));
            if is_new {
                // `impl Deserialize for Till`
                let functions = self.known.sources.functions_for_others(&type_).into_iter();
                let makes_it =
                    |own: &Function| own.signature.receiver().is_none() && self.acts(own);
                for function in functions.filter(makes_it).collect::<Vec<_>>() {
                    let name = function.name.clone();
                    nodes.extend(self.run(Target::One(function), &name, vec![], at));
                }
                nodes.extend(self.made(&type_, at));
            }
        }
        nodes
    }

    /// The same when only a declaration says what is made: `let coupon: Coupon = from_str(text)?`. Another crate has probably
    /// done it, but nobody knows here which code of the type it has used for that.
    pub(super) fn made_as(
        &mut self,
        declared: &Type,
        found: &Type,
        at: &impl Spanned,
    ) -> Vec<Node> {
        if !own_types(found).is_empty() || !is_unclear(found.behind()) {
            return vec![];
        }
        let mut nodes = vec![];
        for type_ in own_types(declared) {
            let mut makers = self.known.sources.functions_for_others(&type_);
            makers.retain(|own| own.signature.receiver().is_none() && self.acts(own));
            if !makers.is_empty() {
                nodes.extend(self.run(Target::Unsure(makers), "", vec![], at));
            }
            nodes.extend(self.made(&type_, at));
        }
        nodes
    }

    // ----------------------------------------------------------------------------- Other crates

    /// What another crate can call when it gets values of these types, because of the traits that they have. Of types that are
    /// only `named`, as in `register::<ChargeJob>()`, it can also make values.
    pub(super) fn callbacks(
        &mut self,
        types: &[Type],
        named: &[Type],
        at: &impl Spanned,
    ) -> Vec<Node> {
        let mut found: Vec<Function> = vec![];
        let given = types.iter().flat_map(own_types).map(|type_| (type_, true));
        let named = named.iter().flat_map(own_types).map(|type_| (type_, false));
        for (type_, is_value) in given.chain(named) {
            let functions = self.known.sources.functions_for_others(&type_).into_iter();
            found.extend(functions.filter(|function| {
                let is_method = function.signature.receiver().is_some();
                (is_method || !is_value) && self.acts(function)
            }));
        }
        let mut seen = vec![];
        found.retain(|function| {
            let is_new = !seen.contains(&function.id());
            seen.push(function.id());
            is_new
        });
        let nodes = found.into_iter().flat_map(|own| {
            let name = own.name.clone();
            self.run(Target::One(own), &name, vec![], at)
        });
        nodes.collect()
    }
    /// What a collection does to find or sort what is in it, and what is `given`.
    pub(super) fn compared(
        &mut self,
        collection: &Type,
        given: &[Type],
        method: &str,
        at: &impl Spanned,
    ) -> Vec<Node> {
        let Type::Other(name, _) = collection.behind() else { return vec![] };
        let finds = matches!(
            method,
            "contains"
                | "contains_key"
                | "entry"
                | "extend"
                | "get"
                | "get_mut"
                | "insert"
                | "remove"
                | "take"
        );
        let usual: &[Usual] = match method {
            "sort" | "sort_unstable" | "binary_search" | "max" | "min" => &[("Ord", "cmp")],
            "is_sorted" => &[("PartialOrd", "partial_cmp")],
            "push" | "pop" if name.ends_with("Heap") => &[("Ord", "cmp")],
            _ if finds && name.starts_with("BTree") => &[("Ord", "cmp")],
            _ if finds && (name.ends_with("Map") || name.ends_with("Set")) => {
                &[("Hash", "hash"), ("PartialEq", "eq")]
            }
            "contains" | "dedup" => &[("PartialEq", "eq")],
            _ => return vec![],
        };
        let mut types: Vec<Type> = vec![];
        for type_ in std::iter::once(collection).chain(given).flat_map(own_types) {
            if !types.iter().any(|other| other.is_same(&type_)) {
                types.push(type_);
            }
        }
        let mut nodes = vec![];
        for type_ in &types {
            for usual in usual {
                nodes.extend(self.implied(type_, *usual, at));
            }
        }
        nodes
    }
    /// Whether a method was found behind the `Deref` of a type, which then runs as well.
    pub(super) fn is_behind_deref(&self, type_: &Type, target: &Target) -> bool {
        let (Type::Own(place, _), Target::One(function)) = (type_.behind(), target) else {
            return false;
        };
        let is_own = match &*function.owner {
            Owner::Type { type_, .. } => last_name(type_) == place.name,
            _ => true,
        };
        !is_own
            && !matches!(
                self.known.sources.method(&Type::Own(place.clone(), vec![]), "deref", Some(1)),
                None | Some(Found::Elsewhere)
            )
    }
}

/// The types of the application in a type: `Till` for `Arc<Mutex<Till>>`.
pub(super) fn own_types(type_: &Type) -> Vec<Type> {
    match type_ {
        Type::Own(..) => vec![type_.clone()],
        Type::Other(_, inner) | Type::Tuple(inner) => inner.iter().flat_map(own_types).collect(),
        _ => vec![],
    }
}
/// Whether a function or method of another crate only keeps what it gets, or is one of the standard library that never calls
/// back.
pub(super) fn only_keeps(name: &str) -> bool {
    is_container(name)
        || is_pointer(name)
        || matches!(
            name,
            "str" | "String" | "number" | "Wrapping" | "Reverse" | "Instant" | "Duration"
        )
}
