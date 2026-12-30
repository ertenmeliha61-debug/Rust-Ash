use super::super::{AtomicChange, Change};
use crate::changeset::{AfterAction, BeforeAction};
use crate::config::{self, LogLevel};
use crate::types::Atomic;
use crate::{Atom, Changeset, Context, Keyword, Record, Result, atom};
use std::fmt;
use std::sync::Arc;

pub(super) type BeforeActionCallback =
    dyn Fn(Changeset, &Context) -> BeforeAction<Changeset> + Send + Sync;
pub(super) type AfterActionCallback =
    dyn Fn(&Changeset, Record, &Context) -> Result<AfterAction> + Send + Sync;
pub(super) type BeforeTransactionCallback =
    dyn Fn(Changeset, &Context) -> Result<Changeset> + Send + Sync;
pub(super) type AfterTransactionCallback =
    dyn Fn(&Changeset, Result<Record>, &Context) -> Result<Record> + Send + Sync;

/// The atomic form of hooks that run after the action. Where the action allows other strategies, they
/// are preferred, since the hook may need the original data.
fn atomic_hook(
    change: &impl Change,
    changeset: &Changeset,
    context: &Context,
) -> Result<Atomic<AtomicChange>> {
    if !changeset.action.as_ref().is_some_and(|action| action.require_atomic) {
        let name = change.name();
        return Ok(Atomic::NotAtomic(format!(
            "{name} is only atomic in actions with `require_atomic? true`"
        )));
    }
    let changeset = change.change(changeset.clone(), context);
    Ok(Atomic::Atomic(AtomicChange::changeset(changeset)))
}

/// See [`super::before_action`].
pub struct BeforeActionChange {
    pub callback: Arc<BeforeActionCallback>,
    pub prepend: bool,
}
impl Change for BeforeActionChange {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.BeforeAction")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("prepend?", self.prepend)
    }
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        let (callback, context) = (self.callback.clone(), context.clone());
        let hook = move |changeset| callback(changeset, &context);
        if self.prepend {
            changeset.before_action_first(hook)
        } else {
            changeset.before_action(hook)
        }
    }
}

/// See [`super::after_action`].
pub struct AfterActionChange {
    pub callback: Arc<AfterActionCallback>,
    pub prepend: bool,
}
impl Change for AfterActionChange {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.AfterAction")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("prepend?", self.prepend)
    }
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        let (callback, context) = (self.callback.clone(), context.clone());
        let hook = move |changeset: &Changeset, record| callback(changeset, record, &context);
        if self.prepend { changeset.after_action_first(hook) } else { changeset.after_action(hook) }
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, changeset: &Changeset, context: &Context) -> Result<Atomic<AtomicChange>> {
        atomic_hook(self, changeset, context)
    }
}

/// See [`super::before_transaction`].
pub struct BeforeTransactionChange {
    pub callback: Arc<BeforeTransactionCallback>,
    pub prepend: bool,
}
impl Change for BeforeTransactionChange {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.BeforeTransaction")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("prepend?", self.prepend)
    }
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        let (callback, context) = (self.callback.clone(), context.clone());
        let hook = move |changeset| callback(changeset, &context);
        if self.prepend {
            changeset.before_transaction_first(hook)
        } else {
            changeset.before_transaction(hook)
        }
    }
}

/// See [`super::after_transaction`].
pub struct AfterTransactionChange {
    pub callback: Arc<AfterTransactionCallback>,
    pub prepend: bool,
}
impl Change for AfterTransactionChange {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.AfterTransaction")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("prepend?", self.prepend)
    }
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        let (callback, context) = (self.callback.clone(), context.clone());
        let hook = move |changeset: &Changeset, result: Result<Record>| {
            callback(changeset, result, &context)
        };
        if self.prepend {
            changeset.after_transaction_first(hook)
        } else {
            changeset.after_transaction(hook)
        }
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, changeset: &Changeset, context: &Context) -> Result<Atomic<AtomicChange>> {
        atomic_hook(self, changeset, context)
    }
}

/// See [`super::debug_log`].
pub struct DebugLog {
    pub label: Option<Atom>,
}
fn log(label: Option<Atom>, what: &str, changeset: &Changeset, content: &dyn fmt::Debug) {
    config::log_with(LogLevel::Debug, || {
        let label = label.map(|label| format!("{label} - ")).unwrap_or_default();
        let action = changeset.action.as_ref().map(|a| a.name.as_str()).unwrap_or_default();
        format!("{label}{what} - {:?}.{action}: {content:?}", changeset.resource)
    });
}
impl Change for DebugLog {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.DebugLog")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("label", self.label)
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {
        let label = self.label;
        log(label, "input", &changeset, &changeset.params);
        log(label, "casted attributes", &changeset, &changeset.attributes);
        log(label, "casted arguments", &changeset, &changeset.arguments);
        changeset
            .after_transaction(move |changeset, result| {
                log(label, "final changeset", changeset, changeset);
                log(label, "action result", changeset, &result);
                result
            })
            .around_action(move |changeset, callback| {
                let original = changeset.clone();
                callback(changeset).inspect_err(|error| {
                    log(label, "action raised error", &original, error);
                })
            })
    }
    fn atomic(&self, changeset: &Changeset, _context: &Context) -> Result<Atomic<AtomicChange>> {
        log(self.label, "building atomic", changeset, changeset);
        Ok(Atomic::Atomic(AtomicChange::none()))
    }
    fn is_atomic(&self) -> bool {
        true
    }
}
