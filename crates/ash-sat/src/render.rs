//! Printing of expressions, laid out like the formatter of Elixir does.

use crate::Expression;

const WIDTH: usize = 98;
const INDENTATION: usize = 2;

/// A text that can be laid out in several ways.
enum Doc {
    Text(String),
    /// A space, or a line break when the surrounding group does not fit into the line.
    Break,
    Concat(Vec<Doc>),
    /// Indents by the given number of columns when the surrounding group is broken.
    Indent(Box<Doc>),
    /// Indents to the current column.
    Align(Box<Doc>),
    Group(Box<Doc>),
}

pub(crate) fn render<V>(expression: &Expression<V>, variable: &dyn Fn(&V) -> String) -> String {
    let doc = to_doc(expression, variable);
    let mut printer = Printer { out: String::new(), column: 0 };
    printer.print(&doc, 0, false);
    printer.out
}

fn to_doc<V>(expression: &Expression<V>, variable: &dyn Fn(&V) -> String) -> Doc {
    let is_binary = |e: &Expression<V>| matches!(e, Expression::And(..) | Expression::Or(..));
    let parens = |e: &Expression<V>| {
        let inner = Doc::Align(Box::new(to_doc(e, variable)));
        Doc::Concat(vec![Doc::Text("(".into()), inner, Doc::Text(")".into())])
    };
    let operand = |e: &Expression<V>, needs_parens: bool| {
        if needs_parens { parens(e) } else { to_doc(e, variable) }
    };
    let binary = |left: &Expression<V>, op: &str, right: &Expression<V>, mixed: bool| {
        let right = Doc::Concat(vec![Doc::Break, operand(right, is_binary(right))]);
        Doc::Concat(vec![
            Doc::Group(Box::new(operand(left, mixed))),
            Doc::Text(format!(" {op}")),
            Doc::Group(Box::new(Doc::Indent(Box::new(right)))),
        ])
    };
    match expression {
        Expression::Const(value) => Doc::Text(value.to_string()),
        Expression::Variable(v) => Doc::Text(variable(v)),
        Expression::Not(inner) => {
            Doc::Concat(vec![Doc::Text("not ".into()), operand(inner, is_binary(inner))])
        }
        // Mixing `and` with `or` always gets parentheses.
        Expression::And(left, right) => {
            binary(left, "and", right, matches!(**left, Expression::Or(..)))
        }
        Expression::Or(left, right) => {
            binary(left, "or", right, matches!(**left, Expression::And(..)))
        }
    }
}

struct Printer {
    out: String,
    column: usize,
}
impl Printer {
    fn print(&mut self, doc: &Doc, indentation: usize, broken: bool) {
        match doc {
            Doc::Text(text) => {
                self.out.push_str(text);
                self.column += text.chars().count();
            }
            Doc::Break if broken => {
                self.out.push('\n');
                self.out.extend(std::iter::repeat_n(' ', indentation));
                self.column = indentation;
            }
            Doc::Break => {
                self.out.push(' ');
                self.column += 1;
            }
            Doc::Concat(docs) => docs.iter().for_each(|d| self.print(d, indentation, broken)),
            Doc::Indent(doc) if broken => self.print(doc, indentation + INDENTATION, broken),
            Doc::Indent(doc) => self.print(doc, indentation, broken),
            Doc::Align(doc) => self.print(doc, self.column, broken),
            Doc::Group(doc) => {
                let fits = fits(doc, &mut { self.column }, &mut false);
                self.print(doc, indentation, !fits);
            }
        }
    }
}

/// Whether a doc without line breaks fits into the line. Breaking only helps after a break, so
/// what comes before the first one always fits.
fn fits(doc: &Doc, column: &mut usize, has_break: &mut bool) -> bool {
    if *has_break && *column > WIDTH {
        return false;
    }
    match doc {
        Doc::Text(text) => *column += text.chars().count(),
        Doc::Break => {
            *column += 1;
            *has_break = true;
        }
        Doc::Concat(docs) => return docs.iter().all(|doc| fits(doc, column, has_break)),
        Doc::Indent(doc) | Doc::Align(doc) => return fits(doc, column, has_break),
        Doc::Group(doc) => return fits(doc, column, &mut { *has_break }),
    }
    !(*has_break && *column > WIDTH)
}
