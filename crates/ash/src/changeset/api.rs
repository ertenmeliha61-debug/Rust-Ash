//! `Ash.Changeset.*`

use super::*;
use crate::config::{self, LogLevel};
use crate::data_layer::{self, Feature};
use crate::expr::template;
use crate::filter::{FilterInput, HydrateContext, hydrate_refs};
use crate::query::FieldKind;
use crate::{ErrorKind, Query, ResourceModule};

/// What a changeset is started from: a resource for creates, a record for updates and destroys.
#[derive(Clone, Debug)]
pub enum Initial {
    Resource(Resource),
    Record(Box<Record>),
    Changeset(Box<Changeset>),
}
impl From<Resource> for Initial {
    fn from(value: Resource) -> Self {
        Initial::Resource(value)
    }
}
impl From<crate::ResourceRef> for Initial {
    fn from(value: crate::ResourceRef) -> Self {
        Initial::Resource(value.get())
    }
}
impl From<Record> for Initial {
    fn from(value: Record) -> Self {
        Initial::Record(Box::new(value))
    }
}
impl From<&Record> for Initial {
    fn from(value: &Record) -> Self {
        Initial::Record(Box::new(value.clone()))
    }
}
impl From<Changeset> for Initial {
    fn from(value: Changeset) -> Self {
        Initial::Changeset(Box::new(value))
    }
}
impl<T: ResourceModule> From<T> for Initial {
    fn from(_: T) -> Self {
        Initial::Resource(T::resource())
    }
}

impl Changeset {
    // Data
    /// The record that is updated or destroyed, if it is known.
    pub fn data_record(&self) -> Option<&Record> {
        match &self.data {
            ChangesetData::Record(record) => Some(record),
            ChangesetData::NotAvailable => None,
        }
    }
    /// The new value of an attribute, or the original one. Panics when that is needed, but not
    /// available, see [`Changeset::get_data`].
    #[track_caller]
    pub fn get_attribute(&self, attribute: impl Into<Atom>) -> Value {
        let attribute = attribute.into();
        self.fetch_change(attribute).unwrap_or_else(|| self.get_data(attribute))
    }
    /// The new value of an attribute, or its value in the data. `None` when there is no such value.
    pub fn fetch_attribute(&self, attribute: impl Into<Atom>) -> Option<Value> {
        let attribute = attribute.into();
        self.attributes.get(&attribute).cloned().or_else(|| self.fetch_data(attribute))
    }
    /// The new value of an attribute, if it changes.
    pub fn fetch_change(&self, attribute: impl Into<Atom>) -> Option<Value> {
        self.attributes.get(&attribute.into()).cloned()
    }
    /// The original value of an attribute.
    ///
    /// Panics in atomic updates and destroys, which do not know the original data. Use an expression
    /// there, or [`Changeset::fetch_data`].
    #[track_caller]
    pub fn get_data(&self, attribute: impl Into<Atom>) -> Value {
        assert!(
            self.data != ChangesetData::NotAvailable,
            "Original data is not available for this changeset.\n\nYou are likely running an atomic \
             update, meaning that the original data is not available.\nSee the atomics guide for more."
        );
        self.fetch_data(attribute).unwrap_or(Value::Nil)
    }
    /// The original value of an attribute. `None` when it is not known.
    pub fn fetch_data(&self, attribute: impl Into<Atom>) -> Option<Value> {
        self.data_record().and_then(|r| r.get(attribute).cloned())
    }
    /// The value of an argument. `None` when it was not given and has no default.
    pub fn fetch_argument(&self, argument: impl Into<Atom>) -> Option<Value> {
        self.arguments.get(&argument.into()).cloned()
    }
    /// The value of an argument, or `nil`.
    pub fn get_argument(&self, argument: impl Into<Atom>) -> Value {
        self.fetch_argument(argument).unwrap_or(Value::Nil)
    }
    /// The argument if there is one with this name, else the attribute.
    pub fn get_argument_or_attribute(&self, name: impl Into<Atom>) -> Value {
        let name = name.into();
        self.fetch_argument(name).unwrap_or_else(|| self.get_attribute(name))
    }
    /// The value of an argument, or else the new or original value of an attribute.
    pub fn fetch_argument_or_attribute(&self, name: impl Into<Atom>) -> Option<Value> {
        let name = name.into();
        self.fetch_argument(name).or_else(|| self.fetch_attribute(name))
    }
    /// The argument if there is one with this name, else the new value of the attribute.
    pub fn fetch_argument_or_change(&self, name: impl Into<Atom>) -> Option<Value> {
        let name = name.into();
        self.fetch_argument(name).or_else(|| self.fetch_change(name))
    }
    /// Whether an argument or attribute has a value (`present?/2`). The attribute of a `belongs_to`
    /// relationship, and the relationship itself, also count when related records are managed.
    pub fn is_present(&self, name: impl Into<Atom>) -> bool {
        let name = name.into();
        let given = self.fetch_argument(name).is_some_and(|value| has_value(&value));
        given || self.is_attribute_present(name)
    }
    /// [`Changeset::is_present`] without looking at arguments (`attribute_present?/2`).
    pub fn is_attribute_present(&self, name: impl Into<Atom>) -> bool {
        let name = name.into();
        has_value(&self.get_attribute(name))
            || self.attribute_is_managed(name, true)
            || self.relationship_is_managed(name)
    }
    /// Whether any attribute is changed.
    pub fn changing_attributes(&self) -> bool {
        !self.attributes.is_empty() || !self.atomics.is_empty() || !self.create_atomics.is_empty()
    }
    /// Whether an attribute is changed, also when that happens atomically.
    pub fn changing_attribute(&self, attribute: impl Into<Atom>) -> bool {
        let attribute = attribute.into();
        self.attributes.contains_key(&attribute)
            || self.atomics.iter().any(|(a, _)| *a == attribute)
            || self.create_atomics.iter().any(|(a, _)| *a == attribute)
    }
    /// Whether a relationship is changed: managed, or its source attribute is.
    pub fn changing_relationship(&self, relationship: impl Into<Atom>) -> bool {
        self.relationships.contains_key(&relationship.into())
    }

    // Settings
    /// The relationship that the record is changed through, when it is managed by a change to a
    /// related record: its source and its name.
    pub fn accessing_from(&self) -> Option<(Resource, Atom)> {
        self.private.accessing_from
    }
    /// Whether the record is changed because it is being unrelated from the source of
    /// [`Changeset::accessing_from`].
    pub fn is_unrelating(&self) -> bool {
        self.private.unrelating
    }
    /// The position of the changeset in a bulk action.
    pub fn bulk_index(&self) -> Option<usize> {
        let private = &self.private;
        let position = private.bulk_create.or(private.bulk_update).or(private.bulk_destroy);
        position.map(|position| position.index)
    }
    /// Merges into the context. What is under `shared` is passed on to nested actions, and is also
    /// available at the top level.
    pub fn set_context(mut self, context: impl Into<Map>) -> Self {
        let context = context.into();
        if self.phase == Phase::Pending {
            let changes = std::mem::take(&mut self.context_changes);
            self.context_changes = changes.deep_merge(context.clone());
        }
        let as_of = crate::context::merge_context(&mut self.context, &mut self.private, context);
        // The private one is that of the write itself, which may be a range.
        if let Some(as_of) = self.private.as_of.clone().or(as_of) {
            self.as_of = Some(as_of);
        }
        self
    }
    /// Sets one key of the context.
    pub fn put_context(self, key: impl Into<Atom>, value: impl Into<Value>) -> Self {
        self.set_context(Map::new().with(key, value))
    }
    /// Sets the tenant that the record belongs to.
    pub fn set_tenant(mut self, tenant: impl Into<Value>) -> Self {
        self.tenant = tenant.into().into_option();
        self.to_tenant = self.tenant.as_ref().map(|t| crate::tenant::to_tenant(t, self.resource));
        self
    }
    /// The instant, or for updates and destroys of temporal resources the period, that the change
    /// applies to.
    pub fn as_of(mut self, as_of: impl Into<AsOf>) -> Self {
        let Some(as_of) = as_of.into().into_option() else { return self };
        match crate::temporal::check_write_as_of(self.resource, as_of) {
            Ok(as_of) => {
                // What is read along with the write only sees the instant.
                let shared = Map::new().with("as_of", as_of.write_instant());
                self.private.as_of = Some(as_of.clone());
                self.as_of = Some(as_of);
                self.set_context(Map::new().with("shared", shared))
            }
            Err(error) => self.add_error(error),
        }
    }
    /// How long the action may take, in milliseconds.
    pub fn timeout(mut self, timeout: Option<u64>) -> Self {
        self.timeout = timeout;
        self
    }
    /// Requires the record to match when it is updated or destroyed. Otherwise the action fails with
    /// a `StaleRecord` error.
    pub fn filter(self, filter: impl Into<FilterInput>) -> Self {
        let filter = filter.into();
        if is_empty_filter(&filter) {
            return self;
        }
        if !data_layer::can(self.resource, Feature::ChangesetFilter) {
            config::log_with(LogLevel::Warn, || {
                let data_layer = self.resource.data_layer().name();
                format!("changeset.filter is not supported by the {data_layer} data layer")
            });
            return self;
        }
        let expression = match Filter::parse(self.resource, filter) {
            Ok(Filter { expression: Some(expression), .. }) => expression,
            Ok(_) => return self,
            Err(error) => return self.add_error(error),
        };
        let no_actor = self.private.actor.as_ref().is_none_or(Value::is_nil);
        if no_actor && template::references_actor(&expression) {
            let error = AshError::new(ErrorKind::ActionRequiresActor).resource(self.resource);
            return self.add_error(error);
        }
        let added = self
            .fill_template(&expression)
            .and_then(|expr| hydrate_refs(&expr, &HydrateContext::new(self.resource)))
            .map(|expression| Filter { resource: self.resource, expression: Some(expression) });
        match added {
            Ok(added) => self.add_filter(added),
            Err(error) => self.add_error(error),
        }
    }
    fn add_filter(mut self, added: Filter) -> Self {
        let combine = |filter: &Option<Filter>| match filter {
            Some(filter) => filter.and(added.clone()),
            None => Ok(added.clone()),
        };
        match combine(&self.filter) {
            Ok(filter) => self.filter = Some(filter),
            Err(error) => return self.add_error(error),
        }
        if self.phase == Phase::Pending {
            match combine(&self.added_filter) {
                Ok(filter) => self.added_filter = Some(filter),
                Err(error) => return self.add_error(error),
            }
        }
        self
    }
    /// Selects more attributes to be returned. Everything that is selected by default is returned
    /// when nothing is selected.
    pub fn select(self, fields: &[&str]) -> Self {
        self.select_names(fields.iter().map(|field| Atom::new(field)))
    }
    pub(crate) fn select_names(mut self, fields: impl IntoIterator<Item = Atom>) -> Self {
        let selected = self.select.take().unwrap_or_default();
        self.select = Some(unique(fields.into_iter().chain(selected)));
        self
    }
    /// Selects exactly these attributes.
    pub fn replace_select(mut self, fields: &[&str]) -> Self {
        self.select = Some(unique(fields.iter().map(|field| Atom::new(field))));
        self
    }
    /// Selects attributes in addition to the ones that are returned anyway.
    pub fn ensure_selected(self, fields: &[&str]) -> Self {
        self.ensure_names_selected(fields.iter().map(|field| Atom::new(field)).collect())
    }
    pub(crate) fn ensure_names_selected(self, mut fields: Vec<Atom>) -> Self {
        if self.select.is_none() {
            let mut default = self.resource.selected_by_default_attribute_names();
            default.append(&mut fields);
            fields = default;
        }
        self.select_names(fields)
    }
    /// Does not return these attributes.
    pub fn deselect(mut self, fields: &[&str]) -> Self {
        let mut select = self
            .select
            .take()
            .unwrap_or_else(|| self.resource.selected_by_default_attribute_names());
        select.retain(|name| !fields.contains(&name.as_str()));
        self.select = Some(select);
        self
    }
    /// Whether a field will be returned: a selected attribute, or something that is loaded.
    pub fn selecting(&self, field: impl Into<Atom>) -> bool {
        let field = field.into();
        match (self.resource.attribute(field), &self.select) {
            (Some(_), None) => true,
            (Some(attribute), Some(select)) => attribute.primary_key || select.contains(&field),
            (None, _) => self.loading(&[field.as_str()]),
        }
    }
    /// Decides which attributes the data layer has to return, so that everything that comes after
    /// the write has what it needs.
    pub(crate) fn set_action_select(mut self) -> Self {
        let action =
            self.action.as_ref().filter(|_| data_layer::can(self.resource, Feature::ActionSelect));
        self.action_select = match action {
            None => self.resource.selected_by_default_attribute_names(),
            Some(action) => {
                let required =
                    self.resource.action_select(action.name).unwrap_or_default().iter().copied();
                let selected = self
                    .select
                    .clone()
                    .unwrap_or_else(|| self.resource.selected_by_default_attribute_names());
                unique(required.chain(selected))
            }
        };
        self
    }
    /// Loads relationships, calculations and aggregates on the result. Attributes are selected.
    pub fn load(self, load: impl Into<LoadStatement>) -> Self {
        self.load_with(load, false)
    }
    /// With `strict`, loaded relationships only select the fields that the statement names.
    pub fn load_with(self, load: impl Into<LoadStatement>, strict: bool) -> Self {
        use crate::load::LoadItem;
        let load = load.into();
        if load.is_empty() {
            return self;
        }
        let resource = self.resource;
        // Loading it on a query finds out whether the statement is valid.
        let mut query = Query::new(resource).load(self.load.clone());
        query.errors.clear();
        let errors = query.load_with(load.clone(), strict).errors;

        let is_plain_attribute = |item: &LoadItem| {
            matches!(item, LoadItem::Field { args: None, query: None, as_: None, nested, .. }
                if nested.is_empty())
                && item.name().is_some_and(|name| resource.attribute(name).is_some())
        };
        let (attributes, load): (Vec<_>, Vec<_>) = load.into_iter().partition(is_plain_attribute);
        let load = load.into_iter().map(|item| match item.name() {
            // The changeset holds a statement rather than a query, so what a strict load leaves
            // out is stored as the query for the relationship.
            Some(name) if strict && resource.relationship(name).is_some() => {
                let statement = LoadStatement(vec![item.clone()]);
                match Query::new(resource).load_with(statement, true).load.shift_remove(&name) {
                    Some(Some(query)) => LoadItem::from((name, *query)),
                    _ => item,
                }
            }
            _ => item,
        });
        let load: Vec<LoadItem> = load.collect();
        let attributes: Vec<Atom> = attributes.iter().filter_map(LoadItem::name).collect();
        let mut changeset =
            if attributes.is_empty() { self } else { self.ensure_names_selected(attributes) };
        changeset.load.0.extend(load);
        changeset.add_errors(errors)
    }
    /// The fields of these kinds that are selected or loaded.
    pub fn accessing(&self, kinds: &[FieldKind], only_public: bool) -> Vec<Atom> {
        self.accessing_query().accessing(kinds, only_public)
    }
    /// Whether something at a path of relationships and fields will be loaded.
    pub fn loading(&self, path: &[&str]) -> bool {
        self.accessing_query().loading(path)
    }
    /// The query that would read what this changeset returns, for finding out which fields are
    /// accessed.
    fn accessing_query(&self) -> Query {
        let mut query = Query::new(self.resource).load(self.load.clone());
        query.select = self.select.clone();
        query
    }
    /// Skips the data layer: the action returns this result (`set_result/2`).
    pub fn set_result(mut self, result: Result<Record>) -> Self {
        self.private.action_result = Some(result.map(|record| vec![record]));
        self
    }
    /// The result given to [`Changeset::set_result`].
    pub(crate) fn take_action_result(&mut self) -> Option<Result<Record>> {
        let result = self.private.action_result.take()?;
        let first = result.map(|records| records.into_iter().next());
        Some(first.map(|record| record.unwrap_or_else(|| Record::new(self.resource))))
    }
    /// Applies the changes to the data without running an action (`apply_attributes/2`). Fails when
    /// the changeset is invalid.
    pub fn apply_attributes(&self) -> Result<Record> {
        match self.to_error() {
            Some(error) => Err(error),
            None => Ok(self.force_apply_attributes()),
        }
    }
    /// [`Changeset::apply_attributes`], also for invalid changesets.
    pub fn force_apply_attributes(&self) -> Record {
        let changeset = self.clone().set_defaults(self.action_type, true);
        let mut record = match changeset.data {
            ChangesetData::Record(record) => *record,
            ChangesetData::NotAvailable => Record::new(self.resource),
        };
        record.fields.extend(changeset.attributes);
        record
    }

    // Hooks
    /// Runs inside of the transaction, right before the data layer is called. Hooks run in the
    /// order they were added.
    pub fn before_action<R: Into<BeforeAction<Changeset>>>(
        mut self,
        f: impl Fn(Changeset) -> R + Send + Sync + 'static,
    ) -> Self {
        self.before_action.push(Arc::new(move |c| f(c).into()));
        self.dirty_hook("before_action")
    }
    /// Like [`Changeset::before_action`], but runs before the hooks that were already added.
    pub fn before_action_first<R: Into<BeforeAction<Changeset>>>(
        mut self,
        f: impl Fn(Changeset) -> R + Send + Sync + 'static,
    ) -> Self {
        self.before_action.insert(0, Arc::new(move |c| f(c).into()));
        self.dirty_hook("before_action")
    }
    /// Runs inside of the transaction, after the data layer succeeded.
    pub fn after_action<R: Into<AfterAction>>(
        mut self,
        f: impl Fn(&Changeset, Record) -> Result<R> + Send + Sync + 'static,
    ) -> Self {
        let hook: AfterActionFn = Arc::new(move |c, r| f(c, r).map(Into::into));
        self.after_action.push(hook.clone());
        if self.phase == Phase::Pending {
            if self.validated_for_action.is_none() {
                self.atomic_after_action_prepend.push(hook);
            } else {
                self.atomic_after_action.push(hook);
            }
        }
        self.dirty_hook("after_action")
    }
    /// [`Changeset::after_action`], before the hooks that were added so far.
    pub fn after_action_first<R: Into<AfterAction>>(
        mut self,
        f: impl Fn(&Changeset, Record) -> Result<R> + Send + Sync + 'static,
    ) -> Self {
        let hook: AfterActionFn = Arc::new(move |c, r| f(c, r).map(Into::into));
        self.after_action.insert(0, hook.clone());
        if self.phase == Phase::Pending {
            self.atomic_after_action_prepend.insert(0, hook);
        }
        self.dirty_hook("after_action")
    }
    /// Runs before the transaction starts.
    pub fn before_transaction(
        mut self,
        f: impl Fn(Changeset) -> Result<Changeset> + Send + Sync + 'static,
    ) -> Self {
        self.before_transaction.push(Arc::new(f));
        self.dirty_hook("before_transaction")
    }
    /// [`Changeset::before_transaction`], before the hooks that were added so far.
    pub fn before_transaction_first(
        mut self,
        f: impl Fn(Changeset) -> Result<Changeset> + Send + Sync + 'static,
    ) -> Self {
        self.before_transaction.insert(0, Arc::new(f));
        self.dirty_hook("before_transaction")
    }
    /// Runs after the transaction, whether it succeeded or not, and can change the result.
    pub fn after_transaction(
        mut self,
        f: impl Fn(&Changeset, Result<Record>) -> Result<Record> + Send + Sync + 'static,
    ) -> Self {
        let hook: AfterTransactionFn = Arc::new(f);
        self.after_transaction.push(hook.clone());
        if self.phase == Phase::Pending {
            if self.validated_for_action.is_none() {
                self.atomic_after_transaction_prepend.push(hook);
            } else {
                self.atomic_after_transaction.push(hook);
            }
        }
        self.dirty_hook("after_transaction")
    }
    /// [`Changeset::after_transaction`], before the hooks that were added so far.
    pub fn after_transaction_first(
        mut self,
        f: impl Fn(&Changeset, Result<Record>) -> Result<Record> + Send + Sync + 'static,
    ) -> Self {
        let hook: AfterTransactionFn = Arc::new(f);
        self.after_transaction.insert(0, hook.clone());
        if self.phase == Phase::Pending {
            self.atomic_after_transaction_prepend.insert(0, hook);
        }
        self.dirty_hook("after_transaction")
    }
    /// Wraps everything that happens inside of the transaction.
    pub fn around_action(
        mut self,
        f: impl Fn(
            Changeset,
            &mut dyn FnMut(Changeset) -> Result<AroundActionOk>,
        ) -> Result<AroundActionOk>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.around_action.push(Arc::new(f));
        self.dirty_hook("around_action")
    }
    /// [`Changeset::around_action`], outside of the hooks that were added so far.
    pub fn around_action_first(
        mut self,
        f: impl Fn(
            Changeset,
            &mut dyn FnMut(Changeset) -> Result<AroundActionOk>,
        ) -> Result<AroundActionOk>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.around_action.insert(0, Arc::new(f));
        self.dirty_hook("around_action")
    }
    /// Wraps the transaction.
    pub fn around_transaction(
        mut self,
        f: impl Fn(Changeset, &mut dyn FnMut(Changeset) -> Result<Record>) -> Result<Record>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.around_transaction.push(Arc::new(f));
        self.dirty_hook("around_transaction")
    }
    /// [`Changeset::around_transaction`], outside of the hooks that were added so far.
    pub fn around_transaction_first(
        mut self,
        f: impl Fn(Changeset, &mut dyn FnMut(Changeset) -> Result<Record>) -> Result<Record>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.around_transaction.insert(0, Arc::new(f));
        self.dirty_hook("around_transaction")
    }
    /// Remembers that something was added outside of the changes of the action.
    pub(super) fn dirty_hook(mut self, kind: &'static str) -> Self {
        if self.phase == Phase::Pending {
            // The latest one is first.
            self.dirty_hooks.retain(|other| *other != kind);
            self.dirty_hooks.insert(0, kind);
        }
        self
    }

    /// The context for the changes and validations of this changeset.
    pub fn build_context(&self) -> crate::Context {
        crate::Context {
            actor: self.private.actor.clone(),
            tenant: self.tenant.clone(),
            as_of: self.as_of.as_ref().and_then(AsOf::write_instant).map(AsOf::from),
            authorize: self.private.authorize,
            tracer: self.private.tracer.clone(),
            domain: self.domain,
            source_context: self.context.clone(),
            bulk: false,
            message: None,
        }
    }
}

fn is_empty_filter(filter: &FilterInput) -> bool {
    fn is_empty(value: &Value) -> bool {
        match value {
            Value::Nil => true,
            Value::Map(map) => map.is_empty(),
            Value::Keyword(keyword) => keyword.is_empty(),
            Value::List(items) => items.iter().all(is_empty),
            _ => false,
        }
    }
    match filter {
        FilterInput::Expr(expr) => expr.as_value().is_some_and(is_empty),
        FilterInput::Map(map) => map.is_empty(),
        FilterInput::Keyword(keyword) => keyword.is_empty(),
        FilterInput::Filter(filter) => filter.is_empty(),
        FilterInput::List(filters) => filters.iter().all(is_empty_filter),
    }
}
fn has_value(value: &Value) -> bool {
    !matches!(value, Value::Nil | Value::NotLoaded(_) | Value::ForbiddenField(_))
}
fn unique(names: impl IntoIterator<Item = Atom>) -> Vec<Atom> {
    let mut unique = vec![];
    for name in names {
        if !unique.contains(&name) {
            unique.push(name);
        }
    }
    unique
}
