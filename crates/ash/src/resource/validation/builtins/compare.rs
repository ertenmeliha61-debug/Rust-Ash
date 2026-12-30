use super::super::{SubjectKind, Validation};
use super::support::*;
use crate::gettext::error_message;
use crate::resource::change::AtomicValidation;
use crate::types::Atomic;
use crate::{
    AshError, Atom, Context, ErrorKind, Expr, Keyword, Result, SubjectRef, Value, atom, comparable,
};

/// The options of [`super::compare`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comparison {
    GreaterThan,
    LessThan,
    GreaterThanOrEqualTo,
    LessThanOrEqualTo,
    IsEqual,
    IsNotEqual,
    IsNil,
}
use Comparison::*;
impl Comparison {
    const ALL: [Comparison; 7] = [
        GreaterThan,
        LessThan,
        GreaterThanOrEqualTo,
        LessThanOrEqualTo,
        IsEqual,
        IsNotEqual,
        IsNil,
    ];
    pub fn as_str(&self) -> &'static str {
        match self {
            GreaterThan => "greater_than",
            LessThan => "less_than",
            GreaterThanOrEqualTo => "greater_than_or_equal_to",
            LessThanOrEqualTo => "less_than_or_equal_to",
            IsEqual => "is_equal",
            IsNotEqual => "is_not_equal",
            IsNil => "is_nil",
        }
    }
    fn message(&self, value: &Expr) -> &'static str {
        match self {
            GreaterThan => error_message("must be greater than %{greater_than}"),
            LessThan => error_message("must be less than %{less_than}"),
            GreaterThanOrEqualTo => {
                error_message("must be greater than or equal to %{greater_than_or_equal_to}")
            }
            LessThanOrEqualTo => {
                error_message("must be less than or equal to %{less_than_or_equal_to}")
            }
            IsEqual => error_message("must be equal to %{is_equal}"),
            IsNotEqual => error_message("must not be equal to %{is_not_equal}"),
            IsNil if value.is_false() => error_message("must not be nil"),
            IsNil => error_message("must be nil"),
        }
    }
    fn holds(&self, value: &Value, other: &Value) -> Result<bool> {
        if let IsNil = self {
            return Ok(value.is_nil() == other.is_truthy());
        }
        let ordering = comparable::try_compare(value, other)?;
        Ok(match self {
            GreaterThan => ordering.is_gt(),
            LessThan => ordering.is_lt(),
            GreaterThanOrEqualTo => ordering.is_ge(),
            LessThanOrEqualTo => ordering.is_le(),
            IsNotEqual => ordering.is_ne(),
            IsEqual | IsNil => ordering.is_eq(),
        })
    }
    /// The operator that is true when the comparison does not hold.
    fn opposite(&self) -> &'static str {
        match self {
            GreaterThan => "<=",
            LessThan => ">=",
            GreaterThanOrEqualTo => "<",
            LessThanOrEqualTo => ">",
            IsEqual => "!=",
            IsNotEqual | IsNil => "==",
        }
    }
}

/// See [`super::compare`].
pub struct Compare {
    pub attribute: Atom,
    /// All of them have to hold.
    pub comparisons: Vec<(Comparison, Expr)>,
}

/// What a value of an option refers to.
enum Operand {
    Field(Atom),
    Value(Value),
    /// Not known yet.
    Expr(Expr),
}
impl Operand {
    fn of(option: Value) -> Result<Self> {
        Ok(match option {
            Value::Function(function) if function.arity == 0 => Operand::Value(function.call(&[])?),
            Value::Atom(name) => Operand::Field(name),
            Value::Expr(expr) => Operand::Expr((*expr).clone()),
            Value::Tuple(items) => match items.as_slice() {
                [Value::Atom(tag), Value::Atom(name)] if *tag == "ref" => Operand::Field(*name),
                [Value::Atom(tag), value] if *tag == "value" => Operand::Value(value.clone()),
                _ => Operand::Value(Value::Tuple(items)),
            },
            value => Operand::Value(value),
        })
    }
}
/// The form of an option that is shown in messages.
fn format_option(option: &Value) -> Value {
    fn text(value: &Value) -> String {
        match value {
            Value::List(items) => {
                format!("[{}]", items.iter().map(text).collect::<Vec<_>>().join(", "))
            }
            Value::Tuple(_) => format_option(value).to_string(),
            Value::Map(map) => {
                let mut entries: Vec<(String, String)> =
                    map.iter().map(|(k, v)| (k.to_string(), text(v))).collect();
                entries.sort();
                let entries = entries.into_iter().map(|(k, v)| format!("{k}: {v}"));
                format!("%{{{}}}", entries.collect::<Vec<_>>().join(", "))
            }
            value => value.to_string(),
        }
    }
    match option {
        Value::Function(function) if function.arity == 0 => function.call(&[]).unwrap_or_default(),
        Value::Tuple(items) => match items.as_slice() {
            [Value::Atom(tag), value] if *tag == "ref" || *tag == "value" => value.clone(),
            items => {
                let items: Vec<String> = items.iter().map(text).collect();
                Value::str(format!("{{{}}}", items.join(", ")))
            }
        },
        Value::List(_) | Value::Map(_) => Value::str(text(option)),
        value => value.clone(),
    }
}

impl Compare {
    pub(super) fn from_options(attribute: Atom, opts: Keyword) -> Result<Self> {
        let mut comparisons = vec![];
        for (name, value) in opts {
            let Some(comparison) =
                Comparison::ALL.into_iter().find(|comparison| name == comparison.as_str())
            else {
                let known = Comparison::ALL.map(|c| Atom::new(c.as_str()));
                return Err(AshError::framework(format!(
                    "unknown options [{name:?}], valid options are: {known:?}"
                )));
            };
            if comparison == IsNil && value.as_bool().is_none() {
                return Err(crate::resource::options::invalid("is_nil", "boolean", &value));
            }
            comparisons.push((comparison, Expr::value(value)));
        }
        Ok(Compare { attribute, comparisons })
    }
    fn message(&self) -> String {
        let messages = self.comparisons.iter().map(|(c, value)| c.message(value));
        messages.collect::<Vec<_>>().join(" and ")
    }
    fn vars(&self, value_of: impl Fn(&Expr) -> Value) -> Keyword {
        let vars = self.comparisons.iter();
        vars.map(|(c, value)| (Atom::new(c.as_str()), format_option(&value_of(value)))).collect()
    }
    fn error(&self, subject: SubjectRef<'_>, value: Value) -> AshError {
        let vars = self.vars(|expr| subject.fill_value(expr).unwrap_or_default());
        let kind = ErrorKind::InvalidAttribute;
        error_for(kind, subject, self.attribute, value, &self.message(), vars)
    }
}
impl Validation for Compare {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Validation.Compare")
    }
    fn opts(&self) -> Keyword {
        let comparisons = self.comparisons.iter();
        let opts: Keyword =
            comparisons.map(|(c, value)| (c.as_str(), Value::expr(value.clone()))).collect();
        opts.with("attribute", self.attribute)
    }
    fn supports(&self) -> Vec<SubjectKind> {
        ANY_SUBJECT.to_vec()
    }
    fn validate(&self, subject: SubjectRef<'_>, _context: &Context) -> Result<()> {
        let Some(value) = argument_or_attribute(subject, self.attribute) else {
            return Ok(());
        };
        for (comparison, option) in &self.comparisons {
            if value.is_nil() && *comparison != IsNil {
                continue;
            }
            let other = match Operand::of(subject.fill_value(option)?)? {
                Operand::Field(name) => subject.get_argument_or_attribute(name),
                Operand::Value(value) => value,
                Operand::Expr(expr) => Value::expr(expr),
            };
            if !comparison.holds(&value, &other)? {
                return Err(self.error(subject, value));
            }
        }
        Ok(())
    }
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        if is_argument(subject, self.attribute) {
            for (_, option) in &self.comparisons {
                if let Operand::Field(name) = Operand::of(subject.fill_value(option)?)?
                    && let Some(reason) = unknown_value(subject, name, "compare")
                {
                    return Ok(Atomic::NotAtomic(reason));
                }
            }
            return known(self.validate(subject, context));
        }
        let mut checks = vec![];
        for (comparison, option) in &self.comparisons {
            let other = match Operand::of(subject.fill_value(option)?)? {
                Operand::Field(name) if is_argument(subject, name) => {
                    Expr::value(subject.get_argument(name))
                }
                Operand::Field(name) => Expr::atomic_ref(name),
                Operand::Value(value) => Expr::value(value),
                Operand::Expr(expr) => expr,
            };
            let current = Expr::atomic_ref(self.attribute);
            let mut vars = vec![("field", self.attribute.into())];
            let failed = if *comparison == IsNil {
                if other.is_false() { is_nil(current) } else { is_nil(current).not() }
            } else {
                vars.push((comparison.as_str(), other.clone()));
                Expr::op(comparison.opposite(), current, other)
            };
            let check = AtomicCheck {
                field: self.attribute,
                failed,
                value: atomic_error_value(subject, self.attribute),
                message: comparison.message(option).into(),
                vars,
            };
            checks.push(check.build(context));
        }
        Ok(Atomic::Atomic(checks))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn describe(&self) -> (String, Keyword) {
        (self.message(), self.vars(|expr| Value::expr(expr.clone())))
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}
