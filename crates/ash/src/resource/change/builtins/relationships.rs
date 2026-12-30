use super::super::{AtomicChange, Change};
use crate::changeset::{ManageOpts, ManageType};
use crate::gettext::error_message;
use crate::resource::options::Options;
use crate::resource::{Relationship, RelationshipType};
use crate::types::Atomic;
use crate::{
    AshError, Atom, Changeset, Context, ErrorKind, Expr, Keyword, Resource, Result, Value, atom,
};
use std::any::Any;
use std::sync::Arc;

/// See [`super::manage_relationship`].
pub struct ManageRelationship {
    pub argument: Atom,
    pub relationship: Atom,
    pub opts: ManageOpts,
    /// The options as they were given, for introspection.
    pub given: Keyword,
}
impl ManageRelationship {
    pub(super) fn from_options(argument: Atom, relationship: Atom, given: Keyword) -> Result<Self> {
        let mut opts = ManageOpts::from_keyword(&given)?;
        // Errors are reported for the argument.
        opts.meta.put("id", argument);
        Ok(ManageRelationship { argument, relationship, opts, given })
    }
}
/// `manage_relationship` with options that are not valid.
pub(super) struct InvalidManageRelationship {
    pub argument: Atom,
    pub relationship: Atom,
    pub opts: Keyword,
    pub error: AshError,
}
impl Change for InvalidManageRelationship {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.ManageRelationship")
    }
    fn opts(&self) -> Keyword {
        Keyword::new()
            .with("argument", self.argument)
            .with("relationship", self.relationship)
            .with("opts", self.opts.clone())
    }
    fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {
        changeset.add_error(self.error.clone())
    }
}
impl Change for ManageRelationship {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.ManageRelationship")
    }
    fn opts(&self) -> Keyword {
        Keyword::new()
            .with("argument", self.argument)
            .with("relationship", self.relationship)
            .with("opts", self.given.clone())
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {
        let Some(input) = changeset.fetch_argument(self.argument) else {
            return changeset;
        };
        let destination =
            changeset.resource.relationship(self.relationship).map(|r| r.destination());
        let input = without_embedded_records(input, destination);
        changeset.manage_relationship(self.relationship, input, self.opts.clone())
    }
    fn atomic(&self, changeset: &Changeset, context: &Context) -> Result<Atomic<AtomicChange>> {
        if self.opts.ignore {
            let changeset = self.change(changeset.clone(), context);
            return Ok(Atomic::Atomic(AtomicChange::changeset(changeset)));
        }
        Ok(Atomic::NotAtomic(
            "manage_relationship changes require the non-atomic path to execute relationship \
             management"
                .into(),
        ))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}
/// Embedded records are only a way to describe the input, so they become maps.
fn without_embedded_records(input: Value, destination: Option<Resource>) -> Value {
    match input {
        Value::List(items) => {
            let items = Arc::unwrap_or_clone(items).into_iter();
            Value::list(items.map(|item| without_embedded_records(item, destination)))
        }
        Value::Record(record)
            if record.resource.is_embedded() && Some(record.resource) != destination =>
        {
            let attributes = record.resource.attributes().iter();
            Value::map(attributes.map(|a| (Value::Atom(a.name), record.value(a.name))).collect())
        }
        other => other,
    }
}

/// See [`super::relate_actor`].
pub struct RelateActor {
    pub relationship: Atom,
    pub allow_nil: bool,
    pub field: Option<Atom>,
}
impl RelateActor {
    pub(super) fn from_options(relationship: Atom, opts: Keyword) -> Result<Self> {
        let opts = Options::new(opts, &["allow_nil?", "field"])?;
        Ok(RelateActor {
            relationship,
            allow_nil: opts.bool("allow_nil?", false)?,
            field: opts.atom("field")?,
        })
    }
    fn relationship(&self, resource: Resource) -> Result<&'static Arc<Relationship>> {
        let Some(relationship) = resource.relationship(self.relationship) else {
            return Err(AshError::new(ErrorKind::NoSuchRelationship)
                .resource(resource)
                .with("relationship", self.relationship));
        };
        if matches!(relationship.type_, RelationshipType::BelongsTo | RelationshipType::HasOne) {
            return Ok(relationship);
        }
        Err(AshError::framework(format!(
            "Cannot use `relate_actor` change with relationship of type :{}.

It can only be used with a `:belongs_to` or `:has_one` relationship. If you would like to
add the actor to a list, or something else along those lines, use a custom change
along with `Changeset::manage_relationship`.",
            relationship.type_.as_str()
        )))
    }
    fn actor(&self, context: &Context) -> Value {
        match (context.actor(), self.field) {
            (actor, Some(field)) if !actor.is_nil() => actor.field(field),
            (actor, _) => actor,
        }
    }
}
/// The value for the foreign key: a field of the actor, or the value itself when a field of the
/// actor was selected.
fn foreign_key(actor: &Value, relationship: &Relationship) -> Value {
    match actor {
        Value::Record(_) | Value::Map(_) | Value::Struct(_) => {
            actor.field(relationship.destination_attribute())
        }
        value => value.clone(),
    }
}
impl Change for RelateActor {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.RelateActor")
    }
    fn opts(&self) -> Keyword {
        Keyword::new()
            .with("relationship", self.relationship)
            .with("allow_nil?", self.allow_nil)
            .with("field", self.field)
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        let relationship = match self.relationship(changeset.resource) {
            Ok(relationship) => relationship,
            Err(error) => return changeset.add_error(error),
        };
        let actor = self.actor(context);
        if actor.is_nil() {
            if self.allow_nil {
                return changeset;
            }
            return changeset.add_error(
                AshError::new(ErrorKind::InvalidRelationship)
                    .with("relationship", relationship.name)
                    .message(error_message(
                        "could not relate to actor, as no actor was found (and :allow_nil? is \
                         false)",
                    )),
            );
        }
        if relationship.type_ == RelationshipType::BelongsTo {
            let name = relationship.name;
            return changeset
                .force_change_attribute(
                    relationship.source_attribute(),
                    foreign_key(&actor, relationship),
                )
                .after_action(move |_changeset, record| Ok(record.with(name, actor.clone())));
        }
        let opts =
            ManageOpts { authorize: false, ..ManageOpts::of_type(ManageType::AppendAndRemove) };
        changeset.manage_relationship(relationship.name, actor, opts)
    }
    fn atomic(&self, changeset: &Changeset, context: &Context) -> Result<Atomic<AtomicChange>> {
        let relationship = self.relationship(changeset.resource)?;
        let actor = self.actor(context);
        if actor.is_nil() {
            if self.allow_nil {
                return Ok(Atomic::Atomic(AtomicChange::none()));
            }
            return Err(
                "Could not relate to actor, as no actor was found (and :allow_nil? is false)."
                    .into(),
            );
        }
        if relationship.type_ != RelationshipType::BelongsTo {
            return Ok(Atomic::NotAtomic(
                "Can only use `relate_actor` atomically with a belongs_to relationship.".into(),
            ));
        }
        let value = Expr::value(foreign_key(&actor, relationship));
        Ok(Atomic::Atomic(AtomicChange::set(relationship.source_attribute(), value)))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}
