//! What `emit` in an action turns into: a change, or a preparation in generic actions.

use super::{Signal, emit_many};
use crate::error::AshError;
use crate::expr::Template;
use crate::resource::change::{AtomicChange, BatchItem, Change};
use crate::resource::preparation::Preparation;
use crate::resource::validation::SubjectKind;
use crate::resource::{Emit, SignalPhase};
use crate::types::Atomic;
use crate::{
    ActionInput, Atom, Changeset, Context, Expr, Keyword, Map, Record, Result, SubjectRef, Value,
    atom,
};
use std::sync::Arc;

/// The change that emits the signal (`Ash.Resource.Change.EmitSignal`).
pub(crate) fn change(emit: &Emit) -> Arc<dyn Change> {
    Arc::new(EmitSignal(emit.clone()))
}
/// The preparation that emits the signal (`Ash.Resource.Preparation.EmitSignal`).
pub(crate) fn preparation(emit: &Emit) -> Arc<dyn Preparation> {
    Arc::new(EmitSignal(emit.clone()))
}

#[derive(Clone)]
struct EmitSignal(Emit);

/// The value of a signal field, with its templates filled in.
enum FieldValue {
    Value(Value),
    /// The value of an attribute before the action.
    Previous(Atom),
}
type Fields = Vec<(Atom, FieldValue)>;

impl EmitSignal {
    fn signal(&self) -> Result<&'static Signal> {
        self.0.signal_module.signal(self.0.signal).ok_or_else(|| {
            AshError::framework(format!(
                "{:?} has no signal named `{:?}`.",
                self.0.signal_module, self.0.signal
            ))
        })
    }
    fn options(&self) -> Keyword {
        let Emit { signal_module, signal, phase, fields, values, .. } = &self.0;
        let pairs = |(name, field): &(Atom, Atom)| (*name, Value::Atom(*field));
        Keyword::new()
            .with(atom!("signal_module"), signal_module.name())
            .with(atom!("signal"), *signal)
            .with(atom!("phase"), Atom::new(phase.as_str()))
            .with(atom!("fields"), fields.iter().map(pairs).collect::<Keyword>())
            .with(
                atom!("values"),
                values.iter().map(|(k, v)| (*k, Value::expr(v.clone()))).collect::<Keyword>(),
            )
    }
    /// Fills in the templates of `values`.
    fn values(&self, subject: SubjectRef<'_>) -> Result<Fields> {
        let value = |(name, expr): &(Atom, Expr)| {
            Ok((
                *name,
                match expr {
                    Expr::Template(Template::Previous(field)) => FieldValue::Previous(*field),
                    expr => FieldValue::Value(subject.fill_value(expr)?),
                },
            ))
        };
        self.0.values.iter().map(value).collect()
    }
    fn uses_previous(&self) -> bool {
        let is_previous =
            |(_, expr): &(Atom, Expr)| matches!(expr, Expr::Template(Template::Previous(_)));
        self.0.values.iter().any(is_previous)
    }
    /// Builds a payload. Signal fields without a mapping are read with `default`, and `fields` with
    /// `field`.
    fn payload(
        &self,
        values: &Fields,
        default: impl Fn(Atom) -> Option<Value>,
        field: impl Fn(Atom) -> Option<Value>,
        previous: Option<&Record>,
    ) -> Result<Map> {
        let fields = &self.0.fields;
        let is_explicit = |name: Atom| {
            fields.iter().any(|(n, _)| *n == name) || values.iter().any(|(n, _)| *n == name)
        };
        let mut payload = Map::new();
        for argument in self.signal()?.arguments.iter().filter(|a| !is_explicit(a.name)) {
            if let Some(value) = default(argument.name) {
                payload.put(argument.name, value);
            }
        }
        for (name, source) in fields {
            if let Some(value) = field(*source) {
                payload.put(*name, value);
            }
        }
        for (name, value) in values {
            payload.put(
                *name,
                match value {
                    FieldValue::Value(value) => value.clone(),
                    FieldValue::Previous(field) => {
                        previous.map_or(Value::Nil, |record| record.value(*field))
                    }
                },
            );
        }
        Ok(payload)
    }

    /// Emits signals for changesets. The values come from the records, or from the changesets before
    /// the action.
    fn emit(
        &self,
        subject: &Changeset,
        items: &[(&Changeset, Option<&Record>, &Fields)],
    ) -> Result<()> {
        let payload = |(changeset, record, values): &(&Changeset, Option<&Record>, &Fields)| {
            let attribute = |name: Atom| {
                changeset.resource.attribute(name)?;
                Some(match record {
                    Some(record) => record.value(name),
                    None => changeset.get_attribute(name),
                })
            };
            self.payload(values, attribute, attribute, changeset.data_record())
        };
        let payloads = items.iter().map(payload).collect::<Result<Vec<Map>>>()?;
        emit_many(subject, self.0.signal_module, self.0.signal, payloads, ())
    }
    fn emit_batch(&self, items: &[(&Changeset, Option<&Record>)]) -> Result<()> {
        let Some((first, _)) = items.first() else {
            return Ok(());
        };
        let values: Vec<Fields> = items
            .iter()
            .map(|(changeset, _)| self.values((*changeset).into()))
            .collect::<Result<_>>()?;
        let items: Vec<_> =
            items.iter().zip(&values).map(|((c, record), values)| (*c, *record, values)).collect();
        self.emit(first, &items)
    }
    fn emit_after_transaction(self, changeset: Changeset, values: Fields) -> Changeset {
        changeset.after_transaction(move |changeset, result| {
            if let Ok(record) = &result {
                self.emit(changeset, &[(changeset, Some(record), &values)])?;
            }
            result
        })
    }

    /// Emits a signal for a generic action. Fields without a mapping come from its arguments, and
    /// `fields` from its result.
    fn emit_input(&self, input: &ActionInput, values: &Fields, result: &Value) -> Result<()> {
        let field = |name: Atom| match result {
            Value::Map(result) => result.get_atom(name).cloned(),
            result => result.get_field(name).cloned(),
        };
        let payload = self.payload(values, |name| input.fetch_argument(name), field, None)?;
        super::emit(input, self.0.signal_module, self.0.signal, payload, ())
    }
}

impl Change for EmitSignal {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.EmitSignal")
    }
    fn opts(&self) -> Keyword {
        self.options()
    }
    /// Used for single actions, and for bulk actions that do not run batch callbacks.
    fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {
        let values = match self.values((&changeset).into()) {
            Ok(values) => values,
            Err(error) => return changeset.add_error(error),
        };
        let emitter = self.clone();
        match self.0.phase {
            SignalPhase::BeforeAction => changeset.before_action(move |changeset: Changeset| {
                match emitter.emit(&changeset, &[(&changeset, None, &values)]) {
                    Ok(()) => changeset,
                    Err(error) => changeset.add_error(error),
                }
            }),
            SignalPhase::AfterAction => changeset.after_action(move |changeset, record| {
                emitter.emit(changeset, &[(changeset, Some(&record), &values)])?;
                Ok(record)
            }),
            SignalPhase::AfterTransaction => emitter.emit_after_transaction(changeset, values),
        }
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, _: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        Ok(if self.0.phase != SignalPhase::AfterAction {
            Atomic::NotAtomic(format!(
                "signals emitted in `{}` cannot be emitted from atomic actions",
                self.0.phase.as_str()
            ))
        } else if self.uses_previous() {
            Atomic::NotAtomic(
                "`previous/1` needs the record before the action, which atomic actions don't have"
                    .into(),
            )
        } else {
            Atomic::Atomic(AtomicChange::none())
        })
    }

    /// Signals that are emitted during the action are emitted together, by the batch callbacks.
    /// Signals that are emitted after the transaction use a hook per record.
    fn batch_callbacks(&self, _: &[Changeset], _: &Context) -> bool {
        self.0.phase != SignalPhase::AfterTransaction
    }
    fn has_batch_change(&self) -> bool {
        true
    }
    fn batch_change(&self, changesets: Vec<Changeset>, _context: &Context) -> Vec<Changeset> {
        if self.0.phase != SignalPhase::AfterTransaction {
            return changesets;
        }
        let add_hook = |changeset: Changeset| match self.values((&changeset).into()) {
            Ok(values) => self.clone().emit_after_transaction(changeset, values),
            Err(error) => changeset.add_error(error),
        };
        changesets.into_iter().map(add_hook).collect()
    }
    fn has_before_batch(&self) -> bool {
        self.0.phase == SignalPhase::BeforeAction
    }
    fn before_batch(
        &self,
        changesets: Vec<Changeset>,
        _context: &Context,
    ) -> Vec<BatchItem<Changeset>> {
        let items: Vec<_> = changesets.iter().map(|changeset| (changeset, None)).collect();
        let result = match self.0.phase {
            SignalPhase::BeforeAction => self.emit_batch(&items),
            _ => Ok(()),
        };
        let item = |changeset: Changeset| match &result {
            Ok(()) => BatchItem::Ok(changeset),
            Err(error) => BatchItem::Ok(changeset.add_error(error.clone())),
        };
        changesets.into_iter().map(item).collect()
    }
    fn has_after_batch(&self) -> bool {
        self.0.phase == SignalPhase::AfterAction
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        _context: &Context,
    ) -> Vec<BatchItem<Record>> {
        let items: Vec<_> = results.iter().map(|(c, record)| (c, Some(record))).collect();
        if self.0.phase == SignalPhase::AfterAction
            && let Err(error) = self.emit_batch(&items)
        {
            return vec![BatchItem::Error(error)];
        }
        results.into_iter().map(|(_, record)| BatchItem::Ok(record)).collect()
    }
}

impl Preparation for EmitSignal {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Preparation.EmitSignal")
    }
    fn opts(&self) -> Keyword {
        self.options()
    }
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::ActionInput]
    }
    fn prepare_input(&self, input: ActionInput, _context: &Context) -> ActionInput {
        let values = match self.values((&input).into()) {
            Ok(values) => values,
            Err(error) => return input.add_error(error),
        };
        let emitter = self.clone();
        match self.0.phase {
            SignalPhase::BeforeAction => {
                input.before_action(move |input: ActionInput| {
                    match emitter.emit_input(&input, &values, &Value::Nil) {
                        Ok(()) => input,
                        Err(error) => input.add_error(error),
                    }
                })
            }
            SignalPhase::AfterAction => input.after_action(move |input, result| {
                emitter.emit_input(input, &values, &result)?;
                Ok(result)
            }),
            SignalPhase::AfterTransaction => input.after_transaction(move |input, result| {
                if let Ok(result) = &result {
                    emitter.emit_input(input, &values, result)?;
                }
                result
            }),
        }
    }
}
