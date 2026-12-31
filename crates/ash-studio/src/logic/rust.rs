//! What a Rust function does.

use super::calls::{Budget, Shared, Target, one_of};
use super::names::{Constant, Place, Scope, Way, names_of};
use super::source::{File, Weight};
use super::types::Type;
use super::values::{Callable, Sql, Variable};
use super::{compact, sql};
use crate::blueprint::{Link, Node, NodeBranch, NodeKind, Source};
use crate::known::Known;
use crate::phrases::{self, Phrase, Text};
use crate::{text, titles};
use ash::resource::ActionType;
use ash::{Atom, Resource};
use ash_api::Status;
use proc_macro2::{TokenStream, TokenTree};
use std::collections::HashMap;
use std::rc::Rc;
use syn::parse::{ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{
    Block, Expr, ExprCall, ExprClosure, ExprMethodCall, Lit, Local, Macro, Pat, Stmt, Token,
};

/// Macros with a text that has places for values.
const FORMATS: [&str; 18] = [
    "anyhow",
    "debug",
    "eprint",
    "eprintln",
    "error",
    "event",
    "format",
    "format_args",
    "info",
    "log",
    "print",
    "println",
    "span",
    "trace",
    "warn",
    "write",
    "writeln",
    "eyre",
];
/// The names in a definition that have a function behind them, and what is said about it when there are several.
const HANDLERS: [&str; 17] = [
    "change",
    "validate",
    "prepare",
    "run",
    "undo",
    "compensate",
    "backoff",
    "matches",
    "calculation",
    "manual",
    "filter",
    "before_action",
    "after_action",
    "before_transaction",
    "after_transaction",
    "error_handler",
    "modify_query",
];

pub(super) fn of_definition(known: &Known, file: &str, line: u32, code: &str) -> Vec<Node> {
    let Ok(tokens) = code.parse::<TokenStream>() else { return vec![] };
    let mut found = vec![];
    handlers(tokens, 0, &mut found);
    let source = known.sources.file(file);
    let column = source.as_ref().and_then(|source| source.column_of(line, code));
    let walker = || {
        let offset = line.saturating_sub(1);
        let mut walker = Walker { column, ..Walker::new(known, source.clone(), file, offset) };
        walker.scope = source
            .as_ref()
            .map(|source| Scope::new(source.program.clone(), source.module_at(line)));
        walker
    };
    // `change set_attribute(..)` is known already, and `change charge(..)` is a function of the application.
    found.retain(|(_, expr)| match expr {
        Expr::Call(call) => matches!(&*call.func, Expr::Path(path)
            if walker().function_named(&names_of(&path.path)).is_some()),
        _ => true,
    });
    let mut nodes = vec![];
    let several = found.len() > 1;
    for (name, expr) in found {
        let makes_errors = name == "error_handler";
        let inside = Walker { makes_errors, ..walker() }.handler(&expr);
        match several {
            true if inside.is_empty() => {}
            true => nodes.push(Node::new(NodeKind::Hook, Text::own(name)).inside(None, inside)),
            false => nodes = inside,
        }
    }
    nodes
}
/// The closures and names of functions in a definition. Steps inside of a step are not a part of it.
fn handlers(tokens: TokenStream, depth: usize, found: &mut Vec<(String, Expr)>) {
    let mut rest: Vec<TokenTree> = tokens.into_iter().collect();
    rest.reverse();
    let mut before = String::new();
    while let Some(token) = rest.pop() {
        match &token {
            TokenTree::Ident(name) if HANDLERS.contains(&name.to_string().as_str()) => {
                let name = name.to_string();
                // `matches? |x| ..`
                let marked = rest.pop_if(
                    |next| matches!(next, TokenTree::Punct(p) if matches!(p.as_char(), '?' | ':')),
                );
                // `undo :always` has the name of something that Ash knows.
                let is_atom = matches!((&marked, rest.last()), (Some(mark), Some(TokenTree::Ident(name)))
                    if mark.span().end() == name.span().start());
                if is_atom {
                    rest.pop();
                    continue;
                }
                let following: TokenStream = rest.iter().rev().cloned().collect();
                let parsed = (|input: ParseStream<'_>| {
                    let is_function = input.peek(Token![|])
                        || input.peek(Token![||])
                        || input.peek(Token![move])
                        || input.peek(syn::Ident);
                    if !is_function {
                        return Err(input.error("no function"));
                    }
                    let expr: Expr = input.call(Expr::parse_without_eager_brace)?;
                    let rest: TokenStream = input.parse()?;
                    Ok((expr, rest))
                })
                .parse2(following);
                if let Ok((expr, following)) = parsed {
                    // `before_action(..)` has its function inside.
                    match &expr {
                        Expr::Call(call) if is_hook(&call.func) => {
                            let args = call.args.first().cloned();
                            found.extend(args.map(|arg| (name.clone(), arg)));
                        }
                        Expr::Closure(_) | Expr::Path(_) | Expr::Call(_) => {
                            found.push((name.clone(), expr));
                        }
                        // Types with options
                        _ => {}
                    }
                    rest = following.into_iter().collect();
                    rest.reverse();
                } else if marked.is_none()
                    && let Some(TokenTree::Group(group)) = rest.last()
                {
                    let group = group.stream();
                    rest.pop();
                    if let Ok(expr) = syn::parse2::<Expr>(group) {
                        found.push((name, expr));
                    }
                }
                before.clear();
            }
            TokenTree::Group(group) if depth == 0 => {
                // Options are in the only block of a definition. `step :a { .. }` inside of it is another one.
                handlers(group.stream(), depth + 1, found);
            }
            other => before = other.to_string(),
        }
    }
}
/// Where an option of an action is in the text of its definition, as a line that begins at 1, and its text.
pub(super) fn option(code: &str, name: &str) -> Option<(u32, String)> {
    let tokens = code.parse::<TokenStream>().ok()?;
    // Options are in the only block of a definition.
    let block = tokens.into_iter().find_map(|token| match token {
        TokenTree::Group(group) if group.delimiter() == proc_macro2::Delimiter::Brace => {
            Some(group)
        }
        _ => None,
    })?;
    let mut tokens = block.stream().into_iter();
    let first = tokens.find(|token| matches!(token, TokenTree::Ident(ident) if ident == name))?;
    let mut rest = tokens.peekable();
    // `error_handler: refuse`
    rest.next_if(|next| matches!(next, TokenTree::Punct(punct) if punct.as_char() == ':'));
    let value = |input: ParseStream<'_>| {
        let expr = input.call(Expr::parse_without_eager_brace)?;
        input.parse::<TokenStream>()?;
        Ok(expr)
    };
    let value = value.parse2(rest.collect()).ok()?;
    let line = u32::try_from(first.span().start().line).ok()?;
    let text = value.span().source_text()?;
    // The name and the function can be on different lines, and the lines have to stay right.
    let between = value.span().start().line.saturating_sub(first.span().start().line);
    let between = if between == 0 { " ".to_owned() } else { "\n".repeat(between) };
    Some((line, format!("{name}{between}{text}")))
}
fn is_hook(function: &Expr) -> bool {
    let Expr::Path(path) = function else { return false };
    let name = path.path.segments.last().map(|last| last.ident.to_string()).unwrap_or_default();
    matches!(
        name.as_str(),
        "before_action" | "after_action" | "before_transaction" | "after_transaction"
    )
}

pub(super) fn of_type(known: &Known, near: &str, type_: &str) -> Vec<Node> {
    let Some(file) = known.sources.file(near) else { return vec![] };
    let (mut types, is_there) = known.sources.implementation(&file, type_);
    let walker = Walker::new(known, Some(file.clone()), &file.name, 0);
    let nothing = |reason: Text| {
        let node = Node::new(NodeKind::Unseen, phrases::UNSEEN).code(type_);
        vec![Node { note: Some(reason), ..node }]
    };
    let functions = match types.len() {
        0 if !is_there && known.sources.is_of_application(&file, type_) => {
            return nothing(phrases::UNSEEN_NOT_FOUND.into());
        }
        0 | 1 => types.pop().unwrap_or_default(),
        _ => return nothing(one_of(&types.concat())),
    };
    let several = functions.len() > 1;
    let mut nodes = vec![];
    for function in functions {
        // The page shows it as a step, so there is no call that could be marked.
        let inside = walker.clone().follow(&function, &function.signature.ident);
        match several {
            true if inside.is_empty() => {}
            true => {
                let title = Text::own(&function.name);
                nodes.push(Node::new(NodeKind::Hook, title).inside(None, inside));
            }
            false => nodes = inside,
        }
    }
    nodes
}

#[derive(Clone)]
pub(super) struct Walker<'a> {
    pub known: &'a Known,
    pub file: Option<Rc<File>>,
    pub file_name: String,
    /// The line in the file before the first one of the code.
    pub offset: u32,
    /// Where the first line of the code begins, when it is a part of the file.
    pub column: Option<usize>,
    /// What the names in the code mean. Nothing without the file.
    pub scope: Option<Scope>,
    pub variables: HashMap<String, Variable>,
    /// The functions that were followed to get here.
    pub path: Vec<String>,
    pub budget: Shared,
    /// It is only asked whether a function does something.
    pub probes: bool,
    /// Whether there was a function of another crate, which has no node of its own.
    pub passes_over: bool,
    /// The type of the errors that the function returns, which `?` makes out of others.
    pub error: Type,
    /// Whether what it returns is an error, as in an `error_handler`.
    pub makes_errors: bool,
    /// Whether the function that is followed next is such a handler, and not one that it calls.
    pub is_handler: bool,
    /// Whether it is an expression that makes an error, whose texts are for people.
    pub is_error: bool,
    /// Whether a result belongs to a decision, so that it says something also when it is only a number.
    pub decides: bool,
    /// Whether a result is the value of a variable, and not that of the function.
    pub is_value: bool,
}
impl<'a> Walker<'a> {
    pub fn new(known: &'a Known, file: Option<Rc<File>>, name: &str, offset: u32) -> Self {
        Walker {
            known,
            file,
            file_name: name.to_owned(),
            offset,
            column: Some(0),
            scope: None,
            variables: HashMap::new(),
            path: vec![],
            budget: Rc::new(Budget::default()),
            probes: false,
            passes_over: false,
            error: Type::Unknown,
            makes_errors: false,
            is_handler: false,
            is_error: false,
            decides: false,
            is_value: false,
        }
    }
    pub fn node(&mut self, kind: NodeKind, title: impl Into<Text>, at: &impl Spanned) -> Node {
        if !self.probes {
            self.budget.count.update(|count| count + 1);
        }
        let line = u32::try_from(at.span().start().line).unwrap_or_default();
        let source = Source { file: self.file_name.clone(), line: self.offset + line, code: None };
        Node { source: Some(source), ..Node::new(kind, title) }
    }
    /// Whether nothing else can be shown. The first time, there is a node that says so.
    pub(super) fn is_over(&mut self, at: &impl Spanned) -> Option<Vec<Node>> {
        if self.probes || self.budget.count.get() <= self.known.limits.nodes {
            return None;
        }
        match self.budget.is_cut.replace(true) {
            true => Some(vec![]),
            false => Some(vec![self.unseen(phrases::UNSEEN_LONG, at)]),
        }
    }

    /// A closure, or the name of a function, that Ash calls.
    fn handler(&mut self, expr: &Expr) -> Vec<Node> {
        match expr {
            Expr::Closure(closure) => {
                let of_ash = Type::of_ash();
                closure.inputs.iter().for_each(|input| self.bind(input, &of_ash));
                self.error = Type::named("AshError");
                self.body(&closure.body, true)
            }
            Expr::Path(path) => match self.target(path, None) {
                Target::One(function) => {
                    self.is_handler = self.makes_errors;
                    let nodes = self.follow(&function, expr);
                    self.is_handler = false;
                    nodes
                }
                target => {
                    let name = names_of(&path.path).join("::");
                    self.run(target, &name, vec![], expr)
                }
            },
            other => self.body(other, true),
        }
    }

    // ---------------------------------------------------------------------------------- Statements

    /// `is_result` is whether its value is what the function returns.
    pub(super) fn body(&mut self, expr: &Expr, is_result: bool) -> Vec<Node> {
        match expr {
            Expr::Block(block) => self.block(&block.block, is_result),
            expr => self.statement(expr, is_result),
        }
    }
    pub(super) fn block(&mut self, block: &Block, is_result: bool) -> Vec<Node> {
        let outer = (self.variables.clone(), self.scope.clone());
        if let Some(scope) = &mut self.scope {
            self.known.sources.enter(scope, block, self.file.as_ref());
        }
        let mut nodes = vec![];
        let last = block.stmts.len().saturating_sub(1);
        for (index, statement) in block.stmts.iter().enumerate() {
            if let Some(last) = self.is_over(statement) {
                nodes.extend(last);
                break;
            }
            match statement {
                Stmt::Local(local) => nodes.extend(self.local(local)),
                Stmt::Expr(expr, end) => {
                    let is_value = is_result && index == last && end.is_none();
                    nodes.extend(self.statement(expr, is_value));
                }
                Stmt::Macro(call) => nodes.extend(self.macro_(&call.mac)),
                Stmt::Item(_) => {}
            }
        }
        (self.variables, self.scope) = outer;
        nodes
    }
    fn local(&mut self, local: &Local) -> Vec<Node> {
        let Some(init) = &local.init else {
            self.bind(&local.pat, &Type::Unknown);
            return vec![];
        };
        if let Some(nodes) = self.local_function(&local.pat, &init.expr) {
            return nodes;
        }
        let name = names_in(&local.pat);
        let mut about =
            Variable { type_: self.type_of(&init.expr), callable: None, ..self.about(&init.expr) };
        let is_draft = about.code.is_some();
        let outer = std::mem::replace(&mut self.is_value, true);
        let mut nodes = self.inside(&init.expr);
        self.is_value = outer;
        // `let discount = match level { .. }`
        if matches!(&*init.expr, Expr::If(_) | Expr::Match(_)) && !nodes.is_empty() {
            let title = phrases::COMPUTE.with([("name", name.join(", ").into())]);
            nodes = vec![self.node(NodeKind::Compute, title, local).inside(None, nodes)];
        }
        if !is_draft
            && let Some(resource) = nodes.iter().rev().find_map(|node| self.resource_of(node))
        {
            about =
                Variable { resource: Some(resource), type_: about.type_, ..Variable::default() };
        }
        about.sql = self.sql_in(&init.expr, &nodes);
        // A query or changeset is a part of what is done with it.
        let is_new = nodes.is_empty() && !is_draft && init.diverge.is_none();
        if is_new && !is_plain(&init.expr) {
            let title = match name.is_empty() {
                true => phrases::ALSO_RUNS.into(),
                false => phrases::COMPUTE.with([("name", name.join(", ").into())]),
            };
            let has_effect = self.has_effect(&init.expr, name.is_empty());
            let node = self.node(NodeKind::Compute, title, local).code(code(&init.expr));
            nodes.push(Node { has_effect, ..node });
        }
        if let Pat::Type(typed) = &local.pat {
            let declared = self.read_type(&typed.ty);
            nodes.extend(self.made_as(&declared, &about.type_, local));
        }
        // The name can be used in what it hides: `let till = till?`
        let hidden = init.diverge.is_some().then(|| self.variables.clone());
        self.bind_all(&local.pat, &about);
        if let Some((_, otherwise)) = &init.diverge {
            let own = std::mem::replace(&mut self.variables, hidden.unwrap_or_default());
            let inside = self.body(otherwise, true);
            self.variables = own;
            let is =
                |name: &str| matches!(&local.pat, Pat::TupleStruct(pat) if pat.path.is_ident(name));
            let label = match () {
                () if is("Some") => phrases::WHEN_NONE,
                () if is("Ok") => phrases::WHEN_FAILS,
                () => phrases::OTHERWISE,
            };
            let node = self.node(NodeKind::Condition, phrases::DEPENDS_ON, local);
            nodes.push(node.code(code(&init.expr)).inside(Some(label.into()), inside));
        }
        nodes
    }
    /// `let charge = take;` or `let charge = || ..;`, which does nothing before it is called.
    fn local_function(&mut self, pat: &Pat, expr: &Expr) -> Option<Vec<Node>> {
        let (nodes, callable) = match expr {
            Expr::Closure(closure) => {
                let inside = self.closure(closure, &[]);
                let title =
                    phrases::LOCAL_FUNCTION.with([("name", names_in(pat).join(", ").into())]);
                let node = (!inside.is_empty())
                    .then(|| self.node(NodeKind::Hook, title, closure).inside(None, inside));
                (Vec::from_iter(node), Callable::Made)
            }
            Expr::Path(path) => {
                let is_variable = path.path.get_ident().map(ToString::to_string);
                let known = is_variable.and_then(|name| self.variables.get(&name));
                let callable = match known {
                    Some(known) => known.callable.clone()?,
                    None => Callable::Function(self.function_named(&names_of(&path.path))?),
                };
                // It can be another one when it is called.
                if is_mutable(pat) {
                    let given = self.given(expr, &Vec::new).filter(|nodes| !nodes.is_empty());
                    (self.kept(Vec::from_iter(given), &path.path), Callable::Made)
                } else {
                    (vec![], callable)
                }
            }
            _ => return None,
        };
        self.bind(pat, &Type::Function);
        self.set_callable(pat, &callable);
        Some(nodes)
    }
    /// Whether a variable has SQL in it, which can be longer when it is used.
    fn sql_in(&self, expr: &Expr, nodes: &[Node]) -> Option<Sql> {
        let last = nodes.last().filter(|_| is_text(expr))?;
        match last.kind {
            NodeKind::Sql => Some(Sql::Whole),
            NodeKind::Unseen => Some(Sql::Part),
            _ => None,
        }
    }
    /// Something is added to the SQL in a variable.
    fn adds_sql(&mut self, to: &Expr, at: &impl Spanned) -> Option<Node> {
        let name = match to {
            Expr::Path(path) => path.path.get_ident()?.to_string(),
            Expr::Reference(inner) => return self.adds_sql(&inner.expr, at),
            _ => return None,
        };
        let variable = self.variables.get_mut(&name).filter(|own| own.sql == Some(Sql::Whole))?;
        variable.sql = Some(Sql::Part);
        Some(self.unseen(phrases::UNSEEN_SQL, at))
    }
    fn statement(&mut self, expr: &Expr, is_result: bool) -> Vec<Node> {
        match expr {
            Expr::Return(returned) => {
                let outer = std::mem::replace(&mut self.is_value, false);
                let nodes = returned.expr.as_deref().map(|expr| self.statement(expr, true));
                self.is_value = outer;
                nodes.unwrap_or_default()
            }
            Expr::Continue(_) => vec![self.node(NodeKind::Return, phrases::GO_ON, expr)],
            Expr::Break(end) => {
                let value = end.expr.as_deref();
                let mut nodes = value.map(|value| self.inside(value)).unwrap_or_default();
                nodes.push(self.node(NodeKind::Return, phrases::STOP_REPEATING, expr));
                nodes
            }
            Expr::Assign(set) => {
                let mut nodes = match self.given(&set.right, &Vec::new) {
                    Some(inside) if inside.is_empty() => vec![],
                    Some(inside) => self.kept(vec![inside], &set.right),
                    None => self.inside(&set.right),
                };
                if !matches!(&*set.left, Expr::Path(_)) {
                    nodes.extend(self.inside(&set.left));
                }
                if let Expr::Path(path) = &*set.left
                    && let Some(name) = path.path.get_ident()
                {
                    let sql = self.sql_in(&set.right, &nodes);
                    let type_ = self.type_of(&set.right);
                    let known = self.variables.entry(name.to_string()).or_default();
                    known.sql = sql;
                    // `let charge;`, which gets one of several functions after that. Each was shown where it gets it.
                    if matches!(type_, Type::Function) {
                        known.callable = Some(Callable::Made);
                    }
                    // `Box<dyn Purse>` stays that, whatever is in it.
                    if matches!(known.type_, Type::Unknown) {
                        known.type_ = type_;
                    }
                }
                if nodes.is_empty() {
                    let title = phrases::COMPUTE.with([("name", code(&set.left).into())]);
                    nodes.push(self.node(NodeKind::Compute, title, expr).code(code(&set.right)));
                }
                nodes
            }
            Expr::Binary(op) if is_assignment(&op.op) => {
                let title = phrases::COMPUTE.with([("name", code(&op.left).into())]);
                let mut nodes = self.inside(&op.right);
                nodes.extend(self.operator(&op.op, &op.left, expr));
                match self.adds_sql(&op.left, expr) {
                    Some(node) => nodes.push(node),
                    None => nodes.push(self.node(NodeKind::Compute, title, expr).code(code(expr))),
                }
                nodes
            }
            Expr::Try(inner) => {
                let mut nodes = self.statement(&inner.expr, false);
                nodes.extend(self.question(inner));
                nodes
            }
            Expr::Paren(inner) => self.statement(&inner.expr, is_result),
            Expr::Unsafe(inner) => self.block(&inner.block, is_result),
            Expr::Block(inner) => self.block(&inner.block, is_result),
            Expr::Call(_) | Expr::Path(_) | Expr::MethodCall(_)
                if self.makes_errors && is_result && !self.is_value =>
            {
                match expr {
                    Expr::Path(path) if path.path.is_ident("None") => {
                        vec![self.node(NodeKind::Return, phrases::GIVE_BACK, expr).code("None")]
                    }
                    // It can also be an `Option` or a list.
                    Expr::Call(call) if is_some(&call.func) => self.refuse(call.args.first(), expr),
                    expr => self.refuse(Some(expr), expr),
                }
            }
            expr => {
                let result = if is_result { without_ok(expr) } else { None };
                let outer = std::mem::replace(&mut self.passes_over, false);
                let mut nodes = self.inside(expr);
                let passes_over = std::mem::replace(&mut self.passes_over, outer);
                let shown = result.unwrap_or(expr);
                let says_something = is_result && self.decides && is_answer(shown);
                // What is shown so far is only a part of it, when something is worked out with it.
                let is_part = passes_over || matches!(without_calls(shown), Expr::Binary(_));
                let is_all = !nodes.is_empty() && !is_part;
                if is_all || is_plain(shown) && !says_something {
                    return nodes;
                }
                let (kind, title) = match is_result {
                    true if self.is_value => (NodeKind::Return, phrases::RESULT_IS),
                    true => (NodeKind::Return, phrases::GIVE_BACK),
                    false => (NodeKind::Compute, phrases::ALSO_RUNS),
                };
                let has_effect = self.has_effect(shown, !is_result);
                let node = self.node(kind, title, expr).code(code(shown));
                nodes.push(Node { has_effect, ..node });
                nodes
            }
        }
    }
    /// Whether code of another crate does something outside of the program, as far as one can see: it is waited for, nobody uses
    /// what it returns, or it is about files and processes. A function that only does this is not left out.
    fn has_effect(&self, expr: &Expr, is_unused: bool) -> bool {
        const OUTSIDE: [&str; 6] = ["fs", "io", "net", "os", "process", "thread"];
        /// Crates that only compute.
        const PURE: [&str; 20] = [
            "base64",
            "bigdecimal",
            "bytes",
            "chrono",
            "futures",
            "hex",
            "hmac",
            "itertools",
            "jiff",
            "num",
            "rand",
            "regex",
            "rust_decimal",
            "serde",
            "serde_json",
            "sha2",
            "time",
            "tracing",
            "url",
            "uuid",
        ];
        const ONLY_VALUES: [&str; 26] = [
            "append",
            "clear",
            "dedup",
            "drain",
            "extend",
            "fill",
            "finish",
            "insert",
            "pop",
            "push",
            "push_back",
            "push_front",
            "push_str",
            "remove",
            "reserve",
            "resize",
            "retain",
            "reverse",
            "set",
            "sort",
            "sort_by",
            "sort_by_key",
            "sort_unstable",
            "swap",
            "truncate",
            "write_str",
        ];
        match expr {
            Expr::Try(inner) => self.has_effect(&inner.expr, is_unused),
            Expr::Paren(inner) => self.has_effect(&inner.expr, is_unused),
            Expr::Await(_) => true,
            Expr::Call(call) => {
                let Expr::Path(path) = &*call.func else { return false };
                let path = self.full_path(&path.path);
                match &path[..] {
                    [std, module, ..] if std == "std" => OUTSIDE.contains(&module.as_str()),
                    [name, _, ..] if name.starts_with(char::is_lowercase) => {
                        let is_known = name.starts_with("ash") || name == "core" || name == "alloc";
                        let is_type = path[1].starts_with(char::is_uppercase);
                        !is_known && !PURE.contains(&name.as_str()) && (is_unused || !is_type)
                    }
                    _ => false,
                }
            }
            Expr::MethodCall(call) => {
                let name = call.method.to_string();
                let is_value = ONLY_VALUES.contains(&name.as_str());
                is_unused && !is_value && !is_plain(expr) && !call.args.is_empty()
                    || self.has_effect(beginning(expr), false)
            }
            _ => false,
        }
    }

    // --------------------------------------------------------------------------------- Expressions

    /// What matters in an expression, in the order in which it happens.
    pub(super) fn inside(&mut self, expr: &Expr) -> Vec<Node> {
        if let Some(last) = self.is_over(expr) {
            return last;
        }
        match expr {
            Expr::If(_) | Expr::Match(_) => {
                let outer = std::mem::replace(&mut self.decides, true);
                let nodes = self.decision(expr);
                self.decides = outer;
                nodes
            }
            Expr::ForLoop(each) => {
                let mut nodes = self.inside(&each.expr);
                let node = self.node(NodeKind::Loop, phrases::FOR_EACH, &each.pat);
                let subject = format!("{} in {}", code(&each.pat), code(&each.expr));
                let value = self.value_of(&each.expr);
                let outer = self.variables.clone();
                // `impl Iterator for Batches` can do anything for each of them.
                let mut inside = self.next_of(&value.type_, &each.expr);
                self.bind_all(
                    &each.pat,
                    &Variable { type_: self.element_of(&value.type_), ..value },
                );
                inside.extend(self.block(&each.body, false));
                self.variables = outer;
                nodes.push(node.code(compact(&subject)).inside(None, inside));
                nodes
            }
            Expr::While(repeat) => {
                let node = self.node(NodeKind::Loop, phrases::REPEAT_WHILE, &repeat.cond);
                let mut inside = self.inside(&repeat.cond);
                let outer = self.variables.clone();
                self.bind_condition(&repeat.cond);
                inside.extend(self.block(&repeat.body, false));
                self.variables = outer;
                vec![node.code(code(&repeat.cond)).inside(None, inside)]
            }
            Expr::Loop(repeat) => {
                let node = self.node(NodeKind::Loop, phrases::REPEAT, repeat);
                let inside = self.block(&repeat.body, false);
                vec![node.inside(None, inside)]
            }
            Expr::Block(inner) => self.block(&inner.block, true),
            Expr::Unsafe(inner) => self.block(&inner.block, true),
            Expr::Async(inner) => {
                let outer = std::mem::take(&mut self.error);
                let nodes = self.block(&inner.block, true);
                self.error = outer;
                nodes
            }
            Expr::Closure(closure) => self.closure(closure, &[]),
            Expr::Const(inner) => self.block(&inner.block, true),
            Expr::TryBlock(inner) => self.block(&inner.block, true),
            Expr::Return(_) | Expr::Assign(_) | Expr::Continue(_) | Expr::Break(_) => {
                self.statement(expr, true)
            }
            Expr::Call(call) => self.call(call),
            Expr::MethodCall(call) => self.method(call),
            Expr::Macro(call) => self.macro_(&call.mac),
            Expr::Lit(literal) => match &literal.lit {
                Lit::Str(text) => self.sql(&text.value(), false, expr),
                _ => vec![],
            },
            Expr::Path(path) => {
                let mut nodes = self.constant(&path.path, expr);
                if self.is_value_of_type(&path.path) {
                    nodes.extend(self.made(&self.type_of(expr), expr));
                }
                nodes
            }
            Expr::Try(inner) => {
                let mut nodes = self.inside(&inner.expr);
                nodes.extend(self.question(inner));
                nodes
            }
            Expr::Await(inner) => {
                let mut nodes = self.inside(&inner.base);
                let type_ = self.type_of(&inner.base);
                nodes.extend(self.implied(&type_, ("Future", "poll"), inner));
                nodes.extend(self.implied(&type_, ("IntoFuture", "into_future"), inner));
                nodes
            }
            Expr::Paren(inner) => self.inside(&inner.expr),
            Expr::Group(inner) => self.inside(&inner.expr),
            Expr::Reference(inner) => self.inside(&inner.expr),
            Expr::Unary(inner) => {
                let mut nodes = self.inside(&inner.expr);
                nodes.extend(self.unary(&inner.op, &inner.expr, inner));
                nodes
            }
            Expr::Cast(inner) => self.inside(&inner.expr),
            Expr::Field(inner) => self.inside(&inner.base),
            Expr::Let(inner) => self.inside(&inner.expr),
            Expr::Index(inner) => {
                let mut nodes = self.all([&*inner.expr, &*inner.index]);
                let type_ = self.type_of(&inner.expr);
                nodes.extend(self.implied(&type_, ("Index", "index"), inner));
                nodes
            }
            Expr::Binary(inner) => {
                let mut nodes = self.all([&*inner.left, &*inner.right]);
                nodes.extend(self.operator(&inner.op, &inner.left, inner));
                nodes
            }
            Expr::Array(items) => self.all(&items.elems),
            Expr::Tuple(items) => self.all(&items.elems),
            Expr::Yield(inner) => self.all(inner.expr.as_deref()),
            Expr::Repeat(inner) => self.inside(&inner.expr),
            Expr::Range(inner) => {
                self.all(inner.start.as_deref().into_iter().chain(inner.end.as_deref()))
            }
            Expr::Struct(fields) => {
                let values = fields.fields.iter().map(|field| &field.expr);
                let (mut nodes, given) =
                    self.arguments(values.chain(fields.rest.as_deref()), &|_| vec![]);
                nodes.extend(self.kept(given, &fields.path));
                nodes.extend(self.made(&self.type_of(expr), &fields.path));
                nodes
            }
            _ => vec![],
        }
    }
    /// `if` and `match`, with what happens in each case.
    fn decision(&mut self, expr: &Expr) -> Vec<Node> {
        match expr {
            Expr::If(choice) => {
                let mut nodes = self.inside(&choice.cond);
                let node = self.node(NodeKind::Condition, phrases::IF, &choice.cond);
                let mut node = node.code(code(&choice.cond));
                let outer = self.variables.clone();
                self.bind_condition(&choice.cond);
                let then = self.block(&choice.then_branch, true);
                self.variables.clone_from(&outer);
                node.branches.push(NodeBranch { label: None, nodes: then });
                let mut otherwise = choice.else_branch.as_ref().map(|(_, expr)| &**expr);
                // `else if` is one more case, and not a decision inside of another one.
                while let Some(Expr::If(next)) = otherwise {
                    nodes.extend(self.inside(&next.cond));
                    let label = phrases::OR_IF.with([("condition", code(&next.cond).into())]);
                    self.bind_condition(&next.cond);
                    let then = self.block(&next.then_branch, true);
                    self.variables.clone_from(&outer);
                    node.branches.push(NodeBranch { label: Some(label), nodes: then });
                    otherwise = next.else_branch.as_ref().map(|(_, expr)| &**expr);
                }
                if let Some(otherwise) = otherwise {
                    let otherwise = self.body(otherwise, true);
                    node = node.inside(Some(phrases::OTHERWISE.into()), otherwise);
                }
                nodes.extend(Some(node).filter(|node| !is_empty(node)));
                nodes
            }
            Expr::Match(choice) => {
                let mut nodes = self.inside(&choice.expr);
                let mut node = self.node(NodeKind::Choice, phrases::DEPENDS_ON, &choice.expr);
                node.code = Some(code(&choice.expr));
                let (value, outer) = (self.value_of(&choice.expr), self.variables.clone());
                for arm in &choice.arms {
                    let guard = arm.guard.as_ref().map(|(_, guard)| code(guard));
                    let label = label(&arm.pat, guard);
                    self.bind_all(&arm.pat, &value);
                    let guard = arm.guard.as_ref().map(|(_, guard)| self.inside(guard));
                    let mut inside = guard.unwrap_or_default();
                    inside.extend(self.body(&arm.body, true));
                    self.variables.clone_from(&outer);
                    node.branches.push(NodeBranch { label: Some(label), nodes: inside });
                }
                nodes.extend(Some(node).filter(|node| !is_empty(node)));
                nodes
            }
            _ => vec![],
        }
    }
    fn all<'e>(&mut self, exprs: impl IntoIterator<Item = &'e Expr>) -> Vec<Node> {
        exprs.into_iter().flat_map(|expr| self.inside(expr)).collect()
    }
    /// A closure that is given to another function only says something when it does more than to compute.
    pub(super) fn closure(&mut self, closure: &ExprClosure, inputs: &[Type]) -> Vec<Node> {
        let outer = self.variables.clone();
        for (index, input) in closure.inputs.iter().enumerate() {
            self.bind(input, &inputs.get(index).cloned().unwrap_or_default());
        }
        let error = match &closure.output {
            syn::ReturnType::Type(_, type_) => self.read_type(type_).behind().parameter(1),
            syn::ReturnType::Default => Type::Unknown,
        };
        let error = std::mem::replace(&mut self.error, error);
        let nodes = self.body(&closure.body, true);
        (self.variables, self.error) = (outer, error);
        let says_something = nodes.iter().any(matters);
        if says_something { nodes } else { vec![] }
    }

    fn macro_(&mut self, call: &Macro) -> Vec<Node> {
        let name = call.path.segments.last().map(|last| last.ident.to_string()).unwrap_or_default();
        let is_end =
            matches!(name.as_str(), "bail" | "panic" | "todo" | "unimplemented" | "unreachable");
        let mut nodes = Vec::from_iter(self.own_macro(&call.path, call));
        let is_own = !nodes.is_empty();
        if is_end && !is_own {
            let args = call.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated);
            if let Ok(args) = args {
                nodes.extend(self.values_of(&args));
                nodes.extend(self.formatted(&args));
            }
            let node = self.node(NodeKind::Fail, phrases::FAIL, &call.path);
            nodes.push(node.code(compact(&call.tokens.to_string())));
            return nodes;
        }
        let args = match name.as_str() {
            // Expressions of Ash look like Rust, but their functions are others.
            "expr" if !is_own => return nodes,
            "matches" => call.parse_body_with(value_of_matches),
            _ => call.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated),
        };
        let Ok(args) = args else {
            nodes.extend(self.pieces(call.tokens.clone()));
            return nodes;
        };
        // `ensure!(balance > 5, "not enough")`
        let compared = match name.as_str() {
            "assert_eq" => Some(" == "),
            "assert_ne" => Some(" != "),
            _ => None,
        };
        if (matches!(name.as_str(), "ensure" | "assert") || compared.is_some()) && !is_own {
            nodes.extend(self.values_of(&args));
            if compared.is_some()
                && let Some(first) = args.first()
            {
                nodes.extend(self.implied(&self.type_of(first), ("PartialEq", "eq"), first));
            }
            nodes.extend(self.formatted(&args));
            let node = self.node(NodeKind::Condition, phrases::DEPENDS_ON, &call.path);
            let fail = self.node(NodeKind::Fail, phrases::FAIL, &call.path);
            let (is, others) = args
                .iter()
                .map(code)
                .collect::<Vec<_>>()
                .into_iter()
                .enumerate()
                .partition::<Vec<_>, _>(|(index, _)| *index <= usize::from(compared.is_some()));
            let text = |parts: Vec<(usize, String)>, between: &str| {
                parts.into_iter().map(|(_, part)| part).collect::<Vec<_>>().join(between)
            };
            let fail = fail.code(text(others, ", "));
            let condition = text(is, compared.unwrap_or(", "));
            nodes.push(node.code(condition).inside(Some(phrases::OTHERWISE.into()), vec![fail]));
            return nodes;
        }
        if matches!(name.as_str(), "include_str" | "concat") {
            let file = self.file.clone();
            let whole = Expr::Macro(syn::ExprMacro { attrs: vec![], mac: call.clone() });
            let text = file.and_then(|file| super::source::literal(&whole, &file));
            return text.map(|text| self.sql(&text, false, call)).unwrap_or_default();
        }
        // `query!("SELECT ..", id)` of sqlx has places for values of its own.
        let is_format = matches!(name.as_str(), "format" | "write" | "writeln" | "format_args");
        if matches!(name.as_str(), "write" | "writeln")
            && let Some(node) = args.first().and_then(|to| self.adds_sql(to, call))
        {
            nodes.push(node);
        }
        for arg in &args {
            match arg {
                // `format!("{id}", id = next_id())`
                Expr::Assign(named) => nodes.extend(self.inside(&named.right)),
                Expr::Lit(literal) if is_format => {
                    if let Lit::Str(text) = &literal.lit {
                        nodes.extend(self.format(&text.value(), arg));
                    }
                }
                arg => nodes.extend(self.inside(arg)),
            }
        }
        if FORMATS.contains(&name.as_str()) {
            nodes.extend(self.formatted(&args));
        }
        nodes
    }
    /// What happens in the arguments of a macro, apart from its texts for people.
    fn values_of(&mut self, args: &Punctuated<Expr, Token![,]>) -> Vec<Node> {
        let mut nodes = vec![];
        for arg in args {
            match arg {
                Expr::Lit(_) => {}
                Expr::Assign(named) => nodes.extend(self.inside(&named.right)),
                arg => nodes.extend(self.inside(arg)),
            }
        }
        nodes
    }
    /// Whether a path is a value itself, and not a variable or constant: `Till` for `struct Till;`.
    fn is_value_of_type(&self, path: &syn::Path) -> bool {
        let name = path.segments.last().map(|last| last.ident.to_string()).unwrap_or_default();
        name.starts_with(char::is_uppercase)
            && !is_constant(&name)
            && !self.variables.contains_key(&name)
    }
    /// `format!("{UPDATE_ALL} WHERE id = 1")`, with the constants and the SQL in variables that it names.
    fn format(&mut self, text: &str, at: &Expr) -> Vec<Node> {
        let (mut whole, mut has_sql) = (text.to_owned(), false);
        for part in text.split('{').skip(1) {
            let name = part.split(['}', ':']).next().unwrap_or_default().trim();
            has_sql |= self.variables.get(name).is_some_and(|own| own.sql.is_some());
            let names = [name.to_owned()];
            let constants = match &self.scope {
                Some(scope) if is_constant(name) => self.known.sources.constants(scope, &names),
                _ => vec![],
            };
            if let [constant] = &constants[..]
                && let Some(value) = self.known.sources.text(constant)
            {
                let value = value.replace('{', "{{").replace('}', "}}");
                whole = whole.replace(&format!("{{{name}}}"), &value);
            }
        }
        match has_sql && !sql::is_sql(&whole) {
            true => vec![self.unseen(phrases::UNSEEN_SQL, at)],
            false => self.sql(&whole, true, at),
        }
    }
    fn sql(&mut self, text: &str, is_format: bool, at: &impl Spanned) -> Vec<Node> {
        // An error that begins with `DELETE` is none.
        if self.is_error {
            return vec![];
        }
        if !sql::is_sql(text) {
            let is_part = sql::begins_sql(text);
            return Vec::from_iter(is_part.then(|| self.unseen(phrases::UNSEEN_SQL, at)));
        }
        let source = self.node(NodeKind::Sql, phrases::SQL_OTHER, at).source;
        let nodes = sql::statements(self.known, text, is_format).into_iter();
        let nodes: Vec<Node> = nodes.map(|node| Node { source: source.clone(), ..node }).collect();
        if !self.probes {
            let clauses: usize =
                nodes.iter().flat_map(|node| &node.branches).map(|b| b.nodes.len()).sum();
            self.budget.count.update(|count| count + clauses);
        }
        nodes
    }
    /// `TOP_CUSTOMERS`, when it is SQL.
    fn constant(&mut self, path: &syn::Path, at: &Expr) -> Vec<Node> {
        let Some(name) = path.segments.last().map(|last| last.ident.to_string()) else {
            return vec![];
        };
        let Some(scope) = self.scope.as_ref().filter(|_| is_constant(&name)) else {
            return vec![];
        };
        let sources = &self.known.sources;
        let constants = sources.constants(scope, &names_of(path));
        let texts: Vec<Option<String>> = constants.iter().map(|own| sources.text(own)).collect();
        match (&constants[..], &texts[..]) {
            (_, [Some(text)]) => self.sql(text, false, at),
            ([constant], _) => Vec::from_iter(self.first_use(constant, at)),
            // `T::STATEMENT`, which each type has its own of
            (_, texts) => {
                let is_sql = texts.iter().flatten().any(|text| sql::begins_sql(text));
                Vec::from_iter(is_sql.then(|| self.unseen(phrases::UNSEEN_SQL, at)))
            }
        }
    }
    /// What happens when a `static` is used for the first time: `LazyLock::new(|| open_ledger())`.
    fn first_use(&mut self, constant: &Constant, at: &Expr) -> Option<Node> {
        let id = format!("{} {}", constant.file.path.display(), constant.name);
        if self.path.contains(&id) || matches!(*constant.expr, Expr::Lit(_)) {
            return None;
        }
        // Only a call of it says what a function in it does.
        if matches!(*constant.expr, Expr::Path(_)) {
            return None;
        }
        let mut inner = Walker {
            path: [&self.path[..], &[id]].concat(),
            budget: self.budget.clone(),
            probes: self.probes,
            scope: Some(constant.scope.clone()),
            ..Walker::new(self.known, Some(constant.file.clone()), &constant.file.name, 0)
        };
        let nodes = inner.inside(&constant.expr);
        if !nodes.iter().any(matters) {
            return None;
        }
        let title = phrases::FIRST_USE.with([("name", constant.name.as_str().into())]);
        Some(self.node(NodeKind::Call, title, at).inside(None, nodes))
    }

    // --------------------------------------------------------------------------------------- Calls

    fn call(&mut self, call: &ExprCall) -> Vec<Node> {
        let Expr::Path(function) = &*call.func else {
            // `(self.charge)(till)`, or a closure that is called where it is written
            let is_here = matches!(&*call.func, Expr::Paren(inner) if matches!(&*inner.expr, Expr::Closure(_)));
            let mut nodes = self.inside(&call.func);
            let (inside, given) = self.arguments(&call.args, &|_| vec![]);
            nodes.extend(inside);
            let target = match is_here {
                true => Target::Elsewhere,
                false => Target::Unseen(phrases::UNSEEN_VALUE.into()),
            };
            nodes.extend(self.run(target, &code(&call.func), given, call));
            return nodes;
        };
        if let Some(name) = function.path.get_ident().map(ToString::to_string)
            && self.variables.contains_key(&name)
        {
            return self.call_of_variable(&name, call);
        }
        let path = self.full_path(&function.path);
        let names: Vec<&str> = path.iter().map(String::as_str).collect();
        let is_own = self.is_own_item(&function.path);
        match names[..] {
            ["Err"] => return self.refuse(call.args.first(), call),
            ["Ok" | "Some"] => {
                let (mut nodes, given) = self.arguments(&call.args, &|_| vec![]);
                nodes.extend(self.kept(given, call));
                return nodes;
            }
            ["ash", "transact" | "transact_with"]
            | ["ash", "data_layer", "transaction" | "transaction_with"] => {
                let (mut nodes, given) = self.arguments(&call.args, &|_| vec![]);
                if !given.is_empty() {
                    let node = self.node(NodeKind::Hook, phrases::TRANSACT, call);
                    nodes.push(node.inside(None, given.concat()));
                    return nodes;
                }
            }
            ["ash", "seed" | "data_layer", name] => {
                if let Some(node) = self.write_of_data_layer(name, call) {
                    let mut nodes = self.all(&call.args);
                    nodes.push(node);
                    return nodes;
                }
            }
            ["ash", name] => {
                if let Some(node) = self.ash_call(name, call) {
                    let mut nodes = self.all(&call.args);
                    nodes.push(node);
                    return nodes;
                }
            }
            [.., "Later", "new"] if !is_own => {
                let mut nodes = self.all(&call.args);
                nodes.push(self.later(call, call));
                return nodes;
            }
            [tool, name] if tool.starts_with("ash_") => {
                if let Some(nodes) = self.tool(tool, name, call) {
                    return nodes;
                }
            }
            _ => {}
        }
        // Those of a code interface are on the domain, wherever that is.
        let of_domain = names[names.len().saturating_sub(2)..].join("::");
        if let Some(link) = self.known.of_function(&of_domain).filter(|_| !is_own) {
            let title = self.title_of(&link);
            let mut nodes = self.all(&call.args);
            let mut node = self.node(NodeKind::Call, title, call).code(code(call));
            node.links.push(link);
            nodes.push(node);
            return nodes;
        }
        self.other_call(function, call)
    }
    /// Whether a path leads to something of the application that Ash has not made.
    fn is_own_item(&self, path: &syn::Path) -> bool {
        let sources = &self.known.sources;
        let way = self.scope.as_ref().map(|scope| sources.resolve_value(scope, &names_of(path)));
        matches!(way, Some(Way::Item(place, _)) if !sources.is_made_by_ash(&place))
    }
    /// A function of one of the crates next to Ash, such as `ash_cache::fetch(key, ttl, || ..)`.
    fn tool(&mut self, tool: &str, name: &str, call: &ExprCall) -> Option<Vec<Node>> {
        use NodeKind::{Cache, Job, Limit, Lock, Mail};
        let too_often =
            || Some(titles::failure(Status::TooManyRequests, "too_many_requests", None));
        let mut failure = None;
        let named = || phrases::CALL.with([("name", format!("{tool}::{name}").into())]);
        let (kind, title, label) = match (tool, name) {
            ("ash_cache", "fetch" | "fetch_value") => {
                (Cache, phrases::CACHE_FETCH.into(), Some(phrases::CACHE_MISS.into()))
            }
            ("ash_cache", "forget" | "forget_resource") => {
                (Cache, phrases::CACHE_FORGET.into(), None)
            }
            ("ash_limits", "check") => {
                failure = too_often();
                (Limit, phrases::LIMIT_CHECK.into(), None)
            }
            ("ash_limits", "with_lock") => {
                failure = too_often();
                (Lock, phrases::ONE_AT_A_TIME.into(), None)
            }
            ("ash_messages", "send") => (Mail, phrases::SEND_MESSAGE.into(), None),
            ("ash_messages", "deliver_later") => (Mail, phrases::SEND_LATER.into(), None),
            ("ash_cache", _) => (Cache, named(), None),
            ("ash_limits", _) => (Limit, named(), None),
            ("ash_jobs", _) => (Job, named(), None),
            ("ash_messages", _) => (Mail, named(), None),
            _ => return None,
        };
        let is_function = |arg: &&Expr| match arg {
            Expr::Closure(_) => true,
            Expr::Path(_) => matches!(self.type_of(arg), Type::Function),
            _ => false,
        };
        let (functions, others): (Vec<&Expr>, Vec<&Expr>) = call.args.iter().partition(is_function);
        let mut nodes = self.all(others.iter().copied());
        let given = others.iter().map(|arg| code(*arg)).collect::<Vec<_>>().join(", ");
        let node = self.node(kind, title, call).code(given);
        let inside = functions.into_iter().flat_map(|function| match function {
            Expr::Closure(_) => self.handler(function),
            function => self.given(function, &Vec::new).unwrap_or_default(),
        });
        let inside = inside.collect();
        nodes.push(Node { failure, ..node.inside(label, inside) });
        Some(nodes)
    }
    /// `Later::new(Order, "remind")`, with `at` around it when there is more, such as `.after(..).add()`.
    fn later(&mut self, new: &ExprCall, at: &impl Spanned) -> Node {
        let resource = new.args.first().and_then(|arg| self.about(arg).resource);
        let action = new.args.iter().nth(1).and_then(literal_text);
        let link = resource.zip(action).and_then(|(resource, action)| {
            self.known.action_link(resource, Atom::new(&action), "runs_later")
        });
        let title = match &link {
            Some(link) => {
                let (resource, action) = link.id.rsplit_once('.').unwrap_or((&link.id, ""));
                let resource = text::last_segment(resource);
                phrases::RUN_LATER.with([("action", action.into()), ("resource", resource.into())])
            }
            None => phrases::RUN_SOME_LATER.into(),
        };
        let mut node = self.node(NodeKind::Job, title, at).code(code(at));
        node.links.extend(link);
        node
    }
    /// `PAYMENTS.post("/charges")` when that is a `Remote`, and `TEAM.send("..")` when it is a `Slack`.
    fn remote(&mut self, call: &ExprMethodCall) -> Option<Node> {
        let method = call.method.to_string();
        let types: &[&str] = match &*method {
            "get" | "post" | "put" | "patch" | "delete" | "head" => &["Remote"],
            "send" | "send_message" | "send_later" => &["Slack", "Webhook"],
            _ => return None,
        };
        let type_ = self.type_of(&call.receiver).behind().clone();
        let is_it = matches!(&type_, Type::Own(Place { name, .. }, _) | Type::Other(name, _)
            if types.contains(&name.as_str()));
        if !is_it {
            return None;
        }
        // One of the application that only has the same name
        if let Type::Own(..) = type_
            && let Target::One(function) = self.target_of_method(call)
            && self.says_something(&function)
        {
            return None;
        }
        let who = match &*call.receiver {
            Expr::Call(call) => code(&call.func),
            other => code(other),
        };
        if types[0] != "Remote" {
            let is_later = method == "send_later";
            let title = if is_later { phrases::SEND_LATER } else { phrases::SEND_MESSAGE };
            return Some(self.node(NodeKind::Mail, title, call).code(code(call)));
        }
        let title = phrases::ASK_REMOTE.with([("name", who.into())]);
        let address = call.args.first();
        let address = address.map(|arg| literal_text(arg).unwrap_or_else(|| code(arg)));
        let asked = format!("{} {}", method.to_uppercase(), address.unwrap_or_default());
        Some(self.node(NodeKind::Remote, title, call).code(asked.trim()))
    }
    fn title_of(&self, link: &Link) -> Text {
        let (resource, action) = link.id.rsplit_once('.').unwrap_or((&link.id, ""));
        let resource = text::last_segment(resource);
        phrases::RUN_ACTION.with([("action", action.into()), ("resource", resource.into())])
    }
    /// `ash::read(..)`, `ash::create(..)` and so on.
    fn ash_call(&mut self, name: &str, call: &ExprCall) -> Option<Node> {
        use NodeKind::{Read, Write};
        // `create_input`, `update_returning_notifications` and `bulk_create_stream` do the same.
        let same = ["_input", "_returning_notifications", "_stream"];
        let name = same.iter().find_map(|end| name.strip_suffix(end)).unwrap_or(name);
        let (kind, phrase, unknown, label, type_) = match name {
            "read"
            | "read_returning_query"
            | "unpaginated_read"
            | "stream"
            | "page"
            | "list"
            | "max"
            | "min"
            | "avg"
            | "aggregate_structs" => {
                (Read, phrases::READ_MANY, phrases::READ_SOME, "reads", ActionType::Read)
            }
            "read_one" | "read_first" | "get" | "get_optional" | "first" | "load" | "reload"
            | "reload_optional" => {
                (Read, phrases::GET_RECORD, phrases::READ_SOME, "reads", ActionType::Read)
            }
            "count" | "aggregate" | "sum" => {
                (Read, phrases::COUNT, phrases::READ_SOME, "reads", ActionType::Read)
            }
            "exists" => {
                (Read, phrases::IS_THERE_ONE, phrases::READ_SOME, "reads", ActionType::Read)
            }
            "create" => {
                (Write, phrases::CREATE_RECORD, phrases::CHANGE_SOME, "creates", ActionType::Create)
            }
            "update" => {
                (Write, phrases::UPDATE_RECORD, phrases::CHANGE_SOME, "updates", ActionType::Update)
            }
            "destroy" => (
                Write,
                phrases::DESTROY_RECORD,
                phrases::CHANGE_SOME,
                "destroys",
                ActionType::Destroy,
            ),
            "bulk_create" => {
                (Write, phrases::CREATE_MANY, phrases::CHANGE_SOME, "creates", ActionType::Create)
            }
            "bulk_update" | "update_many" => {
                (Write, phrases::UPDATE_MANY, phrases::CHANGE_SOME, "updates", ActionType::Update)
            }
            "bulk_destroy" => (
                Write,
                phrases::DESTROY_MANY,
                phrases::CHANGE_SOME,
                "destroys",
                ActionType::Destroy,
            ),
            "run_action" => (
                NodeKind::Call,
                phrases::A_FUNCTION,
                phrases::A_FUNCTION,
                "calls",
                ActionType::Action,
            ),
            _ => return None,
        };
        let mut found: Vec<Variable> = call.args.iter().map(|arg| self.about(arg)).collect();
        let resource = found.iter().find_map(|about| about.resource);
        // `ash::bulk_update(query, "cancel", ..)`
        let place = match name {
            "bulk_create" | "update_many" => Some(2),
            "bulk_update" | "bulk_destroy" => Some(1),
            _ => None,
        };
        if let Some((about, name)) =
            place.and_then(|at| Some((found.get_mut(at)?, call.args.get(at)?)))
        {
            *about = self.with_action(std::mem::take(about), name);
        }
        // The options are the last, and their action is the one that runs.
        let known = found.iter().rev().find(|about| about.action.is_some() || about.is_any_action);
        let action = known.and_then(|about| about.action);
        let is_any_action = known.is_some_and(|about| about.is_any_action) && kind != Read;
        let Some(resource) = resource else {
            return Some(self.node(kind, unknown, call).code(code(call)));
        };
        let short = text::last_segment(resource.name().as_str()).to_owned();
        let primary = || resource.primary_action(type_).map(|action| action.name);
        let own = if is_any_action { None } else { action.or_else(primary) };
        let title = match action {
            Some(action) if type_ == ActionType::Action => {
                let values =
                    [("action", action.to_string().into()), ("resource", short.as_str().into())];
                phrases::RUN_ACTION.with(values)
            }
            Some(action) => {
                let what = phrase.with([("resource", short.as_str().into())]);
                phrases::WITH_ACTION
                    .with([("what", what.into()), ("action", action.to_string().into())])
            }
            None => phrase.with([("resource", short.as_str().into())]),
        };
        let written = found.into_iter().find_map(|about| about.code).unwrap_or_else(|| code(call));
        let mut node = self.node(kind, title, call).code(written);
        let link = own.and_then(|action| self.known.action_link(resource, action, "calls"));
        node.links.extend(link.or_else(|| self.known.resource_link(resource, label)));
        if is_any_action {
            let unseen = self.unseen(phrases::UNSEEN_ACTION, call);
            node = node.inside(None, vec![unseen]);
        }
        Some(node)
    }
    /// `ash::seed::seed(..)`, `ash::data_layer::update(..)` and so on, which write records without an action.
    fn write_of_data_layer(&mut self, name: &str, call: &ExprCall) -> Option<Node> {
        let (phrase, label) = match name {
            "seed" | "seed_many" | "seed_record" | "seed_with" | "create" | "bulk_create" => {
                (phrases::CREATE_RECORD, "creates")
            }
            "upsert" | "upsert_record" => (phrases::CREATE_OR_UPDATE_RECORD, "creates"),
            "update" | "update_query" | "update_many" => (phrases::UPDATE_RECORD, "updates"),
            "destroy" | "destroy_query" => (phrases::DESTROY_RECORD, "destroys"),
            _ => return None,
        };
        let resource = call.args.iter().find_map(|arg| self.about(arg).resource);
        let title = match resource {
            Some(resource) => {
                let name = text::last_segment(resource.name().as_str()).to_owned();
                phrase.with([("resource", name.into())])
            }
            None => phrases::CHANGE_SOME.into(),
        };
        let mut node = self.node(NodeKind::Write, title, call).code(code(call));
        let link = resource.and_then(|resource| self.known.resource_link(resource, label));
        node.links.extend(link);
        Some(node)
    }

    /// What happens in all arguments of `Later::new(..).input(..).after(..)`.
    fn arguments_of_chain(&mut self, expr: &Expr) -> Vec<Node> {
        match expr {
            Expr::MethodCall(call) => {
                let mut nodes = self.arguments_of_chain(&call.receiver);
                nodes.extend(self.all(&call.args));
                nodes
            }
            Expr::Call(call) => self.all(&call.args),
            Expr::Try(inner) => self.arguments_of_chain(&inner.expr),
            Expr::Paren(inner) => self.arguments_of_chain(&inner.expr),
            _ => vec![],
        }
    }
    fn method(&mut self, call: &ExprMethodCall) -> Vec<Node> {
        let name = call.method.to_string();
        if name == "add"
            && let Expr::Call(new) = beginning(&call.receiver)
            && let Expr::Path(function) = &*new.func
            && names_of(&function.path).ends_with(&["Later".to_owned(), "new".to_owned()])
            && !self.is_own_item(&function.path)
        {
            let mut nodes = self.arguments_of_chain(&call.receiver);
            nodes.push(self.later(new, call));
            return nodes;
        }
        if let Some(node) = self.remote(call) {
            let mut nodes = self.inside(&call.receiver);
            nodes.extend(self.all(&call.args));
            nodes.push(node);
            return nodes;
        }
        let target = self.target_of_method(call);
        if !matches!(target, Target::Elsewhere) {
            return self.other_method(call, target);
        }
        if matches!(
            name.as_str(),
            "push_str" | "push" | "insert_str" | "extend" | "push_bind" | "push_values"
        ) && let Some(node) = self.adds_sql(&call.receiver, call)
        {
            let mut nodes = self.all(call.args.iter().filter(|arg| !matches!(arg, Expr::Lit(_))));
            nodes.push(node);
            return nodes;
        }
        let mut nodes = match name.as_str() {
            // Those below. All others look at the value themselves.
            "change_attribute"
            | "force_change_attribute"
            | "change_new_attribute"
            | "set_argument"
            | "atomic_update"
            | "atomic_set"
            | "force_set_argument"
            | "add_error"
            | "ok_or"
            | "ok_or_else"
            | "before_action"
            | "after_action"
            | "before_transaction"
            | "after_transaction"
            | "map"
            | "for_each"
            | "try_for_each"
            | "filter_map"
            | "flat_map"
            | "try_fold"
            | "fold" => self.inside(&call.receiver),
            _ => return self.other_method(call, target),
        };
        match name.as_str() {
            "change_attribute"
            | "force_change_attribute"
            | "change_new_attribute"
            | "set_argument"
            | "atomic_update"
            | "atomic_set"
            | "force_set_argument"
                if call.args.len() == 2 =>
            {
                let attribute = literal_text(&call.args[0]).unwrap_or_else(|| code(&call.args[0]));
                nodes.extend(self.inside(&call.args[1]));
                let title = phrases::SET.with([("name", attribute.into())]);
                nodes.push(self.node(NodeKind::Set, title, &call.method).code(code(&call.args[1])));
            }
            "add_error" => nodes.extend(self.refuse(call.args.first(), call)),
            "ok_or" | "ok_or_else" => {
                let error = match call.args.first() {
                    Some(Expr::Closure(closure)) => Some(&*closure.body),
                    other => other,
                };
                let refusal = self.refuse(error, call);
                let node = self.node(NodeKind::Condition, phrases::DEPENDS_ON, &call.method);
                let label = Some(phrases::WHEN_NONE.into());
                nodes.push(node.code(code(&call.receiver)).inside(label, refusal));
            }
            "before_action" | "after_action" | "before_transaction" | "after_transaction" => {
                let title = match name.as_str() {
                    "before_action" => phrases::BEFORE_WRITE,
                    "after_action" => phrases::AFTER_WRITE,
                    "before_transaction" => phrases::BEFORE_TRANSACTION,
                    _ => phrases::AT_THE_END,
                };
                let node = self.node(NodeKind::Hook, title, &call.method);
                let inside = call.args.first().map(|arg| self.handler(arg)).unwrap_or_default();
                nodes.push(node.inside(None, inside));
            }
            "map" | "for_each" | "try_for_each" | "filter_map" | "flat_map" | "try_fold"
            | "fold" => {
                let node = self.node(NodeKind::Loop, phrases::FOR_EACH, &call.method);
                let (subject, inside) = match call.args.last() {
                    Some(Expr::Closure(closure)) => {
                        let names: Vec<String> = closure.inputs.iter().map(code).collect();
                        let subject = format!("{} in {}", names.join(", "), code(&call.receiver));
                        let first =
                            || call.args.first().map(|arg| self.type_of(arg)).unwrap_or_default();
                        let type_ = self.type_of(&call.receiver);
                        let inputs = match type_.behind() {
                            Type::Own(..) => vec![self.element_of(&type_)],
                            _ => type_.inputs_of(&name, 0, first),
                        };
                        (subject, self.closure(closure, &inputs))
                    }
                    // `.map(size_of)`
                    Some(given) => {
                        let inside = match self.given(given, &Vec::new) {
                            Some(inside) => inside,
                            None => self.inside(given),
                        };
                        (code(&call.receiver), inside)
                    }
                    None => return nodes,
                };
                let type_ = self.type_of(&call.receiver);
                // An `Option` has such methods as well, so only for one that is known.
                let next = match type_.behind() {
                    Type::Own(..) => self.next_of(&type_, &call.receiver),
                    _ => vec![],
                };
                let inside = [next, inside].concat();
                // The value that a `fold` begins with
                let others = call.args.iter().take(call.args.len().saturating_sub(1));
                nodes.extend(self.all(others));
                if !inside.is_empty() {
                    nodes.push(node.code(compact(&subject)).inside(None, inside));
                }
            }
            _ => nodes.extend(self.all(&call.args)),
        }
        nodes
    }

    // -------------------------------------------------------------------------------------- Errors

    /// An error that ends the action, with what clients get to know.
    fn refuse(&mut self, error: Option<&Expr>, at: &impl Spanned) -> Vec<Node> {
        let outer = std::mem::replace(&mut self.is_error, true);
        let mut nodes = match error {
            // `ok_or_else(record_failure)`
            Some(path @ Expr::Path(_)) => self.given(path, &Vec::new).unwrap_or_default(),
            error => self.all(error),
        };
        self.is_error = outer;
        nodes.retain(matters);
        nodes.extend(self.refusal(error, at));
        nodes
    }
    /// `map_err(|_| Problem::Wrong)` refuses something, and `map_err(Problem::from)` only passes it on.
    pub(super) fn new_error(&mut self, call: &ExprMethodCall) -> Option<Node> {
        let is_unused = |pat: &Pat| match pat {
            Pat::Wild(_) => true,
            Pat::Ident(name) => name.ident.to_string().starts_with('_'),
            _ => false,
        };
        let (error, is_new) = match call.args.first()? {
            Expr::Closure(closure) => {
                let body = match &*closure.body {
                    Expr::Block(block) => match &block.block.stmts[..] {
                        [.., Stmt::Expr(last, None)] => last,
                        _ => return None,
                    },
                    body => body,
                };
                (body, closure.inputs.iter().all(is_unused))
            }
            // `Problem::Wrong`, with the error in it
            path @ Expr::Path(function) => {
                let names = names_of(&function.path);
                let is_variant =
                    names.last().is_some_and(|name| name.starts_with(char::is_uppercase));
                (path, is_variant && names.len() > 1)
            }
            _ => return None,
        };
        let refusal = self.refusal(Some(error), &call.method);
        if !is_new && refusal.iter().all(|node| node.failure.is_none()) {
            return None;
        }
        let node = self.node(NodeKind::Condition, phrases::DEPENDS_ON, &call.method);
        Some(node.code(code(&call.receiver)).inside(Some(phrases::WHEN_FAILS.into()), refusal))
    }
    fn refusal(&mut self, error: Option<&Expr>, at: &impl Spanned) -> Vec<Node> {
        let Some(error) = error else { return vec![] };
        // The error of something that has failed before
        let is_variable = |name: &syn::Ident| !name.to_string().starts_with(char::is_uppercase);
        let error = match error {
            Expr::MethodCall(call) if call.method == "into" => &*call.receiver,
            error => error,
        };
        if matches!(error, Expr::Path(path) if path.path.get_ident().is_some_and(is_variable)) {
            return vec![self.node(NodeKind::Fail, phrases::REFUSE_SAME, at)];
        }
        let mut names = vec![];
        let mut texts = vec![];
        error_parts(error, &mut names, &mut texts);
        let has = |name: &str| names.iter().any(|other| other == name);
        let message = texts.last().cloned();
        let failure = match () {
            () if has("NotFound") || has("not_found") => Some(titles::not_found()),
            () if has("invalid_attribute")
                || has("invalid_argument")
                || has("invalid_changes")
                || has("invalid_query") =>
            {
                Some(titles::invalid(message.clone()))
            }
            () if has("Forbidden") || has("forbidden") => Some(titles::failure(
                Status::Forbidden,
                "forbidden",
                "you are not allowed to do that".to_owned(),
            )),
            () if has("too_many_requests") => {
                Some(titles::failure(Status::TooManyRequests, "too_many_requests", None))
            }
            () if has("unavailable") => {
                Some(titles::failure(Status::Unavailable, "unavailable", None))
            }
            () => None,
        };
        let phrase = if failure.is_some() { phrases::REFUSE } else { phrases::FAIL };
        let field = (texts.len() > 1).then(|| texts[0].clone());
        let shown = match (field, message) {
            (Some(field), Some(message)) => format!("{field}: {message}"),
            (None, Some(message)) => message,
            _ => code(error),
        };
        let node = self.node(NodeKind::Fail, phrase, at).code(shown);
        vec![Node { failure, ..node }]
    }

    fn resource_of(&self, node: &Node) -> Option<Resource> {
        let link = node.links.first()?;
        let is_record = matches!(node.kind, NodeKind::Read | NodeKind::Write);
        let id = link.id.rsplit_once('.').map_or(&*link.id, |(resource, _)| resource);
        self.known.resources.iter().find(|r| is_record && r.name().as_str() == id).copied()
    }
}

/// Whether a node is more than a line of code.
pub(super) fn matters(node: &Node) -> bool {
    weight_of(std::slice::from_ref(node)) > Weight::Nothing
}
/// How much some nodes say, with what is inside of them.
pub(super) fn weight_of(nodes: &[Node]) -> Weight {
    use NodeKind::{Call, Choice, Clause, Compute, Condition, Hook, Loop, Return};
    let of_node = |node: &Node| {
        let own = match node.kind {
            _ if node.has_effect || !node.links.is_empty() => Weight::Acts,
            Compute | Return if node.branches.is_empty() => Weight::Nothing,
            Compute | Return | Call | Choice | Clause | Condition | Hook | Loop => Weight::Decides,
            _ => Weight::Acts,
        };
        node.branches.iter().map(|branch| weight_of(&branch.nodes)).fold(own, Weight::max)
    };
    nodes.iter().map(of_node).max().unwrap_or(Weight::Nothing)
}
/// `TOP_CUSTOMERS`
fn is_constant(name: &str) -> bool {
    let is_part = |char: char| char.is_ascii_uppercase() || char.is_ascii_digit() || char == '_';
    name.len() > 1 && name.chars().all(is_part)
}
/// The value in `matches!(value, Some(x) if x > 1)`, and the condition.
fn value_of_matches(input: ParseStream<'_>) -> syn::Result<Punctuated<Expr, Token![,]>> {
    let mut found = Punctuated::new();
    found.push(input.parse()?);
    input.parse::<Token![,]>()?;
    Pat::parse_multi_with_leading_vert(input)?;
    if input.parse::<Option<Token![if]>>()?.is_some() {
        found.push(input.parse()?);
    }
    input.parse::<Option<Token![,]>>()?;
    Ok(found)
}
/// A choice between branches that do nothing is a value, and not a decision.
fn is_empty(node: &Node) -> bool {
    node.branches.iter().all(|branch| branch.nodes.is_empty())
}
/// `Later::new(..)` in `Later::new(..).input(..).add()?`
fn beginning(expr: &Expr) -> &Expr {
    match expr {
        Expr::MethodCall(call) => beginning(&call.receiver),
        Expr::Try(inner) => beginning(&inner.expr),
        Expr::Paren(inner) => beginning(&inner.expr),
        expr => expr,
    }
}
/// The code of something, as it was written.
pub(super) fn code(part: &impl Spanned) -> String {
    let text = part.span().source_text().unwrap_or_default();
    compact(text.trim_end().trim_end_matches('?'))
}
pub(super) fn literal_text(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Lit(literal) => match &literal.lit {
            Lit::Str(text) => Some(text.value()),
            _ => None,
        },
        _ => None,
    }
}
fn is_assignment(op: &syn::BinOp) -> bool {
    use syn::BinOp::*;
    matches!(op, AddAssign(_) | SubAssign(_) | MulAssign(_) | DivAssign(_) | RemAssign(_))
}
/// Whether an expression makes a text of another one, as it was written.
fn is_text(expr: &Expr) -> bool {
    match expr {
        Expr::Lit(literal) => matches!(literal.lit, Lit::Str(_)),
        Expr::Path(_) => true,
        Expr::Reference(inner) => is_text(&inner.expr),
        Expr::Macro(call) => call.mac.path.is_ident("format") || call.mac.path.is_ident("concat"),
        Expr::MethodCall(call) => {
            matches!(call.method.to_string().as_str(), "to_owned" | "to_string" | "into")
                && is_text(&call.receiver)
        }
        // `String::from("SELECT ..")`, `QueryBuilder::new("SELECT ..")`
        Expr::Call(call) => {
            let is_new = matches!(&*call.func, Expr::Path(path)
                if path.path.segments.last().is_some_and(|last| last.ident == "from" || last.ident == "new"));
            is_new && call.args.first().is_some_and(is_text)
        }
        _ => false,
    }
}
/// `a + b` for `Ok((a + b).into())`.
fn without_calls(expr: &Expr) -> &Expr {
    match expr {
        Expr::Paren(inner) => without_calls(&inner.expr),
        Expr::Try(inner) => without_calls(&inner.expr),
        Expr::MethodCall(call) if call.args.is_empty() => without_calls(&call.receiver),
        expr => expr,
    }
}
fn is_some(function: &Expr) -> bool {
    matches!(function, Expr::Path(path) if path.path.is_ident("Some"))
}
/// `value` for `Ok(value)`.
fn without_ok(expr: &Expr) -> Option<&Expr> {
    match expr {
        Expr::Call(call) if matches!(&*call.func, Expr::Path(path) if path.path.is_ident("Ok")) => {
            call.args.first()
        }
        _ => None,
    }
}
/// Whether an expression only passes something on, or takes it out of something else.
pub(super) fn is_plain(expr: &Expr) -> bool {
    const PLAIN: [&str; 29] = [
        "as_int",
        "as_f64",
        "unwrap_or",
        "clone",
        "get_argument",
        "get_attribute",
        "get_data",
        "value",
        "field",
        "as_ref",
        "as_str",
        "as_text",
        "as_list",
        "as_record",
        "as_map",
        "as_deref",
        "into",
        "to_owned",
        "to_string",
        "iter",
        "into_iter",
        "unwrap_or_default",
        "actor",
        "tenant",
        "into_records",
        "as_i64",
        "as_int",
        "unwrap",
        "as_bool",
    ];
    match expr {
        Expr::Path(_) | Expr::Lit(_) | Expr::Closure(_) => true,
        Expr::Field(inner) => is_plain(&inner.base),
        Expr::Index(inner) => is_plain(&inner.expr) && is_plain(&inner.index),
        Expr::Reference(inner) => is_plain(&inner.expr),
        Expr::Try(inner) => is_plain(&inner.expr),
        Expr::Paren(inner) => is_plain(&inner.expr),
        Expr::Unary(inner) => is_plain(&inner.expr),
        Expr::Tuple(items) => items.elems.iter().all(is_plain),
        Expr::Array(items) => items.elems.is_empty(),
        Expr::MethodCall(call) => {
            PLAIN.contains(&call.method.to_string().as_str())
                && is_plain(&call.receiver)
                && call.args.iter().all(is_plain)
        }
        // `BigDecimal::from_value(x)?`, `Vec::new()`
        Expr::Call(call) => {
            let Expr::Path(path) = &*call.func else { return false };
            let path = names_of(&path.path);
            let name = path.last().map(String::as_str).unwrap_or_default();
            matches!(name, "Ok" | "Some" | "from" | "from_value" | "new" | "default")
                && call.args.iter().all(is_plain)
        }
        Expr::Macro(call) => call.mac.path.is_ident("vec") && call.mac.tokens.is_empty(),
        _ => false,
    }
}
/// Whether something plain is an answer: `"gold"`, `-1` or `Compensation::Fail`, and not a variable.
fn is_answer(expr: &Expr) -> bool {
    match expr {
        Expr::Lit(_) => true,
        Expr::Unary(inner) => is_answer(&inner.expr),
        Expr::Path(path) => path.path.segments.len() > 1,
        Expr::Call(call) => call.args.iter().any(is_answer),
        Expr::Tuple(items) => items.elems.iter().any(is_answer),
        Expr::MethodCall(call) => is_answer(&call.receiver),
        _ => false,
    }
}
fn is_mutable(pat: &Pat) -> bool {
    match pat {
        Pat::Ident(name) => name.mutability.is_some(),
        Pat::Type(typed) => is_mutable(&typed.pat),
        _ => false,
    }
}
fn names_in(pat: &Pat) -> Vec<String> {
    match pat {
        Pat::Ident(name) => vec![name.ident.to_string()],
        Pat::Type(typed) => names_in(&typed.pat),
        Pat::Reference(inner) => names_in(&inner.pat),
        Pat::Tuple(items) => items.elems.iter().flat_map(names_in).collect(),
        Pat::TupleStruct(items) => items.elems.iter().flat_map(names_in).collect(),
        Pat::Slice(items) => items.elems.iter().flat_map(names_in).collect(),
        Pat::Struct(fields) => {
            fields.fields.iter().flat_map(|field| names_in(&field.pat)).collect()
        }
        _ => vec![],
    }
}
/// When a branch of a `match` is taken.
fn label(pat: &Pat, guard: Option<String>) -> Text {
    let known: Option<Phrase> = match pat {
        Pat::Wild(_) => Some(phrases::OTHERWISE),
        Pat::Ident(name) if name.ident == "None" => Some(phrases::WHEN_NONE),
        Pat::Path(path) if path.path.is_ident("None") => Some(phrases::WHEN_NONE),
        Pat::Lit(literal) => match &literal.lit {
            Lit::Bool(value) => {
                Some(if value.value { phrases::WHEN_YES } else { phrases::WHEN_NO })
            }
            _ => None,
        },
        Pat::TupleStruct(inner) => {
            let is_any = inner.elems.iter().all(|pat| {
                matches!(pat, Pat::Ident(_) | Pat::Wild(_))
                    || matches!(pat, Pat::Tuple(items) if items.elems.is_empty())
            });
            let name = inner.path.segments.last().map(|last| last.ident.to_string());
            match name.as_deref().filter(|_| is_any) {
                Some("Ok") => Some(phrases::WHEN_WORKS),
                Some("Err") => Some(phrases::WHEN_FAILS),
                Some("Some") => Some(phrases::WHEN_SOME),
                _ => None,
            }
        }
        _ => None,
    };
    match (known, guard) {
        (Some(known), None) => known.into(),
        (_, None) => Text::own(code(pat)),
        (_, Some(guard)) => Text::own(compact(&format!("{} if {guard}", code(pat)))),
    }
}
/// The names of functions and the texts in the expression that makes an error.
fn error_parts(expr: &Expr, names: &mut Vec<String>, texts: &mut Vec<String>) {
    match expr {
        Expr::Call(call) => {
            error_parts(&call.func, names, texts);
            call.args.iter().for_each(|arg| error_parts(arg, names, texts));
        }
        Expr::MethodCall(call) => {
            error_parts(&call.receiver, names, texts);
            names.push(call.method.to_string());
            if matches!(call.method.to_string().as_str(), "message" | "with_message") {
                call.args.iter().for_each(|arg| error_parts(arg, names, texts));
            }
        }
        Expr::Path(path) => names.extend(names_of(&path.path)),
        Expr::Lit(literal) => {
            if let Lit::Str(text) = &literal.lit {
                texts.push(text.value());
            }
        }
        Expr::Reference(inner) => error_parts(&inner.expr, names, texts),
        Expr::Try(inner) => error_parts(&inner.expr, names, texts),
        Expr::Macro(call) if call.mac.path.is_ident("format") => {
            let args = call.mac.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated);
            let first = args.ok().and_then(|args| args.first().and_then(literal_text));
            texts.extend(first);
        }
        _ => {}
    }
}
