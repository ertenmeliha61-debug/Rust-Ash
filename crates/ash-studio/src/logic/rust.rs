//! What a Rust function does.

use super::source::{File, Function};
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
use syn::{Block, Expr, ExprCall, ExprMethodCall, Lit, Local, Macro, Pat, Stmt, Token};

/// How far calls of functions are followed.
const MAX_DEPTH: usize = 6;
/// A function that does more than this is cut off.
const MAX_NODES: usize = 400;

/// The names in a definition that have a function behind them, and what is said about it when there are several.
const HANDLERS: [&str; 16] = [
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
];

pub(super) fn of_definition(known: &Known, file: &str, line: u32, code: &str) -> Vec<Node> {
    let Ok(tokens) = code.parse::<TokenStream>() else { return vec![] };
    let mut found = vec![];
    handlers(tokens, 0, &mut found);
    let source = known.sources.file(file);
    let mut nodes = vec![];
    let several = found.len() > 1;
    for (name, expr) in found {
        let mut walker = Walker::new(known, source.clone(), file, line.saturating_sub(1));
        let inside = walker.handler(&expr);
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
                        Expr::Closure(_) | Expr::Path(_) => found.push((name.clone(), expr)),
                        // Built in ones, and types with options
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
    let functions = known.sources.implementation(&file, type_);
    let several = functions.len() > 1;
    let mut nodes = vec![];
    for function in functions {
        let mut walker = Walker::new(known, Some(function.file.clone()), &function.file.name, 0);
        let inside = walker.block(&function.block, true);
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

/// What is known about a variable.
#[derive(Clone, Default)]
struct Known_ {
    /// The resource of the record or query in it.
    resource: Option<Resource>,
    /// The action of a changeset or input.
    action: Option<Atom>,
    /// The code of a query or changeset, which is only shown where it is used.
    code: Option<String>,
}

struct Walker<'a> {
    known: &'a Known,
    file: Option<Rc<File>>,
    file_name: String,
    /// The line in the file before the first one of the code.
    offset: u32,
    variables: HashMap<String, Known_>,
    /// The functions that were followed to get here.
    path: Vec<String>,
    count: usize,
    /// Whether a result belongs to a decision, so that it says something also when it is only a number.
    decides: bool,
    /// Whether a result is the value of a variable, and not that of the function.
    is_value: bool,
}
impl<'a> Walker<'a> {
    fn new(known: &'a Known, file: Option<Rc<File>>, name: &str, offset: u32) -> Self {
        let (file_name, variables, path) = (name.to_owned(), HashMap::new(), vec![]);
        let (decides, is_value) = (false, false);
        Walker { known, file, file_name, offset, variables, path, count: 0, decides, is_value }
    }
    fn node(&mut self, kind: NodeKind, title: impl Into<Text>, at: &impl Spanned) -> Node {
        self.count += 1;
        let line = u32::try_from(at.span().start().line).unwrap_or_default();
        let source = Source { file: self.file_name.clone(), line: self.offset + line, code: None };
        Node { source: Some(source), ..Node::new(kind, title) }
    }

    /// A closure, or the name of a function.
    fn handler(&mut self, expr: &Expr) -> Vec<Node> {
        match expr {
            Expr::Closure(closure) => self.body(&closure.body, true),
            Expr::Path(path) => {
                let path = segments(&path.path);
                self.follow(&path).map(|(_, nodes)| nodes).unwrap_or_default()
            }
            other => self.body(other, true),
        }
    }
    /// The function of the application that a path names, and what it does.
    fn follow(&mut self, path: &[String]) -> Option<(Function, Vec<Node>)> {
        let file = self.file.clone()?;
        let function = self.known.sources.function(&file, path)?;
        let id = format!("{}::{}", function.file.path.display(), function.signature.ident);
        if self.path.len() >= MAX_DEPTH || self.path.contains(&id) || self.count > MAX_NODES {
            return Some((function, vec![]));
        }
        let mut inner = Walker {
            known: self.known,
            file: Some(function.file.clone()),
            file_name: function.file.name.clone(),
            offset: 0,
            variables: HashMap::new(),
            path: [self.path.clone(), vec![id]].concat(),
            count: self.count,
            decides: false,
            is_value: false,
        };
        let nodes = inner.block(&function.block, true);
        self.count = inner.count;
        Some((function, nodes))
    }

    // ---------------------------------------------------------------------------------- Statements

    /// `is_result` is whether its value is what the function returns.
    fn body(&mut self, expr: &Expr, is_result: bool) -> Vec<Node> {
        match expr {
            Expr::Block(block) => self.block(&block.block, is_result),
            expr => self.statement(expr, is_result),
        }
    }
    fn block(&mut self, block: &Block, is_result: bool) -> Vec<Node> {
        let outer = self.variables.clone();
        let mut nodes = vec![];
        let last = block.stmts.len().saturating_sub(1);
        for (index, statement) in block.stmts.iter().enumerate() {
            if self.count > MAX_NODES {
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
        self.variables = outer;
        nodes
    }
    fn local(&mut self, local: &Local) -> Vec<Node> {
        let Some(init) = &local.init else { return vec![] };
        let name = names_in(&local.pat);
        let mut about = self.about(&init.expr);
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
            about = Known_ { resource: Some(resource), ..Known_::default() };
        }
        // A query or changeset is a part of what is done with it.
        let is_new = nodes.is_empty() && !is_draft && init.diverge.is_none();
        if is_new && !is_plain(&init.expr) {
            let title = phrases::COMPUTE.with([("name", name.join(", ").into())]);
            nodes.push(self.node(NodeKind::Compute, title, local).code(code(&init.expr)));
        }
        for name in &name {
            self.variables.insert(name.clone(), about.clone());
        }
        if let Some((_, otherwise)) = &init.diverge {
            let inside = self.body(otherwise, true);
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
    fn statement(&mut self, expr: &Expr, is_result: bool) -> Vec<Node> {
        match expr {
            Expr::Return(returned) => {
                let outer = std::mem::replace(&mut self.is_value, false);
                let nodes = returned.expr.as_deref().map(|expr| self.statement(expr, true));
                self.is_value = outer;
                nodes.unwrap_or_default()
            }
            Expr::Continue(_) => vec![self.node(NodeKind::Return, phrases::GO_ON, expr)],
            Expr::Break(_) => vec![self.node(NodeKind::Return, phrases::STOP_REPEATING, expr)],
            Expr::Assign(set) => {
                let mut nodes = self.inside(&set.right);
                if nodes.is_empty() {
                    let title = phrases::COMPUTE.with([("name", code(&set.left).into())]);
                    nodes.push(self.node(NodeKind::Compute, title, expr).code(code(&set.right)));
                }
                nodes
            }
            Expr::Binary(op) if is_assignment(&op.op) => {
                let title = phrases::COMPUTE.with([("name", code(&op.left).into())]);
                let mut nodes = self.inside(&op.right);
                nodes.push(self.node(NodeKind::Compute, title, expr).code(code(expr)));
                nodes
            }
            Expr::Try(inner) => self.statement(&inner.expr, false),
            Expr::Paren(inner) => self.statement(&inner.expr, is_result),
            Expr::Unsafe(inner) => self.block(&inner.block, is_result),
            Expr::Block(inner) => self.block(&inner.block, is_result),
            expr => {
                let result = if is_result { without_ok(expr) } else { None };
                let nodes = self.inside(expr);
                let shown = result.unwrap_or(expr);
                let says_something = is_result && self.decides && is_answer(shown);
                if !nodes.is_empty() || is_plain(shown) && !says_something {
                    return nodes;
                }
                let (kind, title) = match is_result {
                    true if self.is_value => (NodeKind::Return, phrases::RESULT_IS),
                    true => (NodeKind::Return, phrases::GIVE_BACK),
                    false => (NodeKind::Compute, phrases::ALSO_RUNS),
                };
                vec![self.node(kind, title, expr).code(code(shown))]
            }
        }
    }

    // --------------------------------------------------------------------------------- Expressions

    /// What matters in an expression, in the order in which it happens.
    fn inside(&mut self, expr: &Expr) -> Vec<Node> {
        if self.count > MAX_NODES {
            return vec![];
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
                let inside = self.block(&each.body, false);
                nodes.push(node.code(compact(&subject)).inside(None, inside));
                nodes
            }
            Expr::While(repeat) => {
                let node = self.node(NodeKind::Loop, phrases::REPEAT_WHILE, &repeat.cond);
                let mut inside = self.inside(&repeat.cond);
                inside.extend(self.block(&repeat.body, false));
                vec![node.code(code(&repeat.cond)).inside(None, inside)]
            }
            Expr::Loop(repeat) => {
                let node = self.node(NodeKind::Loop, phrases::REPEAT, repeat);
                let inside = self.block(&repeat.body, false);
                vec![node.inside(None, inside)]
            }
            Expr::Block(inner) => self.block(&inner.block, true),
            Expr::Unsafe(inner) => self.block(&inner.block, true),
            Expr::Async(inner) => self.block(&inner.block, true),
            Expr::Closure(closure) => self.closure(&closure.body),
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
            Expr::Path(path) => self.constant(&path.path, expr),
            Expr::Try(inner) => self.inside(&inner.expr),
            Expr::Await(inner) => self.inside(&inner.base),
            Expr::Paren(inner) => self.inside(&inner.expr),
            Expr::Group(inner) => self.inside(&inner.expr),
            Expr::Reference(inner) => self.inside(&inner.expr),
            Expr::Unary(inner) => self.inside(&inner.expr),
            Expr::Cast(inner) => self.inside(&inner.expr),
            Expr::Field(inner) => self.inside(&inner.base),
            Expr::Let(inner) => self.inside(&inner.expr),
            Expr::Index(inner) => self.all([&*inner.expr, &*inner.index]),
            Expr::Binary(inner) => self.all([&*inner.left, &*inner.right]),
            Expr::Array(items) => self.all(&items.elems),
            Expr::Tuple(items) => self.all(&items.elems),
            Expr::Struct(fields) => self.all(fields.fields.iter().map(|field| &field.expr)),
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
                let then = self.block(&choice.then_branch, true);
                node.branches.push(NodeBranch { label: None, nodes: then });
                let mut otherwise = choice.else_branch.as_ref().map(|(_, expr)| &**expr);
                // `else if` is one more case, and not a decision inside of another one.
                while let Some(Expr::If(next)) = otherwise {
                    nodes.extend(self.inside(&next.cond));
                    let label = phrases::OR_IF.with([("condition", code(&next.cond).into())]);
                    let then = self.block(&next.then_branch, true);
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
                for arm in &choice.arms {
                    let guard = arm.guard.as_ref().map(|(_, guard)| code(guard));
                    let label = label(&arm.pat, guard);
                    let inside = self.body(&arm.body, true);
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
    fn closure(&mut self, body: &Expr) -> Vec<Node> {
        let nodes = self.body(body, true);
        let says_something = nodes.iter().any(matters);
        if says_something { nodes } else { vec![] }
    }

    fn macro_(&mut self, call: &Macro) -> Vec<Node> {
        let name = call.path.segments.last().map(|last| last.ident.to_string()).unwrap_or_default();
        if matches!(name.as_str(), "bail" | "panic" | "todo" | "unimplemented" | "unreachable") {
            let node = self.node(NodeKind::Fail, phrases::FAIL, &call.path);
            return vec![node.code(compact(&call.tokens.to_string()))];
        }
        let args = call.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated);
        let Ok(args) = args else { return vec![] };
        // `query!("SELECT ..", id)` of sqlx has places for values of its own.
        let is_format = matches!(name.as_str(), "format" | "write" | "writeln" | "format_args");
        let mut nodes = vec![];
        for arg in &args {
            match arg {
                Expr::Lit(literal) if is_format => {
                    if let Lit::Str(text) = &literal.lit {
                        nodes.extend(self.sql(&text.value(), true, arg));
                    }
                }
                arg => nodes.extend(self.inside(arg)),
            }
        }
        nodes
    }
    fn sql(&mut self, text: &str, is_format: bool, at: &impl Spanned) -> Vec<Node> {
        if !sql::is_sql(text) {
            return vec![];
        }
        let source = self.node(NodeKind::Sql, phrases::SQL_OTHER, at).source;
        let nodes = sql::statements(self.known, text, is_format).into_iter();
        nodes.map(|node| Node { source: source.clone(), ..node }).collect()
    }
    /// `TOP_CUSTOMERS`, when it is SQL.
    fn constant(&mut self, path: &syn::Path, at: &Expr) -> Vec<Node> {
        let Some(name) = path.segments.last().map(|last| last.ident.to_string()) else {
            return vec![];
        };
        let is_constant = name.len() > 1
            && name
                .chars()
                .all(|char| char.is_ascii_uppercase() || char.is_ascii_digit() || char == '_');
        let text = self.file.clone().filter(|_| is_constant);
        let text = text.and_then(|file| self.known.sources.text(&file, &name));
        text.map(|text| self.sql(&text, false, at)).unwrap_or_default()
    }

    // --------------------------------------------------------------------------------------- Calls

    fn call(&mut self, call: &ExprCall) -> Vec<Node> {
        let Expr::Path(function) = &*call.func else {
            let mut nodes = self.inside(&call.func);
            nodes.extend(self.all(&call.args));
            return nodes;
        };
        let path = segments(&function.path);
        let names: Vec<&str> = path.iter().map(String::as_str).collect();
        match names[..] {
            ["Err"] => return self.refusal(call.args.first(), call),
            ["Ok" | "Some" | "Box" | "Arc"] => return self.all(&call.args),
            ["ash", name] => {
                if let Some(node) = self.ash_call(name, call) {
                    let mut nodes = self.all(call.args.iter().filter(|arg| !is_plain(arg)));
                    nodes.push(node);
                    return nodes;
                }
            }
            [.., "Later", "new"] => return vec![self.later(call, call)],
            [tool, name] if tool.starts_with("ash_") => {
                if let Some(node) = self.tool(tool, name, call) {
                    return vec![node];
                }
            }
            _ => {}
        }
        if let Some(link) = self.known.of_function(&path.join("::")) {
            let title = self.title_of(&link);
            let mut node = self.node(NodeKind::Call, title, call).code(code(call));
            node.links.push(link);
            return vec![node];
        }
        let mut nodes = self.all(&call.args);
        let is_constructor = names.last().is_some_and(|name| name.starts_with(char::is_uppercase));
        if is_constructor {
            return nodes;
        }
        nodes.extend(self.own(&path, call));
        nodes
    }
    /// A function of one of the crates next to Ash, such as `ash_cache::fetch(key, ttl, || ..)`.
    fn tool(&mut self, tool: &str, name: &str, call: &ExprCall) -> Option<Node> {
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
        let is_closure = |arg: &&Expr| matches!(arg, Expr::Closure(_));
        let given: Vec<String> =
            call.args.iter().filter(|arg| !is_closure(arg)).map(code).collect();
        let node = self.node(kind, title, call).code(given.join(", "));
        let inside = call.args.iter().find(is_closure).map(|arg| self.handler(arg));
        Some(Node { failure, ..node.inside(label, inside.unwrap_or_default()) })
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
        let path = match &*call.receiver {
            Expr::Path(path) => segments(&path.path),
            Expr::Call(call) => match &*call.func {
                Expr::Path(path) => segments(&path.path),
                _ => return None,
            },
            _ => return None,
        };
        let file = self.file.clone()?;
        if !types.iter().any(|type_| self.known.sources.is_of_type(&file, &path, type_)) {
            return None;
        }
        if types[0] != "Remote" {
            let is_later = method == "send_later";
            let title = if is_later { phrases::SEND_LATER } else { phrases::SEND_MESSAGE };
            return Some(self.node(NodeKind::Mail, title, call).code(code(call)));
        }
        let title = phrases::ASK_REMOTE.with([("name", path.join("::").into())]);
        let address = call.args.first();
        let address = address.map(|arg| literal_text(arg).unwrap_or_else(|| code(arg)));
        let asked = format!("{} {}", method.to_uppercase(), address.unwrap_or_default());
        Some(self.node(NodeKind::Remote, title, call).code(asked.trim()))
    }
    /// A function of the application, unless it only computes something. That is a line of code.
    fn own(&mut self, path: &[String], at: &impl Spanned) -> Option<Node> {
        let (function, inside) = self.follow(path)?;
        let says_something = function.about.is_some() || inside.iter().any(matters);
        says_something.then(|| self.called(&function, inside, at))
    }
    fn called(&mut self, function: &Function, inside: Vec<Node>, at: &impl Spanned) -> Node {
        let title = match &function.about {
            Some(about) => Text::own(about),
            None => phrases::CALL.with([("name", function.name.as_str().into())]),
        };
        self.node(NodeKind::Call, title, at).code(code(at)).inside(None, inside)
    }
    fn title_of(&self, link: &Link) -> Text {
        let (resource, action) = link.id.rsplit_once('.').unwrap_or((&link.id, ""));
        let resource = text::last_segment(resource);
        phrases::RUN_ACTION.with([("action", action.into()), ("resource", resource.into())])
    }
    /// `ash::read(..)`, `ash::create(..)` and so on.
    fn ash_call(&mut self, name: &str, call: &ExprCall) -> Option<Node> {
        use NodeKind::{Read, Write};
        let (kind, phrase, unknown, label, type_) = match name {
            "read" | "stream" | "page" => {
                (Read, phrases::READ_MANY, phrases::READ_SOME, "reads", ActionType::Read)
            }
            "read_one" | "read_first" | "get" | "first" | "load" => {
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
            "bulk_update" => {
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
        let found: Vec<Known_> = call.args.iter().map(|arg| self.about(arg)).collect();
        let resource = found.iter().find_map(|about| about.resource);
        let action = found.iter().find_map(|about| about.action).or_else(|| {
            // `ash::bulk_update(query, "cancel", ..)`
            let text = call.args.iter().find_map(literal_text)?;
            resource?.action(Atom::new(&text)).map(|action| action.name)
        });
        let Some(resource) = resource else {
            return Some(self.node(kind, unknown, call).code(code(call)));
        };
        let short = text::last_segment(resource.name().as_str()).to_owned();
        let own = action.or_else(|| resource.primary_action(type_).map(|action| action.name));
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
        Some(node)
    }

    fn method(&mut self, call: &ExprMethodCall) -> Vec<Node> {
        let name = call.method.to_string();
        if name == "add"
            && let Expr::Call(new) = beginning(&call.receiver)
            && let Expr::Path(function) = &*new.func
            && segments(&function.path).ends_with(&["Later".to_owned(), "new".to_owned()])
        {
            return vec![self.later(new, call)];
        }
        if let Some(node) = self.remote(call) {
            return vec![node];
        }
        let mut nodes = self.inside(&call.receiver);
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
            "add_error" => nodes.extend(self.refusal(call.args.first(), call)),
            "ok_or" | "ok_or_else" => {
                let error = match call.args.first() {
                    Some(Expr::Closure(closure)) => Some(&*closure.body),
                    other => other,
                };
                let refusal = self.refusal(error, call);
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
                        (subject, self.closure(&closure.body))
                    }
                    // `.map(size_of)`
                    Some(Expr::Path(function)) => {
                        let inside = self.own(&segments(&function.path), function);
                        (code(&call.receiver), inside.into_iter().collect())
                    }
                    _ => return nodes,
                };
                if !inside.is_empty() {
                    nodes.push(node.code(compact(&subject)).inside(None, inside));
                }
            }
            "and_then" | "or_else" | "unwrap_or_else"
                if matches!(call.args.first(), Some(Expr::Path(_))) =>
            {
                if let Some(Expr::Path(function)) = call.args.first() {
                    nodes.extend(self.own(&segments(&function.path), function));
                }
            }
            _ => {
                nodes.extend(self.all(&call.args));
                // A method of a type of the application, when it is the only one with this name
                let is_own = self.about(&call.receiver).resource.is_none() && nodes.is_empty();
                if is_own
                    && let Expr::Path(receiver) = &*call.receiver
                    && receiver.path.is_ident("self")
                {
                    let path = ["Self".to_owned(), name];
                    if let Some((function, inside)) = self.follow(&path) {
                        nodes.push(self.called(&function, inside, call));
                    }
                }
            }
        }
        nodes
    }

    // -------------------------------------------------------------------------------------- Errors

    /// An error that ends the action, with what clients get to know.
    fn refusal(&mut self, error: Option<&Expr>, at: &impl Spanned) -> Vec<Node> {
        let Some(error) = error else { return vec![] };
        // The error of something that has failed before
        if self.decides && matches!(error, Expr::Path(path) if path.path.get_ident().is_some()) {
            return vec![self.node(NodeKind::Fail, phrases::REFUSE_SAME, at)];
        }
        if matches!(error, Expr::Path(_))
            || matches!(error, Expr::MethodCall(call) if call.method == "into" && matches!(&*call.receiver, Expr::Path(_)))
        {
            return vec![];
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

    // --------------------------------------------------------------------------------- What is what

    /// What an expression is about: the resource of a query, record or changeset, and its action.
    fn about(&self, expr: &Expr) -> Known_ {
        match expr {
            Expr::Path(path) => {
                let Some(name) = path.path.segments.last().map(|last| last.ident.to_string())
                else {
                    return Known_::default();
                };
                if let Some(known) = self.variables.get(&name) {
                    return known.clone();
                }
                Known_ { resource: self.known.resource_by_name(&name), ..Known_::default() }
            }
            Expr::Reference(inner) => self.about(&inner.expr),
            Expr::Try(inner) => self.about(&inner.expr),
            Expr::Paren(inner) => self.about(&inner.expr),
            // `order.clone()`, `Order::query().filter(..)`
            Expr::MethodCall(call) => {
                let about = self.about(&call.receiver);
                let is_same = !matches!(
                    call.method.to_string().as_str(),
                    "value" | "field" | "get_attribute" | "get_argument" | "len" | "is_empty"
                );
                match is_same {
                    true => Known_ { code: about.code.map(|_| code(expr)), ..about },
                    false => Known_::default(),
                }
            }
            Expr::Call(call) => {
                let Expr::Path(function) = &*call.func else { return Known_::default() };
                let path = segments(&function.path);
                let names: Vec<&str> = path.iter().map(String::as_str).collect();
                match names[..] {
                    [.., resource, "query"] => {
                        let resource = self.known.resource_by_name(resource);
                        Known_ { code: resource.map(|_| code(expr)), resource, action: None }
                    }
                    [.., "Changeset" | "ActionInput", name] if name.starts_with("for_") => {
                        let resource = call.args.first().and_then(|arg| self.about(arg).resource);
                        let action = call.args.iter().skip(1).find_map(literal_text);
                        let action = action.map(|action| Atom::new(&action));
                        Known_ { resource, action, code: Some(code(expr)) }
                    }
                    _ => Known_::default(),
                }
            }
            _ => Known_::default(),
        }
    }
    fn resource_of(&self, node: &Node) -> Option<Resource> {
        let link = node.links.first()?;
        let is_record = matches!(node.kind, NodeKind::Read | NodeKind::Write);
        let id = link.id.rsplit_once('.').map_or(&*link.id, |(resource, _)| resource);
        self.known.resources.iter().find(|r| is_record && r.name().as_str() == id).copied()
    }
}

/// Whether a node is more than a line of code.
fn matters(node: &Node) -> bool {
    !matches!(node.kind, NodeKind::Compute | NodeKind::Return) || !node.branches.is_empty()
}
/// A choice between branches that do nothing is a value, and not a decision.
fn is_empty(node: &Node) -> bool {
    node.branches.iter().all(|branch| branch.nodes.is_empty())
}
fn segments(path: &syn::Path) -> Vec<String> {
    path.segments.iter().map(|segment| segment.ident.to_string()).collect()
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
fn code(part: &impl Spanned) -> String {
    compact(&part.span().source_text().unwrap_or_default())
}
fn literal_text(expr: &Expr) -> Option<String> {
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
fn is_plain(expr: &Expr) -> bool {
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
            let path = segments(&path.path);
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
        Expr::Path(path) => names.extend(segments(&path.path)),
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
