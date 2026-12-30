//! Selecting and loading.

use super::*;
use crate::load::LoadItem;
use crate::resource::calculation::builtins::{LoadAttribute, LoadRelationship};
use crate::resource::info::Field;
use crate::resource::{AggregateDef, Attribute, CalculationDef, Relationship};
use crate::types::MergeLoadContext;
use crate::{ErrorKind, Keyword, TypeRef, atom};
use std::collections::BTreeSet;

/// The kinds of fields, for [`Query::accessing`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Attribute,
    Relationship,
    Calculation,
    Aggregate,
}
impl FieldKind {
    pub const ALL: [FieldKind; 4] = [
        FieldKind::Attribute,
        FieldKind::Relationship,
        FieldKind::Calculation,
        FieldKind::Aggregate,
    ];
    fn matches(self, field: &Field) -> bool {
        matches!(
            (self, field),
            (FieldKind::Attribute, Field::Attribute(_))
                | (FieldKind::Relationship, Field::Relationship(_))
                | (FieldKind::Calculation, Field::Calculation(_))
                | (FieldKind::Aggregate, Field::Aggregate(_))
        )
    }
}

fn invalid_load(load: impl Into<Value>) -> AshError {
    AshError::new(ErrorKind::InvalidLoad).with("load", load)
}
fn atoms(fields: &[&str]) -> Vec<Atom> {
    fields.iter().map(|field| Atom::new(field)).collect()
}

/// Selecting attributes. The primary key and attributes with `always_select?` are always selected.
impl Query {
    /// Selects attributes, in addition to the ones selected before. Without any select, the
    /// attributes with `select_by_default?` are selected.
    pub fn select(self, fields: &[&str]) -> Self {
        self.select_fields(&atoms(fields))
    }
    /// [`Query::select`] for a list of atoms.
    pub fn select_fields(mut self, fields: &[Atom]) -> Self {
        let previous = self.select.take().unwrap_or_default();
        self.add_select(fields, previous)
    }
    /// Selects these attributes instead of the ones selected before.
    pub fn select_only(self, fields: &[Atom]) -> Self {
        self.add_select(fields, vec![])
    }
    fn add_select(mut self, fields: &[Atom], previous: Vec<Atom>) -> Self {
        let resource = self.resource;
        let mut select: BTreeSet<Atom> = previous.into_iter().collect();
        for field in fields {
            if resource.attribute(*field).is_some() {
                select.insert(*field);
            } else {
                self = self.add_error(
                    AshError::new(ErrorKind::NoSuchQueryAttribute)
                        .resource(resource)
                        .with("attribute", *field),
                );
            }
        }
        select.extend(resource.always_selected_attribute_names());
        select.extend(resource.primary_key());
        self.select = Some(select.into_iter().collect());
        self
    }
    /// Makes sure that attributes are selected, without deselecting others.
    pub fn ensure_selected(self, fields: &[&str]) -> Self {
        self.ensure_selected_fields(&atoms(fields))
    }
    /// [`Query::ensure_selected`] for a list of atoms.
    pub fn ensure_selected_fields(mut self, fields: &[Atom]) -> Self {
        if self.select.is_none() {
            self.select = Some(self.resource.selected_by_default_attribute_names());
        }
        self.select_fields(fields)
    }
    pub fn deselect(self, fields: &[&str]) -> Self {
        self.deselect_fields(&atoms(fields))
    }
    /// [`Query::deselect`] for a list of atoms.
    pub fn deselect_fields(mut self, fields: &[Atom]) -> Self {
        if fields.is_empty() {
            return self;
        }
        let mut select = self
            .select
            .take()
            .unwrap_or_else(|| self.resource.selected_by_default_attribute_names());
        select.retain(|field| !fields.contains(field));
        self.select_only(&select)
    }
    /// Whether an attribute is selected, or any other field is loaded.
    pub fn selecting(&self, field: impl Into<Atom>) -> bool {
        let field = field.into();
        self.resource.primary_key().contains(&field) || self.loading_field(field)
    }
    /// The fields that are selected or loaded.
    pub fn accessing(&self, kinds: &[FieldKind], only_public: bool) -> Vec<Atom> {
        self.resource
            .fields()
            .into_iter()
            .filter(|field| kinds.iter().any(|kind| kind.matches(field)))
            .filter(|field| !only_public || field.is_public())
            .map(|field| field.name())
            .filter(|name| self.loading_field(*name))
            .collect()
    }
}

/// Loading.
impl Query {
    /// Loads relationships, calculations, aggregates and attributes.
    pub fn load(self, load: impl Into<LoadStatement>) -> Self {
        self.load_with(load, false)
    }
    /// With `strict`, loaded relationships only select the fields that the statement names.
    pub fn load_with(self, load: impl Into<LoadStatement>, strict: bool) -> Self {
        load.into().into_iter().fold(self, |query, item| query.load_item(item, strict))
    }
    /// Combines everything that two queries load and select. The filter, sort and other settings
    /// are the ones of `other`.
    pub fn merge_load(self, other: Query) -> Self {
        self.merge_load_with(other, false)
    }
    pub(crate) fn merge_load_with(self, mut other: Query, strict: bool) -> Self {
        let select = match (self.select, other.select.take()) {
            (None, None) => other.resource.selected_by_default_attribute_names(),
            (Some(select), None) | (None, Some(select)) => select,
            (Some(mut left), Some(right)) => {
                left.extend(right.into_iter().filter(|f| !left.contains(f)).collect::<Vec<_>>());
                left
            }
        };
        other.select = Some(select);

        let mut calculations = self.calculations;
        calculations.extend(std::mem::take(&mut other.calculations));
        other.calculations = calculations;
        let mut aggregates = self.aggregates;
        aggregates.extend(std::mem::take(&mut other.aggregates));
        other.aggregates = aggregates;
        let mut load_through = self.load_through;
        load_through.extend(std::mem::take(&mut other.load_through));
        other.load_through = load_through;

        other.timeout = self.timeout.or(other.timeout);
        if other.tenant.is_none() {
            other = other.set_tenant(self.tenant);
        }
        let loads = std::mem::replace(&mut other.load, self.load);
        loads.into_iter().fold(other, |query, (name, nested)| {
            let item = match nested {
                Some(nested) => LoadItem::from((name, *nested)),
                None => LoadItem::from(name),
            };
            query.load_item(item, strict)
        })
    }
    /// Everything this query loads, without the selected attributes.
    pub fn load_statement(&self) -> LoadStatement {
        let mut statement = LoadStatement::new();
        for (name, query) in &self.load {
            statement.push(match query {
                Some(query) => LoadItem::from((*name, (**query).clone())),
                None => LoadItem::from(*name),
            });
        }
        for (name, load) in &self.load_through.attribute {
            statement.push((*name, load.clone()));
        }
        for (name, calculation) in &self.calculations {
            let load_through = self.load_through.calculation.get(name).cloned();
            statement.push(LoadItem::Calculation(
                Box::new(calculation.clone()),
                load_through.unwrap_or_default(),
            ));
        }
        for (name, aggregate) in &self.aggregates {
            let load_through = self.load_through.aggregate.get(name);
            match (load_through, aggregate.agg_name) {
                (Some(load), Some(own_name)) if *name == Value::Atom(own_name) => {
                    statement.push((own_name, load.clone()))
                }
                _ => statement.push(aggregate.clone()),
            };
        }
        statement
    }

    fn load_item(self, item: LoadItem, strict: bool) -> Self {
        match item {
            LoadItem::All => {
                let attributes = self.resource.attribute_names();
                self.ensure_selected_fields(&attributes)
            }
            LoadItem::Calculation(calculation, load_through) => {
                let name = calculation.name.clone();
                let extra = calculation.required_loads.clone();
                let calculation = calculation.with_required_loads(&self, extra);
                self.put_calculation(name, calculation, load_through)
            }
            LoadItem::Aggregate(aggregate) => {
                if self.supports_aggregate(&aggregate.kind, true) {
                    self.with_aggregate(*aggregate)
                } else {
                    let error = self.aggregates_not_supported("using");
                    self.add_error(error)
                }
            }
            field @ LoadItem::Field { .. } => self.load_field(field, strict),
        }
    }
    fn load_field(self, item: LoadItem, strict: bool) -> Self {
        let error = || invalid_load(item.to_value());
        let LoadItem::Field { name, args, nested, query, as_, page } = item.clone() else {
            return self;
        };
        let has_query = query.is_some() || page.is_some();
        let has_args = args.is_some() || as_.is_some();
        match self.resource.field(name) {
            Some(Field::Relationship(relationship)) if !has_args => {
                self.load_relationship(&relationship, nested, query, page, strict)
            }
            Some(Field::Calculation(calculation)) if !has_query => {
                let mut args = args.unwrap_or_default();
                let as_name = args.remove_name(atom!("as")).or(as_.map(Value::Atom));
                self.load_resource_calculation(&calculation, args, as_name, nested)
            }
            Some(Field::Attribute(attribute)) if !has_args && !has_query => {
                if nested.is_empty() {
                    self.ensure_selected_fields(&[name])
                } else if crate::types::can_load(&attribute.type_, &attribute.constraints) {
                    self.ensure_selected_fields(&[name]).load_through_attribute(name, nested)
                } else {
                    self.add_error_at(error(), &[Value::atom("load")])
                }
            }
            Some(Field::Aggregate(aggregate)) if !has_args && !has_query => {
                let query = self.load_resource_aggregate(&aggregate);
                if nested.is_empty() {
                    return query;
                }
                let type_ = query
                    .aggregates
                    .get(&Value::Atom(name))
                    .map(|aggregate| (aggregate.type_.clone(), aggregate.constraints.clone()));
                match type_ {
                    // The aggregate could not be added, and there already is an error for that.
                    None => query,
                    Some((Some(type_), constraints))
                        if crate::types::can_load(&type_, &constraints) =>
                    {
                        query.load_through_aggregate(name, nested)
                    }
                    Some(_) => query.add_error_at(error(), &[Value::atom("load")]),
                }
            }
            _ => self.add_error_at(error(), &[Value::atom("load")]),
        }
    }

    fn load_relationship(
        mut self,
        relationship: &Arc<Relationship>,
        nested: LoadStatement,
        query: Option<Box<Query>>,
        page: Option<PageOpts>,
        strict: bool,
    ) -> Self {
        let name = relationship.name;
        let destination = relationship.destination();
        let invalid_query = |query: &Query| {
            AshError::new(ErrorKind::InvalidLoadQuery)
                .resource(relationship.source())
                .with("relationship", name)
                .with("query", Value::opaque(query.clone()))
        };
        if let Some(query) = &query
            && query.resource != destination
        {
            return self.add_error_at(invalid_query(query), &[Value::atom("load")]);
        }
        let existing = self.load.get_mut(&name).and_then(Option::take);
        let related = match (existing, query) {
            (Some(existing), Some(query)) => existing.merge_load_with(*query, strict),
            (Some(existing), None) => *existing,
            (None, Some(query)) => *query,
            (None, None) if strict && !nested.is_empty() => Query::new(destination).select(&[]),
            (None, None) => Query::new(destination),
        };
        let mut related = crate::process::with_stack(|| related.load_with(nested, strict));
        if let Some(page) = page {
            related = related.page(page);
        }

        let error = if !related.errors.is_empty() {
            let path = [Value::atom("load"), Value::Atom(name)];
            related.errors.iter().map(|error| error.clone().at_path(&path)).collect()
        } else if relationship.manual.is_some() && (related.limit.is_some() || related.offset != 0)
        {
            vec![invalid_query(&related).at_path(&[Value::atom("error")])]
        } else {
            vec![]
        };
        self.load.insert(name, Some(Box::new(related)));
        error.into_iter().fold(self, |query, error| query.add_error(error))
    }

    fn load_resource_calculation(
        self,
        definition: &CalculationDef,
        args: Map,
        as_name: Option<Value>,
        load_through: LoadStatement,
    ) -> Self {
        let field = (as_name.is_none() && definition.field).then_some(definition.name);
        let name = as_name.unwrap_or(Value::Atom(definition.name));
        match self.resource_calculation(name.clone(), definition, &args) {
            Ok(calculation) => {
                let calculation = QueryCalculation { load: field, ..calculation };
                self.put_calculation(name, calculation, load_through)
            }
            Err(error) => self.add_error_at(error, &[Value::atom("load")]),
        }
    }
    fn put_calculation(
        mut self,
        name: Value,
        calculation: QueryCalculation,
        load_through: LoadStatement,
    ) -> Self {
        self.calculations.insert(name.clone(), calculation);
        if load_through.is_empty() {
            self
        } else {
            self.load_through_calculation(name, load_through)
        }
    }
    /// A calculation of the resource for this query, with its arguments validated and with what
    /// it requires to be loaded (`Ash.Query.resource_calc_to_calc/4`). The result is stored in the
    /// field of the calculation if `name` is its name.
    pub fn resource_calculation(
        &self,
        name: impl Into<Value>,
        definition: &CalculationDef,
        args: &Map,
    ) -> Result<QueryCalculation> {
        let mut calculation = QueryCalculation::from_resource_calculation(
            self.resource,
            definition,
            args,
            None,
            true,
        )?;
        calculation.context.base = self.build_context();
        calculation.name = name.into();
        if calculation.name == Value::Atom(definition.name) {
            calculation.load = Some(definition.name);
        }
        Ok(calculation.with_required_loads(self, definition.load.clone()))
    }
    /// Adds a calculation of the resource under another name.
    pub fn load_calculation_as(
        self,
        calculation: impl Into<Atom>,
        as_name: impl Into<Value>,
        args: impl Into<Map>,
        load_through: impl Into<LoadStatement>,
    ) -> Self {
        let calculation = calculation.into();
        match self.resource.calculation(calculation) {
            Some(definition) => self.load_resource_calculation(
                definition,
                args.into(),
                Some(as_name.into()),
                load_through.into(),
            ),
            None => self.add_error(format!("No such calculation: {calculation:?}")),
        }
    }

    pub(super) fn supports_aggregate(
        &self,
        kind: &crate::resource::AggregateKind,
        related: bool,
    ) -> bool {
        use crate::data_layer::{Feature, can};
        can(self.resource, Feature::Aggregate(kind))
            && (related || can(self.resource, Feature::AggregateUnrelated))
    }
    pub(super) fn aggregates_not_supported(&self, feature: impl Into<String>) -> AshError {
        AshError::new(ErrorKind::AggregatesNotSupported)
            .resource(self.resource)
            .with("feature", feature.into())
    }
    pub(super) fn with_aggregate(mut self, aggregate: Aggregate) -> Self {
        self.aggregates.insert(aggregate.name.clone(), aggregate);
        self
    }
    fn load_resource_aggregate(self, definition: &AggregateDef) -> Self {
        if !self.supports_aggregate(&definition.kind, definition.related()) {
            let error = self.aggregates_not_supported("using");
            return self.add_error_at(error, &[Value::atom("aggregate")]);
        }
        match Aggregate::from_resource_aggregate(self.resource, definition) {
            Ok(aggregate) => self.with_aggregate(aggregate),
            Err(error) => {
                let crumb = format!("Loading aggregate: {:?} for query: {self:?}", definition.name);
                self.add_error_at(error.bread_crumb(crumb), &[Value::atom("aggregates")])
            }
        }
    }

    /// Loads on the value of an attribute.
    pub fn load_through_attribute(
        mut self,
        name: impl Into<Atom>,
        load: impl Into<LoadStatement>,
    ) -> Self {
        let name = name.into();
        let Some(attribute) = self.resource.attribute(name) else {
            return self.add_error_at(invalid_load(name), &[Value::atom("load")]);
        };
        let existing = self.load_through.attribute.get(&name);
        match merge_type_load(&attribute.type_, existing, load.into(), &attribute.constraints) {
            Ok(merged) => {
                self.load_through.attribute.insert(name, merged);
                self
            }
            Err(error) => self.add_error(error),
        }
    }
    /// Loads on the value of a calculation that was already added to the query.
    pub fn load_through_calculation(
        mut self,
        name: impl Into<Value>,
        load: impl Into<LoadStatement>,
    ) -> Self {
        let name = name.into();
        let type_ = self.calculations.get(&name).and_then(|calculation| {
            Some((calculation.type_.clone()?, calculation.constraints.clone()))
        });
        let Some((type_, constraints)) = type_ else {
            return self.add_error_at(invalid_load(name), &[Value::atom("load")]);
        };
        let existing = self.load_through.calculation.get(&name);
        match merge_type_load(&type_, existing, load.into(), &constraints) {
            Ok(merged) => {
                self.load_through.calculation.insert(name, merged);
                self
            }
            Err(error) => self.add_error(error),
        }
    }
    /// Loads on the value of an aggregate that was already added to the query.
    pub fn load_through_aggregate(
        mut self,
        name: impl Into<Value>,
        load: impl Into<LoadStatement>,
    ) -> Self {
        let name = name.into();
        let type_ = self
            .aggregates
            .get(&name)
            .and_then(|aggregate| Some((aggregate.type_.clone()?, aggregate.constraints.clone())));
        let Some((type_, constraints)) = type_ else {
            return self.add_error_at(invalid_load(name), &[Value::atom("load")]);
        };
        let existing = self.load_through.aggregate.get(&name);
        match merge_type_load(&type_, existing, load.into(), &constraints) {
            Ok(merged) => {
                self.load_through.aggregate.insert(name, merged);
                self
            }
            Err(error) => self.add_error(error),
        }
    }

    /// Whether something is loaded, or an attribute selected. A path leads through relationships,
    /// and at last through the value of an attribute.
    pub fn loading(&self, path: &[&str]) -> bool {
        self.loading_path(&atoms(path))
    }
    pub(crate) fn loading_path(&self, path: &[Atom]) -> bool {
        match path {
            [] => true,
            [field] => self.loading_field(*field),
            [first, rest @ ..] => {
                let nested = self.load.get(first).and_then(Option::as_ref);
                nested.is_some_and(|query| query.loading_path(rest))
                    || self.loading_through(*first, rest)
            }
        }
    }
    fn loading_field(&self, field: Atom) -> bool {
        let selected = |attribute: &Arc<Attribute>| match &self.select {
            None => attribute.select_by_default || attribute.always_select,
            Some(select) => select.contains(&field),
        };
        self.resource.attribute(field).is_some_and(selected)
            || self.load.contains_key(&field)
            || self.load_through.attribute.contains_key(&field)
            || self.calculations.values().any(|calculation| {
                if let Some(load) = builtin::<LoadRelationship>(calculation) {
                    load.relationship == field
                } else if let Some(load) = builtin::<LoadAttribute>(calculation) {
                    load.attribute == field
                } else {
                    calculation.calc_name == Some(field)
                }
            })
            || self.aggregates.values().any(|aggregate| aggregate.agg_name == Some(field))
    }
    fn loading_through(&self, first: Atom, rest: &[Atom]) -> bool {
        self.calculations.values().any(|calculation| {
            if let Some(load) = builtin::<LoadRelationship>(calculation) {
                load.relationship == first
                    && load.query.as_ref().is_some_and(|query| query.loading_path(rest))
            } else if let Some(load) = builtin::<LoadAttribute>(calculation) {
                load.attribute == first
                    && load.load.as_ref().is_some_and(|load| load.contains_path(rest))
            } else {
                false
            }
        })
    }

    /// Takes back the load of fields.
    pub fn unload(self, fields: &[&str]) -> Self {
        fields.iter().fold(self, |query, field| query.unload_path(&[field]))
    }
    /// Takes back the load of a field of a related resource.
    pub fn unload_path(mut self, path: &[&str]) -> Self {
        let Some((field, rest)) = path.split_first() else { return self };
        let field = Atom::new(field);
        if !rest.is_empty() {
            if let Some(nested) = self.load.get_mut(&field)
                && let Some(query) = nested.take()
            {
                *nested = Some(Box::new(query.unload_path(rest)));
            }
            return self;
        }
        match self.resource.field(field) {
            Some(Field::Attribute(_)) => {}
            Some(Field::Relationship(_)) => {
                self.load.shift_remove(&field);
            }
            Some(Field::Aggregate(_)) => {
                self.aggregates.retain(|_, aggregate| aggregate.load != Some(field));
            }
            Some(Field::Calculation(_)) => {
                self.calculations.retain(|_, calculation| calculation.load != Some(field));
            }
            None => {
                self.calculations.shift_remove(&Value::Atom(field));
                self.aggregates.shift_remove(&Value::Atom(field));
            }
        }
        self
    }
}

fn builtin<T: 'static>(calculation: &QueryCalculation) -> Option<&T> {
    calculation.module.as_any().and_then(|any| any.downcast_ref())
}
fn merge_type_load(
    type_: &TypeRef,
    existing: Option<&LoadStatement>,
    load: LoadStatement,
    constraints: &Keyword,
) -> Result<LoadStatement> {
    let empty = LoadStatement::new();
    let context = MergeLoadContext::default();
    crate::types::merge_load(type_, existing.unwrap_or(&empty), &load, constraints, &context)
}

impl LoadThrough {
    pub fn is_empty(&self) -> bool {
        self.attribute.is_empty() && self.calculation.is_empty() && self.aggregate.is_empty()
    }
    /// Adds the loads of `other`, merging the ones for the same field.
    fn extend(&mut self, other: LoadThrough) {
        fn merge<K: std::hash::Hash + Eq>(
            into: &mut IndexMap<K, LoadStatement>,
            from: IndexMap<K, LoadStatement>,
        ) {
            for (name, load) in from {
                let existing = into.entry(name).or_default();
                *existing = std::mem::take(existing).merge(load);
            }
        }
        merge(&mut self.attribute, other.attribute);
        merge(&mut self.calculation, other.calculation);
        merge(&mut self.aggregate, other.aggregate);
    }
}
