//! What puts a record into the archive, and takes it out again.

use super::{ANY_STRATEGY, READ_ARCHIVED, RESTORE, Settings, uses_archive};
use ash::prelude::*;
use ash::resource::RelationshipType;
use ash::resource::change::{AtomicChange, Change};
use ash::types::Atomic;

/// Sets the time instead of deleting.
#[derive(Clone, Copy, Debug)]
pub(super) struct PutIn;
impl PutIn {
    fn apply(self, changeset: Changeset) -> Changeset {
        let settings = Settings::of(changeset.resource);
        // Everything that one call destroys has the same time, so that it can come back together.
        let shared = changeset.context.get_atom(atom!("shared")).and_then(Value::as_map);
        let outer = shared.and_then(|shared| shared.get_atom(atom!("archived_at"))).cloned();
        let time = outer.unwrap_or_else(Value::now);
        changeset
            .set_context(map! { shared: map! { archived_at: time.clone() } })
            .force_change_attribute(settings.attribute, time)
            .filter(settings.is_living())
    }
}
/// Removes the time.
#[derive(Clone, Copy, Debug)]
pub(super) struct TakeOut;
impl TakeOut {
    fn apply(self, changeset: Changeset) -> Changeset {
        let settings = Settings::of(changeset.resource);
        changeset
            .force_change_attribute(settings.attribute, Value::Nil)
            .filter(settings.is_archived())
    }
}

macro_rules! atomic_change {
    ($change:ty, $name:literal) => {
        impl Change for $change {
            fn name(&self) -> Atom {
                atom!($name)
            }
            fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
                self.apply(changeset)
            }
            fn is_atomic(&self) -> bool {
                true
            }
            fn atomic(&self, changeset: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
                let changeset = self.apply(changeset.clone());
                Ok(Atomic::Atomic(AtomicChange::changeset(changeset)))
            }
        }
    };
}
atomic_change!(PutIn, "Ash.Data.Archive.PutIn");
atomic_change!(TakeOut, "Ash.Data.Archive.TakeOut");

/// Restores what was archived together with the record.
#[derive(Clone, Copy, Debug)]
pub(super) struct RestoreRelated;
impl Change for RestoreRelated {
    fn name(&self) -> Atom {
        atom!("Ash.Data.Archive.RestoreRelated")
    }
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        let resource = changeset.resource;
        let settings = Settings::of(resource);
        let archived_at = changeset.get_data(settings.attribute);
        let context = context.clone();
        changeset.after_action(move |_, record: Record| {
            for name in &settings.cascade {
                restore_related(&record, *name, &archived_at, &context)?;
            }
            Ok(record)
        })
    }
}
fn restore_related(
    record: &Record,
    name: Atom,
    archived_at: &Value,
    context: &Context,
) -> Result<()> {
    let Some(relationship) = record.resource.relationship(name) else { return Ok(()) };
    let related = relationship.destination();
    if !uses_archive(related) || related.action(RESTORE).is_none() {
        return Ok(());
    }
    let is_direct =
        matches!(relationship.type_, RelationshipType::HasMany | RelationshipType::HasOne)
            && relationship.manual.is_none()
            && relationship.through_path.is_none()
            && !relationship.no_attributes;
    if !is_direct {
        return Ok(());
    }
    let mut opts = context.to_opts();
    let of_record = Expr::field(relationship.destination_attribute())
        .eq(record.value(relationship.source_attribute()));
    let same_time = Expr::field(Settings::of(related).attribute).eq(archived_at.clone());
    let query = Query::new(related)
        .for_read(READ_ARCHIVED, map! {}, opts.clone())
        .filter(of_record.and(same_time));
    opts.return_errors = Some(true);
    opts.strategy = Some(ANY_STRATEGY.to_vec());
    ash::bulk_update(query, RESTORE, map! {}, opts).into_result().map(|_| ())
}
