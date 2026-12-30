use super::{Call, Exists, Expr, FunctionExpr, Ref, RefField, Template};
use crate::process::with_stack;
use crate::types::{TypeRef, registry};
use crate::{Atom, Value};
use std::fmt::{self, Debug as _};

fn args(f: &mut fmt::Formatter<'_>, args: &[Expr]) -> fmt::Result {
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        write!(f, "{arg:?}")?;
    }
    Ok(())
}
fn path(path: &[crate::Atom]) -> String {
    path.iter().map(|p| format!("{p}.")).collect()
}

/// A type by its short name if it has one, as in `:string` and `{:array, :string}`.
pub(crate) struct ShortType<'a>(pub &'a TypeRef);
impl fmt::Display for ShortType<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(inner) = self.0.array_inner() {
            return write!(f, "{{:array, {}}}", ShortType(inner));
        }
        match self.0.module().and_then(registry::short_name) {
            Some(name) => write!(f, "{name:?}"),
            None => write!(f, "{:?}", self.0),
        }
    }
}
/// An entry of a keyword list.
fn as_entry(item: &Expr) -> Option<(Atom, &Expr)> {
    let Expr::Tuple(pair) = item else { return None };
    match &pair[..] {
        [Expr::Value(Value::Atom(key)), value] => Some((*key, value)),
        _ => None,
    }
}

/// Renders the expression the way it is written in the `expr!` macro.
impl fmt::Debug for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Expr::Value(Value::Type(type_)) => write!(f, "{}", ShortType(type_)),
            Expr::Value(value) => write!(f, "{value:?}"),
            expr => with_stack(|| expr.fmt_parts(f)),
        }
    }
}
impl Expr {
    fn fmt_parts(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Expr::Value(value) => write!(f, "{value:?}"),
            Expr::Ref(r) => r.fmt(f),
            Expr::Call(call) => call.fmt(f),
            Expr::Bool(op, ..) => {
                let name = if *op == super::BoolOp::And { "and" } else { "or" };
                for (index, operand) in self.operands(*op).into_iter().enumerate() {
                    if index > 0 {
                        write!(f, " {name} ")?;
                    }
                    match operand {
                        Expr::Bool(..) => write!(f, "({operand:?})")?,
                        operand => write!(f, "{operand:?}")?,
                    }
                }
                Ok(())
            }
            Expr::Not(expr) => match &**expr {
                Expr::Bool(..) | Expr::Op(_) => write!(f, "not ({expr:?})"),
                Expr::Call(call) if call.operator => write!(f, "not ({expr:?})"),
                _ => write!(f, "not {expr:?}"),
            },
            Expr::Op(op) => op.fmt(f),
            Expr::Function(function) => function.fmt(f),
            Expr::Exists(exists) => exists.fmt(f),
            Expr::Parent(expr) => write!(f, "parent({expr:?})"),
            Expr::UpsertConflict(field) => write!(f, "upsert_conflict({:?})", field.name()),
            Expr::Custom(custom) => custom.expression.fmt(f),
            Expr::List(items) => {
                f.write_str("[")?;
                match items.iter().map(as_entry).collect::<Option<Vec<_>>>() {
                    None => args(f, items)?,
                    Some(entries) => {
                        for (i, (key, value)) in entries.into_iter().enumerate() {
                            let separator = if i > 0 { ", " } else { "" };
                            write!(f, "{separator}{}: {value:?}", key.as_key())?;
                        }
                    }
                }
                f.write_str("]")
            }
            Expr::Tuple(items) => {
                f.write_str("{")?;
                args(f, items)?;
                f.write_str("}")
            }
            Expr::Map(items) => {
                let is_name = |key: &Expr| matches!(key, Expr::Value(Value::Atom(_)));
                let has_names = items.iter().all(|(key, _)| is_name(key));
                f.write_str("%{")?;
                for (i, (k, v)) in items.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    match k {
                        Expr::Value(Value::Atom(name)) if has_names => {
                            write!(f, "{}: {v:?}", name.as_key())?
                        }
                        k => write!(f, "{k:?} => {v:?}")?,
                    }
                }
                f.write_str("}")
            }
            Expr::Template(template) => write!(f, "{template:?}"),
        }
    }
}
impl fmt::Debug for FunctionExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.func.name().as_str(), &self.args[..]) {
            ("get_path", [value, path]) => write_path(f, value, path),
            ("if", args) if write_if(f, args)? => Ok(()),
            (name, all) => {
                write!(f, "{name}(")?;
                args(f, all)?;
                f.write_str(")")
            }
        }
    }
}
/// Writes `value[key][other]`.
fn write_path(f: &mut fmt::Formatter<'_>, value: &Expr, path: &Expr) -> fmt::Result {
    match value {
        Expr::Op(_) | Expr::Bool(..) | Expr::Not(_) => write!(f, "({value:?})")?,
        value => write!(f, "{value:?}")?,
    }
    match path {
        Expr::Value(Value::List(keys)) => keys.iter().try_for_each(|key| write!(f, "[{key:?}]")),
        Expr::List(keys) => keys.iter().try_for_each(|key| write!(f, "[{key:?}]")),
        key => write!(f, "[{key:?}]"),
    }
}
/// Writes a condition the way it is written in `expr!`, if it has all of its branches.
fn write_if(f: &mut fmt::Formatter<'_>, args: &[Expr]) -> Result<bool, fmt::Error> {
    let [condition, then, otherwise] = args else { return Ok(false) };
    write!(f, "if {condition:?} {{ {then:?} }}")?;
    if !otherwise.is_nil() {
        write!(f, " else {{ {otherwise:?} }}")?;
    }
    Ok(true)
}
impl fmt::Debug for Ref {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.combinations {
            f.write_str("combinations(")?;
        }
        f.write_str(&path(&self.relationship_path))?;
        match &self.field {
            RefField::Calculation(calculation) => write!(f, "{calculation:?}")?,
            RefField::Aggregate(aggregate) => write!(f, "{aggregate:?}")?,
            field => write!(f, "{}", field.name())?,
        }
        if self.combinations { f.write_str(")") } else { Ok(()) }
    }
}
impl fmt::Debug for Call {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.operator && self.args.len() == 2 {
            let operand = |expr: &Expr| match expr {
                Expr::Call(call) if call.operator => format!("({expr:?})"),
                Expr::Op(_) | Expr::Bool(..) => format!("({expr:?})"),
                _ => format!("{expr:?}"),
            };
            let (left, right) = (operand(&self.args[0]), operand(&self.args[1]));
            return write!(f, "{left} {} {right}", self.name);
        }
        if self.name == "get_path"
            && let [value, path] = &self.args[..]
        {
            return write_path(f, value, path);
        }
        if self.name == "if" {
            match &self.args[..] {
                [Expr::Value(Value::Bool(true)), then, _] => return then.fmt(f),
                [Expr::Value(Value::Bool(false) | Value::Nil), _, otherwise] => {
                    return otherwise.fmt(f);
                }
                args if write_if(f, args)? => return Ok(()),
                _ => {}
            }
        }
        write!(f, "{}{}(", path(&self.relationship_path), self.name)?;
        args(f, &self.args)?;
        for (i, (name, value)) in self.named.iter().flatten().enumerate() {
            if i > 0 || !self.args.is_empty() {
                f.write_str(", ")?;
            }
            write!(f, "{}: {value:?}", name.as_key())?;
        }
        f.write_str(")")
    }
}
impl fmt::Debug for Exists {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}exists(", path(&self.at_path))?;
        match &self.resource {
            Some(resource) => write!(f, "{resource:?}")?,
            None => {
                let path: Vec<&str> = self.path.iter().map(|p| p.as_str()).collect();
                f.write_str(&path.join("."))?
            }
        }
        write!(f, ", {:?})", self.expr)
    }
}
impl fmt::Debug for Template {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Template::Actor(path) if path.len() == 1 => write!(f, "^actor({:?})", path[0]),
            Template::Actor(path) => write!(f, "^actor({path:?})"),
            Template::Arg(name) => write!(f, "^arg({name:?})"),
            Template::Context(path) if path.len() == 1 => write!(f, "^context({:?})", path[0]),
            Template::Context(path) => write!(f, "^context({path:?})"),
            Template::Tenant => f.write_str("^tenant()"),
            Template::AtomicRef(name) => write!(f, "^atomic_ref({name:?})"),
            Template::Ref { path, name } if path.is_empty() => write!(f, "^ref({name:?})"),
            Template::Ref { path, name } => write!(f, "^ref({path:?}, {name:?})"),
            Template::Combinations(name) => write!(f, "^combinations({name:?})"),
            Template::Previous(name) => write!(f, "previous({name:?})"),
        }
    }
}
