//! Finds types that contain themselves, which could never be initialized.

use crate::types;
use crate::{Keyword, TypeRef, Value};

struct Node {
    type_: TypeRef,
    constraints: Keyword,
    /// How the type is reached: `{:field, name, declared_type}` or `:subtype_of`.
    via: Option<Value>,
}

pub(super) fn detect(type_: &TypeRef, constraints: &Keyword) -> Result<(), String> {
    walk(type_, constraints, None, &mut vec![])
}

fn walk(
    type_: &TypeRef,
    constraints: &Keyword,
    via: Option<Value>,
    path: &mut Vec<Node>,
) -> Result<(), String> {
    if let Some(inner) = type_.array_inner() {
        let items = constraints.get_keyword("items").cloned().unwrap_or_default();
        return walk(inner, &items, via, path);
    }
    // What embedded resources refer to is only known after they were built.
    if types::embedded(type_) {
        return Ok(());
    }
    let node = Node { type_: type_.clone(), constraints: constraints.clone(), via };
    let start = path.iter().position(|n| n.type_ == node.type_);
    let known = path.iter().any(|n| n.type_ == node.type_ && n.constraints == node.constraints);
    path.push(node);
    if known {
        return Err(format_cycle(&path[start.unwrap_or(0)..]));
    }
    for (type_, constraints, via) in types::referenced_types(type_, constraints) {
        walk(&type_, &constraints, Some(via), path)?;
    }
    path.pop();
    Ok(())
}

fn format_cycle(path: &[Node]) -> String {
    let lines: Vec<String> = (path.iter().enumerate())
        .map(|(index, node)| {
            let arrow = if index == 0 { "" } else { "└─ " };
            format!("    {}{arrow}{}", "  ".repeat(index), describe(node))
        })
        .collect();
    format!(
        "Recursive type cycle detected:\n\n{}\n\n\
         Set `init?: false` on one of the fields above to break the cycle, e.g.:\n\n    \
         field: [type: ..., init?: false]\n",
        lines.join("\n")
    )
}

fn describe(node: &Node) -> String {
    let type_ = &node.type_;
    match &node.via {
        None => format!("{type_:?}"),
        Some(Value::Atom(via)) if *via == "subtype_of" => format!("(subtype_of) {type_:?}"),
        Some(Value::Tuple(parts)) if parts.len() == 3 && parts[0] == Value::atom("field") => {
            format!("field {:?} (type: {:?}) -> {type_:?}", parts[1], parts[2])
        }
        Some(via) => format!("({via:?}) {type_:?}"),
    }
}
