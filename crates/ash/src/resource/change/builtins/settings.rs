use super::super::{AtomicChange, Change};
use crate::actions::read::requests::get_internally;
use crate::data_layer::LockType;
use crate::error::to_returned_error;
use crate::load::LoadStatement;
use crate::types::Atomic;
use crate::{
    AshError, Atom, Changeset, Context, ErrorKind, Expr, Keyword, Map, Opts, Result, SubjectRef,
    Value, atom,
};
use std::any::Any;
use std::sync::Arc;

/// The atomic form of changes that only change settings of the changeset.
fn apply(changeset: Changeset) -> Result<Atomic<AtomicChange>> {
    Ok(Atomic::Atomic(AtomicChange::changeset(changeset)))
}

/// See [`super::filter`].
pub struct Filter {
    pub filter: Expr,
}
impl Change for Filter {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.Filter")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("filter", self.filter.clone())
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {
        match changeset.fill_template(&self.filter) {
            Ok(filter) => match filter.to_value() {
                Some(filter) => changeset.filter(filter),
                None => changeset.filter(filter),
            },
            Err(error) => changeset.add_error(error),
        }
    }
    fn atomic(&self, changeset: &Changeset, context: &Context) -> Result<Atomic<AtomicChange>> {
        apply(self.change(changeset.clone(), context))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

/// See [`super::load`].
pub struct Load {
    pub load: LoadStatement,
}
impl Change for Load {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.Load")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("target", self.load.names())
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {
        changeset.load(self.load.clone())
    }
    fn atomic(&self, changeset: &Changeset, context: &Context) -> Result<Atomic<AtomicChange>> {
        apply(self.change(changeset.clone(), context))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

/// See [`super::select`] and [`super::ensure_selected`].
pub struct Select {
    pub fields: Vec<Atom>,
    pub ensure: bool,
}
impl Change for Select {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.Select")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("target", self.fields.clone()).with("ensure?", self.ensure)
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {
        if self.ensure {
            changeset.ensure_names_selected(self.fields.clone())
        } else {
            changeset.select_names(self.fields.iter().copied())
        }
    }
    fn atomic(&self, changeset: &Changeset, context: &Context) -> Result<Atomic<AtomicChange>> {
        apply(self.change(changeset.clone(), context))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

/// See [`super::set_context`].
pub struct SetContext {
    pub context: Expr,
}
impl Change for SetContext {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.SetContext")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("context", self.context.clone())
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {
        match context_map(&self.context, (&changeset).into()) {
            Ok(context) => changeset.set_context(context),
            Err(error) => changeset.add_error(error),
        }
    }
    fn atomic(&self, changeset: &Changeset, context: &Context) -> Result<Atomic<AtomicChange>> {
        apply(self.change(changeset.clone(), context))
    }
    fn is_atomic(&self) -> bool {
        true
    }
}
/// The context that an option of `set_context` stands for.
pub(in crate::resource) fn context_map(context: &Expr, subject: SubjectRef<'_>) -> Result<Map> {
    match subject.fill_value(context)? {
        Value::Map(context) => Ok(Arc::unwrap_or_clone(context)),
        Value::Keyword(context) => Ok(Map::from(&*context)),
        Value::Nil => Ok(Map::new()),
        other => Err(crate::AshError::framework(format!(
            "expected the context to be a map, got: {other:?}"
        ))),
    }
}

type ContextFn = Arc<dyn Fn(&Changeset) -> Result<Map> + Send + Sync>;
/// See [`super::set_context_with`].
pub struct SetContextWith {
    pub function: ContextFn,
}
impl Change for SetContextWith {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.SetContext")
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {
        match (self.function)(&changeset) {
            Ok(context) => changeset.set_context(context),
            Err(error) => changeset.add_error(error),
        }
    }
    fn atomic(&self, changeset: &Changeset, context: &Context) -> Result<Atomic<AtomicChange>> {
        apply(self.change(changeset.clone(), context))
    }
    fn is_atomic(&self) -> bool {
        true
    }
}

/// See [`super::get_and_lock`].
pub struct GetAndLock {
    pub lock: LockType,
    pub skip_atomic: bool,
}
impl GetAndLock {
    fn lock_name(&self) -> Atom {
        match &self.lock {
            LockType::ForUpdate => atom!("for_update"),
            LockType::Custom(lock) => Atom::new(lock),
        }
    }
}
impl Change for GetAndLock {
    fn name(&self) -> Atom {
        match &self.lock {
            LockType::ForUpdate => atom!("Ash.Resource.Change.GetAndLockForUpdate"),
            LockType::Custom(_) => atom!("Ash.Resource.Change.GetAndLock"),
        }
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("lock", self.lock_name()).with("skip_atomic?", self.skip_atomic)
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        let lock = self.lock.clone();
        let mut opts = Opts::new().actor(Value::Nil).lock(lock);
        opts.tenant = context.tenant.clone();
        opts.tracer = context.tracer.clone();
        changeset.before_action(move |mut changeset| {
            let Some(record) = changeset.data_record() else {
                return changeset;
            };
            let opts = Opts { domain: changeset.domain, ..opts.clone() };
            let id = Value::from(record.primary_key());
            match get_internally(changeset.resource, id, opts) {
                Ok(Some(record)) => {
                    changeset.data = crate::changeset::ChangesetData::Record(Box::new(record));
                    changeset
                }
                Ok(None) => changeset.add_error(AshError::new(ErrorKind::NotFound)),
                Err(error) => changeset.add_error(to_returned_error(error)),
            }
        })
    }
    fn atomic(&self, _changeset: &Changeset, _context: &Context) -> Result<Atomic<AtomicChange>> {
        if self.skip_atomic {
            return Ok(Atomic::Atomic(AtomicChange::none()));
        }
        Ok(Atomic::NotAtomic(format!(
            "Cannot lock during an atomic update. If no lock is necessary in an atomic situation,
add `skip_atomic?: true`, i.e `change get_and_lock({:?}, skip_atomic?: true)`",
            self.lock_name()
        )))
    }
    fn is_atomic(&self) -> bool {
        true
    }
}
