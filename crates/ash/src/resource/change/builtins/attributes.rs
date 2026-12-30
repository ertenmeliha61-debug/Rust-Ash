use super::super::{AtomicChange, AtomicValue, Change};
use crate::changeset::{ChangesetData, if_else};
use crate::comparable;
use crate::expr::function::Evaluated;
use crate::expr::{EvalOpts, Template, eval};
use crate::resource::options::Options;
use crate::resource::{ActionType, DefaultValue};
use crate::types;
use crate::{
    AshError, Atom, Changeset, Context, ErrorKind, Expr, Keyword, Map, Result, Value, atom,
};
use std::any::Any;
use std::sync::Arc;

/// See [`super::set_attribute`].
pub struct SetAttribute {
    pub attribute: Atom,
    /// A value, a template, or a function without arguments.
    pub value: Expr,
    pub set_when_nil: bool,
    pub new: bool,
}
impl SetAttribute {
    pub(super) fn from_options(attribute: Atom, value: Expr, opts: Keyword) -> Result<Self> {
        if let Expr::Value(Value::Function(function)) = &value
            && function.arity != 0
        {
            return Err(AshError::framework("only 0 argument functions are supported"));
        }
        let opts = Options::new(opts, &["set_when_nil?", "new?"])?;
        Ok(SetAttribute {
            attribute,
            value,
            set_when_nil: opts.bool("set_when_nil?", true)?,
            new: opts.bool("new?", false)?,
        })
    }
    /// Lets the data layer evaluate the value.
    fn set_expression(&self, changeset: Changeset, value: Expr) -> Changeset {
        let value = self.unless_nil(value);
        if changeset.action_type == ActionType::Create {
            changeset.atomic_set(self.attribute, value)
        } else {
            changeset.atomic_update(self.attribute, value)
        }
    }
    /// Keeps the current value when the new one is `nil`, if the options say so.
    fn unless_nil(&self, value: Expr) -> Expr {
        if self.set_when_nil || self.new {
            return value;
        }
        let is_nil = Expr::call("is_nil", vec![value.clone()]);
        if_else(is_nil, Expr::atomic_ref(self.attribute), value)
    }
    fn resolve(&self, changeset: &Changeset) -> Result<Value> {
        match &self.value {
            // The time that the write applies to, like in the default of an attribute.
            Expr::Value(Value::Function(f)) if &*f.name == "DateTime.utc_now" => {
                Ok(changeset.resolve_default(&DefaultValue::utc_now(), self.attribute))
            }
            Expr::Value(Value::Function(function)) => function.call(&[]),
            value => crate::SubjectRef::from(changeset).fill_value(value),
        }
    }
}
impl Change for SetAttribute {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.SetAttribute")
    }
    fn opts(&self) -> Keyword {
        Keyword::new()
            .with("attribute", self.attribute)
            .with("value", self.value.clone())
            .with("set_when_nil?", self.set_when_nil)
            .with("new?", self.new)
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {
        if self.new && changeset.changing_attribute(self.attribute) {
            return changeset;
        }
        match self.resolve(&changeset) {
            Err(error) => changeset.add_error(error),
            Ok(Value::Expr(value)) => self.set_expression(changeset, Arc::unwrap_or_clone(value)),
            Ok(value) if value.is_nil() && !self.set_when_nil && !self.new => changeset,
            Ok(value) => changeset.force_change_attribute(self.attribute, value),
        }
    }
    fn atomic(&self, changeset: &Changeset, _context: &Context) -> Result<Atomic> {
        let value = self.resolve(changeset)?;
        let current = Expr::atomic_ref(self.attribute);
        let value = if self.new {
            let is_nil = Expr::call("is_nil", vec![current.clone()]);
            if_else(is_nil, Expr::value(value), current)
        } else if value.is_nil() && !self.set_when_nil {
            return Ok(types::Atomic::Atomic(AtomicChange::none()));
        } else if let Value::Expr(value) = value {
            self.unless_nil(Arc::unwrap_or_clone(value))
        } else {
            Expr::value(value)
        };
        Ok(types::Atomic::Atomic(AtomicChange::set(self.attribute, value)))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}
type Atomic = types::Atomic<AtomicChange>;

/// See [`super::atomic_update`].
pub struct AtomicUpdate {
    pub attribute: Atom,
    pub expr: Expr,
    /// Cast to the type of the attribute, and check its constraints.
    pub cast: bool,
}
impl AtomicUpdate {
    fn value(&self, changeset: &Changeset) -> Result<AtomicValue> {
        // In an upsert, the stored value counts more than the default for a new record.
        let expr = self.expr.map(&mut |expr| match expr {
            Expr::Template(Template::AtomicRef(field)) => Some(changeset.atomic_ref(*field)),
            _ => None,
        });
        let expr = fill(changeset, &expr)?;
        Ok(if self.cast { AtomicValue::Expr(expr) } else { AtomicValue::Raw(expr) })
    }
}
impl Change for AtomicUpdate {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.Atomic")
    }
    fn opts(&self) -> Keyword {
        Keyword::new()
            .with("attribute", self.attribute)
            .with("expr", self.expr.clone())
            .with("cast_atomic?", self.cast)
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {
        match self.value(&changeset) {
            Ok(AtomicValue::Expr(expr)) => changeset.atomic_update(self.attribute, expr),
            Ok(AtomicValue::Raw(expr)) => changeset.atomic_update_raw(self.attribute, expr),
            Err(error) => changeset.add_error(error),
        }
    }
    fn atomic(&self, changeset: &Changeset, _context: &Context) -> Result<Atomic> {
        Ok(types::Atomic::Atomic(AtomicChange::set(self.attribute, self.value(changeset)?)))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

/// See [`super::atomic_set`].
pub struct AtomicSet {
    pub attribute: Atom,
    pub expr: Expr,
    /// Cast to the type of the attribute, and check its constraints.
    pub cast: bool,
}
impl AtomicSet {
    fn value(&self, changeset: &Changeset) -> Result<AtomicValue> {
        let expr = fill(changeset, &self.expr)?;
        Ok(if self.cast { AtomicValue::Expr(expr) } else { AtomicValue::Raw(expr) })
    }
}
impl Change for AtomicSet {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.AtomicSet")
    }
    fn opts(&self) -> Keyword {
        Keyword::new()
            .with("attribute", self.attribute)
            .with("expr", self.expr.clone())
            .with("cast_atomic?", self.cast)
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {
        match self.value(&changeset) {
            Ok(AtomicValue::Expr(expr)) => changeset.atomic_set(self.attribute, expr),
            Ok(AtomicValue::Raw(expr)) => changeset.atomic_set_raw(self.attribute, expr),
            Err(error) => changeset.add_error(error),
        }
    }
    fn atomic(&self, changeset: &Changeset, _context: &Context) -> Result<Atomic> {
        let value = self.value(changeset)?;
        Ok(types::Atomic::Atomic(AtomicChange::set_on_create(self.attribute, value)))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}
fn fill(changeset: &Changeset, expr: &Expr) -> Result<Expr> {
    changeset.fill_template(expr)
}

/// See [`super::increment`].
pub struct Increment {
    pub attribute: Atom,
    pub amount: Expr,
    pub overflow_limit: Option<Expr>,
}
impl Increment {
    pub(super) fn from_options(attribute: Atom, opts: Keyword) -> Result<Self> {
        let opts = Options::new(opts, &["amount", "overflow_limit"])?;
        Ok(Increment {
            attribute,
            amount: opts.get("amount").map_or_else(|| 1.into(), Expr::value),
            overflow_limit: opts.get("overflow_limit").map(Expr::value),
        })
    }
    fn next(&self, changeset: &Changeset, amount: &Expr, limit: Option<&Expr>) -> Result<Value> {
        let current = changeset.get_data(self.attribute);
        let sum = Expr::op("+", current.clone(), amount.clone());
        let value = match eval(&sum, &EvalOpts::default())? {
            Evaluated::Known(value) if !value.is_nil() => value,
            _ => {
                return Err(AshError::framework(format!(
                    "cannot increment {:?}: {current:?} is not a number",
                    self.attribute
                )));
            }
        };
        let limit = limit.and_then(Expr::to_value);
        let overflows = limit.is_some_and(|limit| comparable::greater_than(&value, &limit));
        Ok(if overflows { amount.to_value().unwrap_or(value) } else { value })
    }
}
impl Change for Increment {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.Increment")
    }
    fn opts(&self) -> Keyword {
        Keyword::new()
            .with("attribute", self.attribute)
            .with("amount", self.amount.clone())
            .with("overflow_limit", self.overflow_limit.clone().map(Value::expr))
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {
        let options = fill(&changeset, &self.amount).and_then(|amount| {
            let limit = self.overflow_limit.as_ref().map(|limit| fill(&changeset, limit));
            Ok((amount, limit.transpose()?))
        });
        let (amount, limit) = match options {
            Ok(options) => options,
            Err(error) => return changeset.add_error(error),
        };
        let increment = Increment {
            attribute: self.attribute,
            amount: amount.clone(),
            overflow_limit: limit.clone(),
        };
        changeset.before_action(move |changeset| {
            match increment.next(&changeset, &amount, limit.as_ref()) {
                Ok(value) => changeset.force_change_attribute(increment.attribute, value),
                Err(error) => changeset.add_error(error),
            }
        })
    }
    fn atomic(&self, changeset: &Changeset, _context: &Context) -> Result<Atomic> {
        let amount = fill(changeset, &self.amount)?;
        let sum = Expr::op("+", Expr::atomic_ref(self.attribute), amount.clone());
        let value = match &self.overflow_limit {
            None => sum,
            Some(limit) => {
                let overflows = Expr::op(">", sum.clone(), fill(changeset, limit)?);
                if_else(overflows, amount, sum)
            }
        };
        Ok(types::Atomic::Atomic(AtomicChange::set(self.attribute, value)))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

/// See [`super::optimistic_lock`].
pub struct OptimisticLock {
    pub attribute: Atom,
}
impl Change for OptimisticLock {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.OptimisticLock")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("attribute", self.attribute)
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        let version = changeset.get_data(self.attribute);
        let unchanged = Map::new().with(self.attribute, Map::new().with("eq", version));
        let increment =
            Increment { attribute: self.attribute, amount: 1.into(), overflow_limit: None };
        increment.change(changeset.filter(unchanged), context)
    }
    fn atomic(&self, changeset: &Changeset, _context: &Context) -> Result<Atomic> {
        let ChangesetData::Record(record) = &changeset.data else {
            return Ok(types::Atomic::NotAtomic(
                "Cannot use `optimistic_lock` when updating a query, because we must know the \
                 previous version."
                    .into(),
            ));
        };
        let version = record.value(self.attribute);
        let current = Expr::field(self.attribute);
        let stale = Map::new()
            .with("resource", format!("{:?}", changeset.resource))
            .with("filter", Map::new().with(self.attribute, version.clone()));
        let error = error(ErrorKind::StaleRecord, stale);
        let next = Expr::op("+", current.clone(), 1);
        let value = if_else(current.eq(version), next, error);
        Ok(types::Atomic::Atomic(AtomicChange::set(self.attribute, value)))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}
/// `error(kind, fields)`
fn error(kind: ErrorKind, fields: Map) -> Expr {
    Expr::call("error", vec![Atom::new(kind.name()).into(), fields.into()])
}

/// See [`super::prevent_change`].
pub struct PreventChange {
    pub field: Atom,
}
impl Change for PreventChange {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.PreventChange")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("field", self.field)
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {
        let field = self.field;
        changeset.before_action(move |changeset| changeset.clear_change(field))
    }
}

/// See [`super::update_change`].
pub struct UpdateChange {
    pub attribute: Atom,
    pub function: Arc<dyn Fn(Value) -> Value + Send + Sync>,
}
impl Change for UpdateChange {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.UpdateChange")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("attribute", self.attribute)
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {
        let (attribute, function) = (self.attribute, self.function.clone());
        changeset.before_action(move |changeset| {
            changeset.update_change(attribute, |value| function(value))
        })
    }
}
