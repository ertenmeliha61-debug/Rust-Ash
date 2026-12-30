//! How deeply input is nested. Everything that is done with a value or an expression follows how it is
//! nested, and so does dropping it, which can not be given more stack. So input that nests too deeply
//! is refused, see [`Config::max_input_depth`](crate::config::Config::max_input_depth).

use crate::config::max_input_depth;
use crate::expr::Expr;
use crate::filter::FilterInput;
use crate::{Map, Value};

/// Whether the containers in a value nest deeper than input may.
pub(crate) fn is_value_too_deep(value: &Value) -> bool {
    let is_container = matches!(
        value,
        Value::List(_)
            | Value::Tuple(_)
            | Value::Map(_)
            | Value::Keyword(_)
            | Value::Struct(_)
            | Value::Union(_)
            | Value::Range(_)
            | Value::Expr(_)
    );
    is_container && Nesting::new(max_input_depth(), [Part::Value(value)]).goes_too_deep()
}
/// Whether a filter statement nests deeper than input may.
pub(crate) fn is_statement_too_deep(statement: &FilterInput) -> bool {
    Nesting::new(max_input_depth(), [Part::Statement(statement)]).goes_too_deep()
}

#[derive(Clone, Copy)]
enum Part<'a> {
    Value(&'a Value),
    Map(&'a Map),
    Expr(&'a Expr),
    Statement(&'a FilterInput),
}
struct Nesting<'a> {
    limit: usize,
    /// What still has to be looked at, with the number of containers around it.
    pending: Vec<(Part<'a>, usize)>,
}
impl<'a> Nesting<'a> {
    fn new(limit: usize, parts: impl IntoIterator<Item = Part<'a>>) -> Self {
        Nesting { limit, pending: parts.into_iter().map(|part| (part, 0)).collect() }
    }
    fn goes_too_deep(mut self) -> bool {
        while let Some((part, depth)) = self.pending.pop() {
            if depth > self.limit {
                return true;
            }
            self.add_parts_of(part, depth);
        }
        false
    }
    fn add(&mut self, parts: impl IntoIterator<Item = Part<'a>>, depth: usize) {
        self.pending.extend(parts.into_iter().map(|part| (part, depth)));
    }
    /// Records do not count: the application has loaded them, and they can refer to each other.
    fn add_parts_of(&mut self, part: Part<'a>, depth: usize) {
        let inside = depth + 1;
        match part {
            Part::Value(value) => match value {
                Value::List(items) | Value::Tuple(items) => {
                    self.add(items.iter().map(Part::Value), inside);
                }
                Value::Map(map) => self.add([Part::Map(map)], depth),
                Value::Keyword(keyword) => {
                    self.add(keyword.iter().map(|(_, value)| Part::Value(value)), inside);
                }
                Value::Struct(value) => {
                    self.add(value.fields.values().map(Part::Value), inside);
                }
                Value::Union(union) => self.add([Part::Value(&union.value)], inside),
                Value::Range(range) => {
                    self.add(range.lower.iter().chain(&range.upper).map(Part::Value), inside);
                }
                Value::Expr(expr) => self.add([Part::Expr(expr)], depth),
                _ => {}
            },
            Part::Map(map) => {
                self.add(map.iter().flat_map(|(key, value)| [key, value]).map(Part::Value), inside);
            }
            Part::Expr(expr) => match expr {
                Expr::Value(value) => self.add([Part::Value(value)], depth),
                // Long chains count once, because they are kept shallow.
                Expr::Bool(op, ..) => {
                    self.add(expr.operands(*op).into_iter().map(Part::Expr), inside);
                }
                expr => self.add(expr.children().into_iter().map(Part::Expr), inside),
            },
            Part::Statement(statement) => match statement {
                FilterInput::Expr(expr) => self.add([Part::Expr(expr)], depth),
                FilterInput::Map(map) => self.add([Part::Map(map)], depth),
                FilterInput::Keyword(keyword) => {
                    self.add(keyword.iter().map(|(_, value)| Part::Value(value)), inside);
                }
                FilterInput::List(items) => {
                    self.add(items.iter().map(Part::Statement), inside);
                }
                FilterInput::Filter(_) => {}
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_deeper(part: Part<'_>, limit: usize) -> bool {
        Nesting::new(limit, [part]).goes_too_deep()
    }

    #[test]
    fn containers_and_expressions_count() {
        let nested = |depth: usize| (0..depth).fold(Value::Int(1), |value, _| Value::list([value]));
        assert!(!is_deeper(Part::Value(&Value::Int(1)), 0));
        assert!(!is_deeper(Part::Value(&nested(5)), 5));
        assert!(is_deeper(Part::Value(&nested(6)), 5));

        let negated = |depth: usize| (0..depth).fold(Expr::from(true), |expr, _| expr.not());
        assert!(!is_deeper(Part::Expr(&negated(5)), 5));
        assert!(is_deeper(Part::Expr(&negated(6)), 5));
        let mixed = Expr::Value(Value::expr(negated(4))).not();
        assert!(is_deeper(Part::Expr(&mixed), 4));

        let chain = (0..10_000).map(Expr::from).reduce(Expr::or).unwrap();
        assert!(!is_deeper(Part::Expr(&chain), 1));
    }

    #[test]
    fn statements_count_like_the_values_that_they_are_made_of() {
        let nested = |depth: usize| {
            (0..depth).fold(Value::Int(1), |value, _| Value::map(Map::new().with("not", value)))
        };
        for value in [nested(6), Value::list([nested(5)])] {
            let statement = FilterInput::from(value);
            assert!(is_deeper(Part::Statement(&statement), 5));
            assert!(!is_deeper(Part::Statement(&statement), 6));
        }
    }
}
