//! Related records.
//!
//! A filter such as `comments.title == "a" and comments.hidden == false` matches when both
//! conditions are true for the same comment. So a record with to-many relationships is matched
//! once for each combination of the related records that the filter refers to: a *scenario*.

use crate::expr::Template;
use crate::page::{Page, Results};
use crate::process::with_stack;
use crate::{Atom, Expr, Record, Result, Value};

/// The relationships that an expression refers to outside of `exists`, as a tree. Parents come
/// before their children.
pub(super) struct RelationshipTree {
    paths: Vec<Vec<Atom>>,
    parents: Vec<Option<usize>>,
}
/// What a scenario picks for a relationship.
#[derive(Clone, Copy)]
pub(super) enum Binding<'a> {
    Record(&'a Record),
    /// There are no related records.
    Empty,
    /// The related record is `nil`.
    Nil,
    /// Not loaded, or hidden by a field policy.
    Unknown,
}
/// One scenario.
#[derive(Clone, Copy)]
pub(super) struct Bindings<'a> {
    tree: &'a RelationshipTree,
    picked: &'a [Binding<'a>],
}
impl<'a> Bindings<'a> {
    /// What was picked at a path; `None` when the path is not part of the tree.
    pub(super) fn get(&self, path: &[Atom]) -> Option<Binding<'a>> {
        self.tree.paths.iter().position(|known| known == path).map(|index| self.picked[index])
    }
}

impl RelationshipTree {
    pub(super) fn of(expr: &Expr) -> Self {
        let mut tree = RelationshipTree { paths: vec![], parents: vec![] };
        tree.visit(expr, 0);
        tree
    }
    pub(super) fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }
    fn add(&mut self, path: &[Atom]) -> Option<usize> {
        let (_, parent) = path.split_last()?;
        if let Some(index) = self.paths.iter().position(|known| known == path) {
            return Some(index);
        }
        let parent = self.add(parent);
        self.paths.push(path.to_vec());
        self.parents.push(parent);
        Some(self.paths.len() - 1)
    }
    /// `depth` is the number of scopes, opened by `exists`, between the expression and the record.
    fn visit(&mut self, expr: &Expr, depth: usize) {
        match expr {
            Expr::Value(_) => {}
            Expr::Ref(reference) => {
                if depth == 0 {
                    self.add(&reference.relationship_path);
                }
            }
            expr => with_stack(|| self.visit_parts(expr, depth)),
        }
    }
    fn visit_parts(&mut self, expr: &Expr, depth: usize) {
        match expr {
            Expr::Exists(exists) => {
                if depth == 0 {
                    self.add(&exists.at_path);
                }
                // Below `at_path`, the parent is not the record itself.
                if exists.at_path.is_empty() {
                    self.visit(&exists.expr, depth + 1);
                }
            }
            Expr::Parent(inner) => {
                if let Some(depth) = depth.checked_sub(1) {
                    self.visit(inner, depth);
                }
            }
            Expr::Custom(custom) => {
                self.visit(custom.simple_expression.as_ref().unwrap_or(&custom.expression), depth)
            }
            Expr::Template(Template::Ref { .. }) => {}
            other => other.children().into_iter().for_each(|child| self.visit(child, depth)),
        }
    }

    /// Calls `f` for each scenario, until it returns a result. `false` when it never does.
    pub(super) fn any_scenario(
        &self,
        record: &Record,
        f: &mut dyn FnMut(Bindings<'_>) -> Result<Option<bool>>,
    ) -> Result<bool> {
        let mut picked = Vec::with_capacity(self.paths.len());
        Ok(self.pick(record, &mut picked, f)?.unwrap_or(false))
    }
    fn pick<'a>(
        &'a self,
        record: &'a Record,
        picked: &mut Vec<Binding<'a>>,
        f: &mut dyn FnMut(Bindings<'_>) -> Result<Option<bool>>,
    ) -> Result<Option<bool>> {
        let index = picked.len();
        let Some(path) = self.paths.get(index) else { return f(Bindings { tree: self, picked }) };
        let source = self.parents[index].map_or(Binding::Record(record), |parent| picked[parent]);
        let mut next = |binding, picked: &mut Vec<Binding<'a>>| {
            picked.push(binding);
            let result = with_stack(|| self.pick(record, picked, f));
            picked.pop();
            result
        };
        let Binding::Record(source) = source else { return next(source, picked) };
        let value = path.last().and_then(|name| source.get(*name));
        match value {
            None | Some(Value::Nil) => next(Binding::Nil, picked),
            Some(Value::NotLoaded(_) | Value::ForbiddenField(_)) => next(Binding::Unknown, picked),
            Some(value) => {
                let mut related = records_in(value).peekable();
                if related.peek().is_none() {
                    return next(Binding::Empty, picked);
                }
                for related in related {
                    if let Some(result) = next(Binding::Record(related), picked)? {
                        return Ok(Some(result));
                    }
                }
                Ok(None)
            }
        }
    }
}

/// The records in the value of a loaded relationship: a record, a list, or a page.
pub(super) fn records_in(value: &Value) -> impl Iterator<Item = &Record> {
    let (one, list, page): (Option<&Record>, &[Value], &[Record]) = match value {
        Value::Record(record) => (Some(record), &[], &[]),
        Value::List(items) => (None, items, &[]),
        Value::Opaque(opaque) => {
            let page = opaque.downcast_ref::<Page>().map(|page| &page.results[..]);
            let results = || opaque.downcast_ref::<Results>().map(|results| &results[..]);
            (None, &[], page.or_else(results).unwrap_or_default())
        }
        _ => (None, &[], &[]),
    };
    one.into_iter().chain(list.iter().filter_map(Value::as_record)).chain(page)
}

/// Whether every relationship on a path is loaded, and there is no record at its end.
pub(crate) fn leads_nowhere(record: &Record, path: &[Atom]) -> bool {
    let mut current = vec![record];
    for name in path {
        let mut next = vec![];
        for record in current {
            match record.get(*name) {
                None | Some(Value::NotLoaded(_) | Value::ForbiddenField(_)) => return false,
                Some(value) => next.extend(records_in(value)),
            }
        }
        current = next;
    }
    current.is_empty()
}

/// Every record at the end of a path of relationships. Relationships that are not loaded are
/// treated as empty, unless `unknown` is set; then the result is `None`, also for ones that are
/// `nil`.
pub(super) fn related_records<'a>(
    record: &'a Record,
    path: &[Atom],
    unknown: bool,
) -> Option<Vec<&'a Record>> {
    let mut current = vec![record];
    for name in path {
        let mut next = Vec::with_capacity(current.len());
        for record in current {
            match record.get(*name) {
                None | Some(Value::Nil | Value::NotLoaded(_) | Value::ForbiddenField(_)) => {
                    if unknown {
                        return None;
                    }
                }
                Some(value) => next.extend(records_in(value)),
            }
        }
        current = next;
    }
    Some(current)
}
