//! What is inside of functions, for people who want to know what an action does without reading its code.
//!
//! Ash knows what its own changes and validations do, but not what a closure or function does. So this reads
//! the source code, and keeps what matters: decisions, loops, what is read and written, SQL statements, and
//! the ways in which the action can be refused. Functions of the application that it calls are followed.
//! Everything has the code that it was made from next to it, because a summary can leave something out.
//!
//! People use it to review code, and take what is not shown for something that does not happen. So a call that
//! can not be followed is never left out, and never followed by guessing: it is a node of the kind `Unseen`.
//!
//! * [`source`] has the files, and which of them belong together.
//! * [`names`] finds what a name means, [`types`] what a value is, and [`index`] what rust-analyzer says about both.
//! * [`rust`] goes through the code, with [`calls`], [`implicit`] and [`values`], and [`sql`] through statements.
//!
//! Only builds with debug assertions know their source code, so there is nothing of this in others.

mod calls;
mod cfg;
mod implicit;
mod index;
mod names;
mod rust;
mod source;
mod sql;
#[cfg(test)]
mod tests;
mod types;
mod values;

use crate::blueprint::{Node, Source};
use crate::known::Known;
pub(crate) use source::{Sources, is_of_ash};

/// How much of a function is shown. More than that is one node that says that there is more.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// How far calls of functions are followed.
    pub depth: usize,
    /// How many nodes a function can have, with all that it calls.
    pub nodes: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Limits { depth: 12, nodes: 400 }
    }
}

/// Longer code is cut off. The page shows all of it with the step.
const MAX_CODE: usize = 240;

/// The logic of a definition such as `change |changeset, _| ..` or `run place_order`.
pub(crate) fn of_code(known: &Known, source: Option<&Source>, id: &str) -> Vec<Node> {
    let Some(source) = source else { return vec![] };
    let Some(code) = &source.code else { return vec![] };
    numbered(rust::of_definition(known, &source.file, source.line, code), id)
}
/// The part of the definition of an action that is one of its options, such as `error_handler |_, error| ..`.
pub(crate) fn option(definition: &Source, name: &str) -> Option<Source> {
    let (line, code) = rust::option(definition.code.as_ref()?, name)?;
    let line = definition.line + line.checked_sub(1)?;
    Some(Source { file: definition.file.clone(), line, code: Some(code) })
}
/// The logic of a type of the application that implements a trait of Ash, by its name in Rust. `near` is a file
/// of the same crate.
pub(crate) fn of_type(known: &Known, near: Option<&str>, name: &str, id: &str) -> Vec<Node> {
    let is_own = !name.starts_with("Ash.") && !name.starts_with("ash::") && !name.contains("{{");
    match near.filter(|_| is_own && cfg!(debug_assertions)) {
        Some(near) => numbered(rust::of_type(known, near, name), id),
        None => vec![],
    }
}

/// Gives every node an id of its own.
fn numbered(mut nodes: Vec<Node>, id: &str) -> Vec<Node> {
    for (index, node) in nodes.iter_mut().enumerate() {
        node.id = format!("{id}/{index}");
        for (number, branch) in node.branches.iter_mut().enumerate() {
            let inside = std::mem::take(&mut branch.nodes);
            branch.nodes = numbered(inside, &format!("{}.{number}", node.id));
        }
    }
    nodes
}

/// Code on a single line, without what only matters to the compiler.
fn compact(code: &str) -> String {
    let words: Vec<&str> = code.split_whitespace().collect();
    let mut text = words.join(" ");
    let replaced = [
        (" .", "."),
        ("( ", "("),
        (" )", ")"),
        ("[ ", "["),
        (" ]", "]"),
        (",)", ")"),
        (", }", " }"),
        (" ?", "?"),
    ];
    for (long, short) in replaced {
        text = text.replace(long, short);
    }
    // `expr!(stock < 5)` is an expression anyway, and how an error is made says nothing about the logic.
    text = without_call(&text, "expr!(", true);
    text = without_call(&text, ".map_err(", false);
    // The whole text is in the source code.
    match text.chars().count() > MAX_CODE {
        true => format!("{}…", text.chars().take(MAX_CODE).collect::<String>()),
        false => text,
    }
}
/// Takes a call out of a text, and leaves its arguments there when it `keeps` them.
fn without_call(text: &str, start: &str, keeps: bool) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some(at) = rest.find(start) {
        out.push_str(&rest[..at]);
        let inner = &rest[at + start.len()..];
        let mut depth = 1;
        let end = inner.char_indices().find_map(|(index, char)| {
            depth += match char {
                '(' => 1,
                ')' => -1,
                _ => 0,
            };
            (depth == 0).then_some(index)
        });
        let Some(end) = end else {
            // Parentheses in a text are not counted right. The code stays as it is then.
            return text.to_owned();
        };
        if keeps {
            out.push_str(&inner[..end]);
        }
        rest = &inner[end + 1..];
        if !keeps {
            rest = rest.strip_prefix('?').unwrap_or(rest);
        }
    }
    out.push_str(rest);
    out
}
