use super::super::{AtomicChange, BatchItem, Change};
use crate::actions::read::relationships::{filter_by_parents, has_parent_expr, related_query};
use crate::changeset::{AfterAction, BeforeAction};
use crate::gettext::error_message;
use crate::load::{LoadItem, LoadStatement};
use crate::notifier::Notification;
use crate::resource::options::Options;
use crate::resource::{Accept, Action, ActionType, BulkStrategy, Relationship, RelationshipType};
use crate::types::Atomic;
use crate::{
    AshError, Atom, BulkResult, Changeset, Context, Domain, ErrorKind, Expr, Keyword, Map, Opts,
    Query, Record, Resource, Result, Value, atom,
};
use std::any::Any;
use std::sync::Arc;

/// See [`super::cascade_destroy`].
#[derive(Clone)]
pub struct CascadeDestroy {
    pub relationship: Atom,
    pub action: Option<Atom>,
    pub read_action: Option<Atom>,
    pub return_notifications: bool,
    pub after_action: bool,
}
/// See [`super::cascade_update`].
#[derive(Clone)]
pub struct CascadeUpdate {
    pub relationship: Atom,
    pub action: Option<Atom>,
    pub copy_inputs: Vec<Atom>,
    pub read_action: Option<Atom>,
    pub return_notifications: bool,
}

/// What both kinds of cascades work with, looked up in the resource.
struct Target {
    relationship: &'static Arc<Relationship>,
    action: &'static Arc<Action>,
    read_action: Option<Atom>,
    domain: Option<Domain>,
    /// The key of the context that marks actions run by a cascade.
    marker: &'static str,
}
impl Target {
    fn new(
        resource: Resource,
        relationship: Atom,
        action: Option<Atom>,
        read_action: Option<Atom>,
        type_: ActionType,
        marker: &'static str,
    ) -> Result<Self> {
        let Some(relationship) = resource.relationship(relationship) else {
            return Err(AshError::new(ErrorKind::InvalidRelationship)
                .with("relationship", relationship)
                .message(error_message("Relationship doesn't exist.")));
        };
        let destination = relationship.destination();
        let action = match action {
            None => destination.require_primary_action(type_)?,
            Some(name) => destination.action_of_type(name, type_).ok_or_else(|| {
                AshError::new(ErrorKind::NoSuchAction)
                    .resource(destination)
                    .with("action", name)
                    .with("type", type_.as_atom())
            })?,
        };
        Ok(Target {
            relationship,
            action,
            read_action: read_action.or(relationship.read_action).or(action.atomic_upgrade_with),
            domain: relationship.domain.map(|d| d.get()).or_else(|| destination.domain()),
            marker,
        })
    }
    /// The options for reading and changing the related records.
    fn opts(&self, context: &Context, return_notifications: bool) -> Opts {
        let mut opts = context.to_opts();
        opts.domain = self.domain.or(context.domain);
        opts.return_errors = Some(true);
        opts.strategy =
            Some(vec![BulkStrategy::Stream, BulkStrategy::Atomic, BulkStrategy::AtomicBatches]);
        opts.return_notifications = Some(return_notifications);
        let context = opts.context.take().unwrap_or_default();
        opts.context = Some(context.merge(self.context()));
        opts.accessing_from = Some((self.relationship.source(), self.relationship.name));
        opts
    }
    fn context(&self) -> Map {
        self.relationship.context.clone().with(self.marker, true)
    }
    /// The records related to the given ones, as a query. That is not always possible.
    fn query(&self, records: &[Record], opts: &Opts) -> Result<Query> {
        let relationship = self.relationship;
        if relationship.type_ == RelationshipType::ManyToMany {
            return Err(AshError::framework("many to many relationships need a join"));
        }
        let destination = relationship.destination();
        let read_action = match self.read_action {
            Some(name) => name,
            None => destination.require_primary_action(ActionType::Read)?.name,
        };
        let arguments = relationship.read_action_arguments.clone();
        let mut query = Query::new(destination);
        query.private.accessing_from = opts.accessing_from;
        let query = query.for_read(read_action, arguments, opts.clone());
        let source = Query::new(relationship.source());
        let (_, query) = related_query(relationship.name, Some(records), Some(query), &source)?;
        if let Some(error) = query.to_error() {
            return Err(error);
        }
        if has_parent_expr(relationship) {
            return filter_by_parents(query, relationship, records);
        }
        if relationship.no_attributes {
            return Ok(query);
        }
        let source_attribute = relationship.source_attribute();
        let values: Vec<Value> =
            records.iter().map(|record| record.value(source_attribute)).collect();
        let related = Expr::field(relationship.destination_attribute()).is_in(Value::list(values));
        Ok(query.filter(related))
    }
    /// Loads the related records, where a query is not possible.
    fn load(&self, records: &[Record], context: &Context) -> Result<Vec<Record>> {
        let relationship = self.relationship;
        let mut query = Query::new(relationship.destination());
        query.private.accessing_from = Some((relationship.source(), relationship.name));
        if let Some(read_action) = self.read_action {
            let arguments = relationship.read_action_arguments.clone();
            let opts = Opts { domain: self.domain.or(context.domain), ..context.to_opts() };
            query = query.for_read(read_action, arguments, opts);
        }
        let query = query.set_context(Map::new().with(self.marker, true));
        let load = LoadStatement(vec![LoadItem::from((relationship.name, query))]);
        let opts = Opts { domain: context.domain, ..context.to_opts() };
        let records = crate::load(records.to_vec(), load, opts)?;
        Ok(records.iter().flat_map(|record| record.related_list(relationship.name)).collect())
    }
}

/// The error of a bulk action, or its notifications.
fn notifications_of(result: BulkResult) -> Result<Vec<Notification>> {
    Ok(result.into_result()?.notifications.unwrap_or_default())
}
/// Changes that run on a later changeset use its context.
fn current(context: &Context, changeset: &Changeset) -> Context {
    Context { source_context: changeset.context.clone(), ..context.clone() }
}
fn items<T>(items: Vec<T>, notifications: Vec<Notification>) -> Vec<BatchItem<T>> {
    let items = items.into_iter().map(BatchItem::Ok);
    items.chain(notifications.into_iter().map(BatchItem::Notification)).collect()
}
fn failed(count: usize, error: AshError) -> Vec<BatchItem<Record>> {
    (0..count).map(|_| BatchItem::Error(error.clone())).collect()
}

impl CascadeDestroy {
    pub(super) fn from_options(relationship: Atom, opts: Keyword) -> Result<Self> {
        let known = ["action", "read_action", "return_notifications?", "after_action?"];
        let opts = Options::new(opts, &known)?;
        Ok(CascadeDestroy {
            relationship,
            action: opts.atom("action")?,
            read_action: opts.atom("read_action")?,
            return_notifications: opts.bool("return_notifications?", false)?,
            after_action: opts.bool("after_action?", true)?,
        })
    }
    fn target(&self, resource: Resource) -> Result<Target> {
        let (relationship, action, read_action) =
            (self.relationship, self.action, self.read_action);
        let type_ = ActionType::Destroy;
        Target::new(resource, relationship, action, read_action, type_, "cascade_destroy")
    }
    /// Related records that refer to this one can be destroyed first.
    fn runs_before(&self, target: &Target) -> bool {
        !self.after_action && target.relationship.type_ != RelationshipType::BelongsTo
    }
    fn destroy(
        &self,
        target: &Target,
        records: &[Record],
        changeset: &Changeset,
        context: &Context,
    ) -> Result<Vec<Notification>> {
        if records.is_empty() {
            return Ok(vec![]);
        }
        let opts = target.opts(context, self.return_notifications);
        let destination = target.relationship.destination();
        let mut destroy_opts = opts.clone();
        if let Some(as_of) = changeset.as_of.clone().filter(|_| destination.is_temporal()) {
            // The changeset may apply to a period, while the shared context only has an instant.
            destroy_opts.as_of = Some(as_of);
            destroy_opts.context = opts.context.clone().map(without_shared_as_of);
        }
        let result = match target.query(records, &opts) {
            Ok(query) => crate::bulk_destroy(query, target.action.name, Map::new(), destroy_opts),
            Err(error) => {
                let destroyed = changeset.phase == crate::changeset::Phase::AfterAction
                    && changeset.action_type == ActionType::Destroy;
                if destroyed {
                    // It is too late to load what was related.
                    return Err(AshError::from(format!(
                        "Unable to cascade destroy for {} relationship in after_action: {}",
                        self.relationship,
                        error.message_text()
                    )));
                }
                let related = target.load(records, context)?;
                crate::bulk_destroy(related, target.action.name, Map::new(), destroy_opts)
            }
        };
        notifications_of(result)
    }
}
fn without_shared_as_of(mut context: Map) -> Map {
    if let Some(Value::Map(shared)) = context.remove(&Value::atom("shared")) {
        let mut shared = Arc::unwrap_or_clone(shared);
        shared.remove_name("as_of");
        context.put("shared", shared);
    }
    context
}
impl Change for CascadeDestroy {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.CascadeDestroy")
    }
    fn opts(&self) -> Keyword {
        Keyword::new()
            .with("relationship", self.relationship)
            .with("action", self.action)
            .with("read_action", self.read_action)
            .with("return_notifications?", self.return_notifications)
            .with("after_action?", self.after_action)
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        let target = match self.target(changeset.resource) {
            Ok(target) => target,
            Err(error) => return changeset.add_error(error),
        };
        let runs_before = self.runs_before(&target);
        let (this, context) = (self.clone(), context.clone());
        if runs_before {
            return changeset.before_action(move |changeset| {
                let context = current(&context, &changeset);
                let records: Vec<Record> = changeset.data_record().cloned().into_iter().collect();
                match this.destroy(&target, &records, &changeset, &context) {
                    Ok(notifications) => BeforeAction { subject: changeset, notifications },
                    Err(error) => changeset.add_error(error).into(),
                }
            });
        }
        changeset.after_action(move |changeset, record| {
            let context = current(&context, changeset);
            let records = std::slice::from_ref(&record);
            let notifications = this.destroy(&target, records, changeset, &context)?;
            Ok(AfterAction { value: record, notifications })
        })
    }
    fn atomic(&self, changeset: &Changeset, _context: &Context) -> Result<Atomic<AtomicChange>> {
        let target = self.target(changeset.resource)?;
        Ok(if self.runs_before(&target) {
            Atomic::NotAtomic("Need to destroy relationships in a before batch".into())
        } else {
            Atomic::Atomic(AtomicChange::none())
        })
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn before_batch(
        &self,
        changesets: Vec<Changeset>,
        context: &Context,
    ) -> Vec<BatchItem<Changeset>> {
        let Some(first) = changesets.first() else { return vec![] };
        let target = match self.target(first.resource) {
            Ok(target) => target,
            Err(error) => return vec![BatchItem::Error(error)],
        };
        if !self.runs_before(&target) {
            return items(changesets, vec![]);
        }
        let records: Vec<Record> =
            changesets.iter().filter_map(|c| c.data_record().cloned()).collect();
        match self.destroy(&target, &records, first, context) {
            Ok(notifications) => items(changesets, notifications),
            Err(error) => {
                let changesets = changesets.into_iter().map(|c| c.add_error(error.clone()));
                items(changesets.collect(), vec![])
            }
        }
    }
    fn has_before_batch(&self) -> bool {
        true
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        context: &Context,
    ) -> Vec<BatchItem<Record>> {
        let Some((first, _)) = results.first() else { return vec![] };
        let first = first.clone();
        let records: Vec<Record> = results.into_iter().map(|(_, record)| record).collect();
        let target = match self.target(first.resource) {
            Ok(target) => target,
            Err(error) => return vec![BatchItem::Error(error)],
        };
        if self.runs_before(&target) {
            return items(records, vec![]);
        }
        match self.destroy(&target, &records, &first, context) {
            Ok(notifications) => items(records, notifications),
            Err(error) => failed(records.len(), error),
        }
    }
    fn has_after_batch(&self) -> bool {
        true
    }
    fn batch_callbacks(&self, changesets: &[Changeset], _context: &Context) -> bool {
        !changesets.is_empty()
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

impl CascadeUpdate {
    pub(super) fn from_options(relationship: Atom, opts: Keyword) -> Result<Self> {
        let known = ["action", "copy_inputs", "read_action", "return_notifications?"];
        let opts = Options::new(opts, &known)?;
        Ok(CascadeUpdate {
            relationship,
            action: opts.atom("action")?,
            copy_inputs: opts.atoms("copy_inputs")?,
            read_action: opts.atom("read_action")?,
            return_notifications: opts.bool("return_notifications?", false)?,
        })
    }
    fn target(&self, resource: Resource) -> Result<Target> {
        let (relationship, action, read_action) =
            (self.relationship, self.action, self.read_action);
        let type_ = ActionType::Update;
        Target::new(resource, relationship, action, read_action, type_, "cascade_update")
    }
    fn update(
        &self,
        target: &Target,
        records: &[Record],
        changeset: &Changeset,
        context: &Context,
    ) -> Result<Vec<Notification>> {
        if records.is_empty() {
            return Ok(vec![]);
        }
        let copied = |name: &Atom| {
            changeset.params.get_name(*name).map(|value| (Value::Atom(*name), value.clone()))
        };
        let inputs: Map = self.copy_inputs.iter().filter_map(copied).collect();
        let mut opts = target.opts(context, self.return_notifications);
        opts.skip_unknown_inputs = Some(Accept::All);
        let result = match target.query(records, &opts) {
            Ok(query) => crate::bulk_update(query, target.action.name, inputs, opts),
            Err(_) => {
                let related = target.load(records, context)?;
                crate::bulk_update(related, target.action.name, inputs, opts)
            }
        };
        notifications_of(result)
    }
}
impl Change for CascadeUpdate {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Change.CascadeUpdate")
    }
    fn opts(&self) -> Keyword {
        Keyword::new()
            .with("relationship", self.relationship)
            .with("action", self.action)
            .with("copy_inputs", self.copy_inputs.clone())
            .with("read_action", self.read_action)
            .with("return_notifications?", self.return_notifications)
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        let target = match self.target(changeset.resource) {
            Ok(target) => target,
            Err(error) => return changeset.add_error(error),
        };
        let (this, context) = (self.clone(), context.clone());
        changeset.after_action(move |changeset, record| {
            let records = std::slice::from_ref(&record);
            let notifications = this.update(&target, records, changeset, &context)?;
            Ok(AfterAction { value: record, notifications })
        })
    }
    fn atomic(&self, _changeset: &Changeset, _context: &Context) -> Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::none()))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        context: &Context,
    ) -> Vec<BatchItem<Record>> {
        let Some((first, _)) = results.first() else { return vec![] };
        let first = first.clone();
        let records: Vec<Record> = results.into_iter().map(|(_, record)| record).collect();
        let target = match self.target(first.resource) {
            Ok(target) => target,
            Err(error) => return vec![BatchItem::Error(error)],
        };
        match self.update(&target, &records, &first, context) {
            Ok(notifications) => items(records, notifications),
            Err(error) => failed(records.len(), error),
        }
    }
    fn has_after_batch(&self) -> bool {
        true
    }
    fn batch_callbacks(&self, changesets: &[Changeset], _context: &Context) -> bool {
        !changesets.is_empty()
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}
