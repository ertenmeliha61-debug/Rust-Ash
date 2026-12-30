//! Resource introspection (`Ash.Resource.Info`): methods on [`Resource`].

mod derived;
mod paths;
mod storage;

use super::transformers::auto_types;
use super::*;
use crate::data_layer::DataLayer;
use crate::page::PageType;
use crate::types::{self, StorageStability};
use crate::{Domain, Record, Result, TypeRef};

/// Any field of a resource.
#[derive(Clone, Debug)]
pub enum Field {
    Attribute(Arc<Attribute>),
    Relationship(Arc<Relationship>),
    Calculation(Arc<CalculationDef>),
    Aggregate(Arc<AggregateDef>),
}
impl Field {
    pub fn name(&self) -> Atom {
        match self {
            Field::Attribute(f) => f.name,
            Field::Relationship(f) => f.name,
            Field::Calculation(f) => f.name,
            Field::Aggregate(f) => f.name,
        }
    }
    pub fn is_public(&self) -> bool {
        match self {
            Field::Attribute(f) => f.public,
            Field::Relationship(f) => f.public,
            Field::Calculation(f) => f.public,
            Field::Aggregate(f) => f.public,
        }
    }
    pub fn is_sensitive(&self) -> bool {
        match self {
            Field::Attribute(f) => f.sensitive,
            Field::Relationship(_) => false,
            Field::Calculation(f) => f.sensitive,
            Field::Aggregate(f) => f.sensitive,
        }
    }
}

/// Attributes that uniquely identify a record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UniqueKey {
    pub type_: UniqueKeyType,
    pub keys: Vec<Atom>,
    pub nils_distinct: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UniqueKeyType {
    PrimaryKey,
    Identity,
}

/// Names that fields can not have, because records use them otherwise.
pub const RESERVED_NAMES: [&str; 10] = [
    "__struct__",
    "__meta__",
    "__metadata__",
    "__order__",
    "__lateral_join_source__",
    "*",
    "calculations",
    "aggregates",
    "relationships",
    "as",
];

impl Resource {
    // Attributes
    pub fn attributes(&self) -> &'static [Attribute] {
        &self.def().dsl.attributes
    }
    pub fn attribute(&self, name: impl Into<Atom>) -> Option<&'static Arc<Attribute>> {
        self.def().attributes_by_name.get(&name.into())
    }
    pub fn public_attributes(&self) -> impl Iterator<Item = &'static Attribute> + use<> {
        self.attributes().iter().filter(|a| a.public)
    }
    pub fn public_attribute(&self, name: impl Into<Atom>) -> Option<&'static Arc<Attribute>> {
        self.attribute(name).filter(|a| a.public)
    }
    pub fn attribute_names(&self) -> Vec<Atom> {
        self.attributes().iter().map(|a| a.name).collect()
    }
    pub fn primary_key(&self) -> &'static [Atom] {
        &self.def().primary_key
    }
    /// Attributes that are always selected, in addition to the primary key.
    pub fn always_selected_attribute_names(&self) -> Vec<Atom> {
        self.attributes().iter().filter(|a| a.always_select).map(|a| a.name).collect()
    }
    /// The attributes selected when a query does not say so, including the ones that are always
    /// selected.
    pub fn selected_by_default_attribute_names(&self) -> Vec<Atom> {
        self.attributes()
            .iter()
            .filter(|a| a.select_by_default || a.always_select || a.primary_key)
            .map(|a| a.name)
            .collect()
    }
    /// The values of a new record: static defaults of attributes, and not loaded markers.
    pub fn default_fields(&self) -> &'static IndexMap<Atom, Value> {
        self.def().lazy.default_fields.get_or_init(|| derived::default_fields(*self))
    }
    /// The names of sensitive attributes, calculations and aggregates.
    pub fn sensitive_fields(&self) -> &'static [Atom] {
        &self.def().sensitive_fields
    }
    /// The fields shown by the `Debug` output of records: `show_inspect_fields`, or all of them,
    /// except for `hide_inspect_fields`, sensitive and possibly private ones.
    pub fn inspect_fields(&self) -> &'static [Atom] {
        self.def().lazy.inspect_fields.get_or_init(|| {
            let dsl = &self.dsl;
            let show_sensitive = crate::config::show_sensitive();
            let is_shown = |name: Atom, public: bool| match &dsl.show_inspect_fields {
                Some(shown) => shown.contains(&name),
                None => public || dsl.inspect_private_fields,
            };
            let attributes = self.attributes().iter().map(|a| (a.name, a.public));
            let aggregates = self.aggregates().iter().map(|a| (a.name, a.public));
            let calculations = dsl.calculations.iter().map(|c| (c.name, c.public));
            let relationships = self.relationships().iter().map(|r| (r.name, r.public));
            (attributes.chain(aggregates).chain(calculations).chain(relationships))
                .filter(|(name, public)| {
                    is_shown(*name, *public)
                        && !dsl.hide_inspect_fields.contains(name)
                        && (show_sensitive || !self.is_sensitive(*name))
                })
                .map(|(name, _)| name)
                .collect()
        })
    }
    pub fn is_sensitive(&self, field: impl Into<Atom>) -> bool {
        self.def().sensitive_fields.contains(&field.into())
    }

    /// The primary key, when all of its attributes are public, and the identities.
    pub fn unique_keys(&self) -> &'static [UniqueKey] {
        &self.def().unique_keys
    }
    /// Whether the values of the primary key can be compared without asking their types.
    pub fn primary_key_simple_equality(&self) -> bool {
        self.attributes().iter().filter(|a| a.primary_key).all(|a| types::simple_equality(&a.type_))
    }
    /// Whether the values of the primary key can be
    /// [converted](types::Type::to_simple_equality_comparable) to values that can be compared without
    /// asking their types.
    pub fn primary_key_simple_equality_comparable(&self) -> bool {
        let mut keys = self.attributes().iter().filter(|a| a.primary_key);
        keys.all(|a| types::simple_equality_comparable(&a.type_))
    }
    /// Whether two records have the same, complete primary key.
    pub fn primary_key_matches(&self, left: &Record, right: &Record) -> bool {
        let mut keys = self.attributes().iter().filter(|a| a.primary_key).peekable();
        keys.peek().is_some()
            && keys.all(|key| match (left.get(key.name), right.get(key.name)) {
                (Some(left), Some(right)) => {
                    !left.is_nil()
                        && !right.is_nil()
                        && types::equal(&key.type_, left, right, &key.constraints)
                }
                _ => false,
            })
    }
    /// Attributes that have to be present in every record: not nullable and not generated.
    pub fn attributes_to_require(&self) -> &'static [Arc<Attribute>] {
        &self.def().attributes_to_require
    }
    fn defaults(&self, type_: ActionType) -> &'static DefaultAttributes {
        match type_ {
            ActionType::Create => &self.def().create_defaults,
            _ => &self.def().update_defaults,
        }
    }
    /// Attributes with a value as default, for creates or updates.
    pub fn static_default_attributes(&self, type_: ActionType) -> &'static [Arc<Attribute>] {
        &self.defaults(type_).fixed
    }
    /// Attributes with a function as default that is called once for all of them, for creates or
    /// updates (`match_other_defaults?`).
    pub fn lazy_matching_default_attributes(&self, type_: ActionType) -> &'static [Arc<Attribute>] {
        &self.defaults(type_).matching
    }
    /// Attributes with a function as default that is called for each of them, for creates or
    /// updates.
    pub fn lazy_non_matching_default_attributes(
        &self,
        type_: ActionType,
    ) -> &'static [Arc<Attribute>] {
        &self.defaults(type_).lazy
    }
    /// Whether equal values of an attribute, `count` or `exists` aggregate, or a calculation of
    /// those, are always stored as equal bytes. Other fields may be stable, too.
    pub fn is_stable_storage_field(&self, name: impl Into<Atom>) -> bool {
        self.def()
            .lazy
            .stable_storage_fields
            .get_or_init(|| storage::stable_storage_fields(*self))
            .contains(&name.into())
    }

    // Relationships
    pub fn relationships(&self) -> &'static [Relationship] {
        &self.def().dsl.relationships
    }
    pub fn relationship(&self, name: impl Into<Atom>) -> Option<&'static Arc<Relationship>> {
        self.def().relationships_by_name.get(&name.into())
    }
    pub fn public_relationships(&self) -> impl Iterator<Item = &'static Relationship> + use<> {
        self.relationships().iter().filter(|r| r.public)
    }
    pub fn public_relationship(&self, name: impl Into<Atom>) -> Option<&'static Arc<Relationship>> {
        self.relationship(name).filter(|r| r.public)
    }
    /// The relationship at the end of a path.
    pub fn relationship_at(&self, path: &[Atom]) -> Option<&'static Arc<Relationship>> {
        let (last, init) = path.split_last()?;
        self.related(init)?.relationship(*last)
    }
    /// The resource at the end of a path of relationships.
    pub fn related(&self, path: &[Atom]) -> Option<Resource> {
        path.iter().try_fold(*self, |resource, name| {
            resource.relationship(*name).and_then(|r| r.try_destination())
        })
    }

    /// The public relationship at the end of a path of public relationships.
    pub fn public_relationship_at(&self, path: &[Atom]) -> Option<&'static Arc<Relationship>> {
        let (last, init) = path.split_last()?;
        (init.iter())
            .try_fold(*self, |resource, name| {
                resource.public_relationship(*name).map(|r| r.destination())
            })?
            .public_relationship(*last)
    }
    /// `belongs_to` relationships with `allow_nil? false`.
    pub fn required_belongs_to_relationships(
        &self,
    ) -> impl Iterator<Item = &'static Relationship> + use<> {
        self.relationships()
            .iter()
            .filter(|r| r.type_ == RelationshipType::BelongsTo && !r.allow_nil)
    }
    /// The path that leads back from the end of a path of relationships, when every relationship
    /// on it has a counterpart.
    pub fn reverse_relationship(&self, path: &[Atom]) -> Option<Vec<Atom>> {
        let mut resource = *self;
        let mut reversed = Vec::with_capacity(path.len());
        for name in path {
            let relationship = resource.relationship(*name)?;
            let destination = relationship.destination();
            let reverse =
                destination.relationships().iter().find(|r| paths::is_reverse(relationship, r))?;
            reversed.insert(0, reverse.name);
            resource = destination;
        }
        Some(reversed)
    }
    /// Whether two paths of relationships lead to the same records.
    pub fn synonymous_relationship_paths(&self, candidate: &[Atom], search: &[Atom]) -> bool {
        paths::synonymous_paths(*self, candidate, search, *self)
    }

    // Calculations and aggregates
    pub fn calculations(&self) -> &'static [CalculationDef] {
        let def = self.def();
        if def.lazy.auto_calculations.is_empty() {
            return &def.dsl.calculations;
        }
        if let Some(calculations) = def.lazy.calculations.get() {
            return calculations;
        }
        // Not inside of `get_or_init`, since resolving types can end up here again.
        let calculations: Vec<CalculationDef> = (def.dsl.calculations.iter())
            .map(|c| CalculationDef::clone(self.calculation(c.name).expect("it is defined")))
            .collect();
        def.lazy.calculations.get_or_init(|| calculations)
    }
    /// A calculation by name. Panics when the type is `:auto` and can not be determined.
    pub fn calculation(&self, name: impl Into<Atom>) -> Option<&'static Arc<CalculationDef>> {
        let name = name.into();
        self.try_calculation(name).unwrap_or_else(|reason| {
            panic!(
                "{}",
                self.error(
                    &["calculations", "calculate", &name],
                    format!("Failed to resolve `:auto` type for calculation `{name}`: {reason}"),
                )
            )
        })
    }
    pub(crate) fn try_calculation(
        &self,
        name: Atom,
    ) -> Result<Option<&'static Arc<CalculationDef>>, String> {
        let def = self.def();
        let Some(calculation) = def.calculations_by_name.get(&name) else { return Ok(None) };
        let Some(resolved) = def.lazy.auto_calculations.get(&name) else {
            return Ok(Some(calculation));
        };
        if resolved.get().is_none() {
            let result = auto_types::resolve_calculation(*self, calculation);
            // Whether something is part of a cycle depends on where it is reached from.
            match result {
                Err(reason) if auto_types::is_resolving() => return Err(reason),
                result => _ = resolved.set(result),
            }
        }
        match resolved.get().expect("it was just set") {
            Ok(calculation) => Ok(Some(calculation)),
            Err(reason) => Err(reason.clone()),
        }
    }
    pub fn public_calculations(&self) -> impl Iterator<Item = &'static CalculationDef> + use<> {
        self.calculations().iter().filter(|c| c.public)
    }
    pub fn public_calculation(
        &self,
        name: impl Into<Atom>,
    ) -> Option<&'static Arc<CalculationDef>> {
        self.calculation(name).filter(|c| c.public)
    }
    pub fn aggregates(&self) -> &'static [AggregateDef] {
        &self.def().dsl.aggregates
    }
    pub fn aggregate(&self, name: impl Into<Atom>) -> Option<&'static Arc<AggregateDef>> {
        self.def().aggregates_by_name.get(&name.into())
    }
    pub fn public_aggregates(&self) -> impl Iterator<Item = &'static AggregateDef> + use<> {
        self.aggregates().iter().filter(|a| a.public)
    }
    pub fn public_aggregate(&self, name: impl Into<Atom>) -> Option<&'static Arc<AggregateDef>> {
        self.aggregate(name).filter(|a| a.public)
    }
    /// The type and constraints of the result of an aggregate.
    pub fn aggregate_type(&self, aggregate: &AggregateDef) -> Result<(TypeRef, Keyword)> {
        derived::aggregate_type(*self, aggregate)
    }
    /// Fields whose visibility depends on the authorizers.
    pub fn protected_fields(&self) -> Vec<Atom> {
        let mut fields: Vec<Atom> = vec![];
        for field in self.authorizers().iter().flat_map(|a| a.protected_fields(*self)) {
            if !fields.contains(&field) {
                fields.push(field);
            }
        }
        fields
    }

    // Any field
    pub fn field(&self, name: impl Into<Atom>) -> Option<Field> {
        let name = name.into();
        let def = self.def();
        def.attributes_by_name
            .get(&name)
            .cloned()
            .map(Field::Attribute)
            .or_else(|| def.aggregates_by_name.get(&name).cloned().map(Field::Aggregate))
            .or_else(|| self.calculation(name).cloned().map(Field::Calculation))
            .or_else(|| def.relationships_by_name.get(&name).cloned().map(Field::Relationship))
    }
    pub fn has_field(&self, name: impl Into<Atom>) -> bool {
        let name = name.into();
        let def = self.def();
        def.attributes_by_name.contains_key(&name)
            || def.aggregates_by_name.contains_key(&name)
            || def.calculations_by_name.contains_key(&name)
            || def.relationships_by_name.contains_key(&name)
    }
    pub fn public_field(&self, name: impl Into<Atom>) -> Option<Field> {
        self.field(name).filter(Field::is_public)
    }
    /// Attributes, then aggregates, calculations and relationships.
    pub fn fields(&self) -> Vec<Field> {
        let names = (self.attributes().iter().map(|f| f.name))
            .chain(self.aggregates().iter().map(|f| f.name))
            .chain(self.calculations().iter().map(|f| f.name))
            .chain(self.relationships().iter().map(|f| f.name));
        names.filter_map(|name| self.field(name)).collect()
    }
    pub fn public_fields(&self) -> Vec<Field> {
        self.fields().into_iter().filter(Field::is_public).collect()
    }
    /// Whether a field can be sorted on.
    pub fn sortable(&self, name: impl Into<Atom>, public_only: bool) -> bool {
        self.sortable_with(name, public_only, PageType::Offset)
    }
    /// Whether a field can be sorted on when the results are paginated in the given way.
    pub fn sortable_with(
        &self,
        name: impl Into<Atom>,
        public_only: bool,
        pagination: PageType,
    ) -> bool {
        let Some(field) = self.field(name).filter(|f| !public_only || f.is_public()) else {
            return false;
        };
        let is_simple = |type_: &TypeRef| !type_.is_array() && !type_.is("Ash.Type.Map");
        let by_offset = pagination == PageType::Offset;
        match field {
            Field::Relationship(_) => false,
            Field::Attribute(attribute) => {
                attribute.sortable
                    && is_simple(&attribute.type_)
                    && types::storage_stability(&attribute.type_, &attribute.constraints)
                        == StorageStability::Stable
            }
            Field::Calculation(calculation) => {
                calculation.sortable
                    && is_simple(&calculation.type_)
                    && calculation.calculation.has_expression()
                    && by_offset
            }
            Field::Aggregate(aggregate) => {
                let field_is_sortable = || {
                    let related = derived::aggregate_resource(*self, &aggregate);
                    match (related, aggregate.field) {
                        (Some(related), Some(field)) => related.sortable(field, false),
                        _ => false,
                    }
                };
                aggregate.sortable
                    && by_offset
                    && match &aggregate.kind {
                        AggregateKind::First => field_is_sortable(),
                        AggregateKind::Custom(type_) => is_simple(type_),
                        _ => true,
                    }
            }
        }
    }

    // Actions
    pub fn actions(&self) -> &'static [Arc<Action>] {
        let def = self.def();
        if def.lazy.has_auto_arguments {
            def.lazy.actions.get_or_init(|| {
                def.actions.iter().map(|action| derived::resolve_arguments(*self, action)).collect()
            })
        } else {
            &def.actions
        }
    }
    pub fn action(&self, name: impl Into<Atom>) -> Option<&'static Arc<Action>> {
        let def = self.def();
        let action = def.actions_by_name.get(&name.into())?;
        if def.lazy.has_auto_arguments {
            self.actions().iter().find(|a| a.name == action.name)
        } else {
            Some(action)
        }
    }
    pub fn action_of_type(
        &self,
        name: impl Into<Atom>,
        type_: ActionType,
    ) -> Option<&'static Arc<Action>> {
        self.action(name).filter(|a| a.type_ == type_)
    }
    pub fn primary_action(&self, type_: ActionType) -> Option<&'static Arc<Action>> {
        self.actions().iter().find(|a| a.type_ == type_ && a.primary)
    }
    /// The primary action, or a `NoPrimaryAction` error.
    pub fn require_primary_action(&self, type_: ActionType) -> Result<&'static Arc<Action>> {
        self.primary_action(type_).ok_or_else(|| {
            crate::AshError::new(crate::ErrorKind::NoPrimaryAction)
                .resource(*self)
                .with("type", type_.as_atom())
        })
    }
    pub fn public_actions(&self) -> impl Iterator<Item = &'static Arc<Action>> + use<> {
        self.actions().iter().filter(|a| a.public)
    }
    fn action_info(&self, action: impl Into<Atom>) -> Option<&'static ActionInfo> {
        self.def().action_infos.get(&action.into())
    }
    /// The names an action takes as input: arguments and accepted attributes.
    pub fn action_inputs(&self, action: impl Into<Atom>) -> &'static [Atom] {
        self.action_info(action).map(|info| &info.inputs[..]).unwrap_or_default()
    }
    pub fn is_action_input(&self, action: impl Into<Atom>, input: &str) -> bool {
        self.action_inputs(action).iter().any(|name| name.as_str() == input)
    }
    /// The accepted attributes that an action requires a value for.
    pub fn action_attributes_to_require(
        &self,
        action: impl Into<Atom>,
    ) -> &'static [Arc<Attribute>] {
        self.action_info(action).map(|info| &info.attributes_to_require[..]).unwrap_or_default()
    }
    /// The attributes that the data layer has to return from a create, update or destroy action.
    pub fn action_select(&self, action: impl Into<Atom>) -> Option<&'static [Atom]> {
        self.action_info(action).and_then(|info| info.select.as_deref())
    }
    /// The changes of an action, starting with the global ones.
    pub fn action_changes(&self, action: &'static Action) -> Vec<&'static ChangeDef> {
        let global = self.changes(action.type_);
        global.chain(action.changes()).collect()
    }
    /// The types of the configured default actions.
    pub fn default_actions(&self) -> &'static [DefaultAction] {
        &self.def().dsl.default_actions
    }
    pub fn pipelines(&self) -> &'static [Pipeline] {
        &self.def().dsl.pipelines
    }
    pub fn pipeline(&self, name: impl Into<Atom>) -> Option<&'static Pipeline> {
        let name = name.into();
        self.pipelines().iter().find(|p| p.name == name)
    }
    /// Global changes for an action type.
    pub fn changes(&self, type_: ActionType) -> impl Iterator<Item = &'static ChangeDef> + use<> {
        self.def().dsl.changes.iter().filter(move |c| c.on.contains(&type_))
    }
    /// Global validations for an action type.
    pub fn validations(
        &self,
        type_: ActionType,
    ) -> impl Iterator<Item = &'static ValidationDef> + use<> {
        self.def().dsl.validations.iter().filter(move |c| c.on.contains(&type_))
    }
    /// Global preparations for an action type (read or generic).
    pub fn preparations(
        &self,
        type_: ActionType,
    ) -> impl Iterator<Item = &'static PreparationDef> + use<> {
        self.def().dsl.preparations.iter().filter(move |c| c.on.contains(&type_))
    }

    // Identities
    pub fn identities(&self) -> &'static [Identity] {
        &self.def().dsl.identities
    }
    pub fn identity(&self, name: impl Into<Atom>) -> Option<&'static Identity> {
        let name = name.into();
        self.identities().iter().find(|i| i.name == name)
    }

    // Configuration
    pub fn domain(&self) -> Option<Domain> {
        self.dsl.domain.map(|d| d.get())
    }
    /// The data layer. Resources without one use [`crate::data_layer::simple::Simple`].
    pub fn data_layer(&self) -> &'static dyn DataLayer {
        self.dsl.data_layer.unwrap_or(&crate::data_layer::simple::Simple)
    }
    pub fn authorizers(&self) -> &'static [&'static dyn crate::authorizer::Authorizer] {
        &self.def().dsl.authorizers
    }
    /// Everything that receives the notifications of all actions.
    pub fn notifiers(&self) -> Vec<&'static dyn crate::notifier::Notifier> {
        self.dsl.notifiers.iter().chain(&self.dsl.simple_notifiers).copied().collect()
    }
    pub fn interfaces(&self) -> &'static [Interface] {
        &self.def().dsl.interfaces
    }
    pub fn interface(&self, name: impl Into<Atom>) -> Option<&'static Interface> {
        let name = name.into();
        self.interfaces().iter().find(|i| i.name == name)
    }
    pub fn calculation_interfaces(&self) -> &'static [CalculationInterface] {
        &self.def().dsl.calculation_interfaces
    }
    pub fn calculation_interface(
        &self,
        name: impl Into<Atom>,
    ) -> Option<&'static CalculationInterface> {
        let name = name.into();
        self.calculation_interfaces().iter().find(|i| i.name == name)
    }
    /// The namespace of code interfaces that do not have their own.
    pub fn code_interface_namespace(&self) -> Option<Atom> {
        self.dsl.code_interface_namespace
    }
    /// Whether the functions of the code interface are defined.
    pub fn define_interface(&self) -> bool {
        self.dsl.define_interface
    }
    /// The domain that code interfaces of the resource use.
    pub fn code_interface_domain(&self) -> Option<Domain> {
        self.dsl.code_interface_domain.map(|d| d.get())
    }
    pub fn is_embedded(&self) -> bool {
        self.dsl.embedded
    }
    pub fn description(&self) -> Option<&'static str> {
        self.def().dsl.description.as_deref()
    }
    /// The configured short name, or the snake cased last segment of the name.
    pub fn short_name(&self) -> Atom {
        self.dsl.short_name.unwrap_or_else(|| default_short_name(self.name()))
    }
    pub fn plural_name(&self) -> Option<Atom> {
        self.dsl.plural_name
    }
    pub fn trace_name(&self) -> String {
        self.dsl.trace_name.clone().unwrap_or_else(|| self.short_name().to_string())
    }
    pub fn base_filter(&self) -> Option<&'static crate::Expr> {
        self.def().dsl.base_filter.as_ref()
    }
    pub fn default_context(&self) -> &'static crate::Map {
        &self.def().dsl.default_context
    }

    // Extensions
    /// The extensions in use, including the ones of the data layer, authorizers and notifiers.
    pub fn extensions(&self) -> Vec<&'static dyn Extension> {
        let dsl = &self.def().dsl;
        let notifiers = dsl.notifiers.iter().chain(&dsl.simple_notifiers);
        crate::domain::info::unique_extensions(
            (self.data_layer().extension().into_iter())
                .chain(self.authorizers().iter().filter_map(|authorizer| authorizer.extension()))
                .chain(notifiers.filter_map(|notifier| notifier.extension()))
                .chain(dsl.extensions.iter().copied()),
        )
    }
    /// A section of the data layer or an extension.
    pub fn section(&self, name: impl Into<Atom>) -> Option<&'static DslSection> {
        self.def().dsl.section(name)
    }
    /// An option of a section of the data layer or an extension.
    pub fn section_option(
        &self,
        section: impl Into<Atom>,
        option: impl Into<Atom>,
    ) -> Option<&'static Value> {
        self.def().dsl.section_option(section, option)
    }
    /// Something that a transformer of an extension put in `persisted`.
    pub fn persisted(&self, name: &str) -> Option<&'static Value> {
        self.def().dsl.persisted.get(name)
    }

    // Multitenancy
    pub fn multitenancy(&self) -> Option<&'static Multitenancy> {
        self.def().dsl.multitenancy.as_ref()
    }
    pub fn multitenancy_strategy(&self) -> Option<MultitenancyStrategy> {
        self.multitenancy().map(|m| m.strategy)
    }
    pub fn multitenancy_attribute(&self) -> Option<Atom> {
        self.multitenancy().and_then(|m| m.attribute)
    }
    /// Whether the resource works without a tenant.
    pub fn multitenancy_global(&self) -> bool {
        self.multitenancy().is_some_and(|m| m.global)
    }
    /// Converts a tenant to the value of the multitenancy attribute.
    pub fn parse_tenant_attribute(&self, tenant: &Value) -> Value {
        match self.multitenancy().and_then(|m| m.parse_attribute.as_ref()) {
            Some(f) => f(tenant),
            None => tenant.clone(),
        }
    }
    /// Converts the value of the multitenancy attribute to a tenant.
    pub fn tenant_from_attribute(&self, value: &Value) -> Value {
        match self.multitenancy().and_then(|m| m.tenant_from_attribute.as_ref()) {
            Some(f) => f(value),
            None => value.clone(),
        }
    }

    // Temporal
    pub fn is_temporal(&self) -> bool {
        self.dsl.temporal.is_some()
    }
    pub fn temporal_attribute(&self) -> Option<Atom> {
        self.dsl.temporal.as_ref().map(|t| t.attribute)
    }
    /// The attribute that is stamped with the time a version was written.
    pub fn temporal_recorded_at(&self) -> Option<Atom> {
        self.dsl.temporal.as_ref().and_then(|t| t.recorded_at)
    }
    /// The period attribute.
    pub fn temporal_period(&self) -> Option<&'static Arc<Attribute>> {
        self.temporal_attribute().and_then(|name| self.attribute(name))
    }
    /// The type of the bounds of the period attribute, with its constraints.
    pub fn temporal_inner_type(&self) -> Option<(crate::TypeRef, Keyword)> {
        let period = self.temporal_period()?;
        period.type_.module()?.type_parameter(&period.constraints)
    }

    // Signals
    /// The signal modules that the actions emit to.
    pub fn signals_out(&self) -> Vec<crate::signals::SignalsRef> {
        let mut modules: Vec<crate::signals::SignalsRef> = vec![];
        for emit in self.actions().iter().flat_map(|a| &a.emits) {
            if !modules.contains(&emit.signal_module) {
                modules.push(emit.signal_module);
            }
        }
        modules
    }
    pub fn signal_listeners(&self) -> &'static [SignalListener] {
        &self.def().dsl.signal_listeners
    }
    pub fn signal_listener(&self, name: impl Into<Atom>) -> Option<&'static SignalListener> {
        let name = name.into();
        self.signal_listeners().iter().find(|l| l.name == name)
    }

    /// An [`InvalidDsl`](crate::ErrorKind::InvalidDsl) error for this resource.
    pub fn error(&self, path: &[&str], message: impl Into<String>) -> crate::AshError {
        crate::AshError::dsl(self.name(), path, message)
    }
}

/// `MyApp.Blog.UserProfile` becomes `user_profile`.
pub fn default_short_name(name: Atom) -> Atom {
    let last = name.as_str().rsplit(['.', ':']).next().unwrap_or(name.as_str());
    Atom::new(&underscore(last))
}
/// `Macro.underscore/1` for a single segment.
pub fn underscore(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::with_capacity(name.len() + 4);
    for (i, c) in chars.iter().enumerate() {
        if c.is_uppercase() && i > 0 {
            let previous = chars[i - 1];
            let next_is_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            if previous.is_lowercase()
                || previous.is_numeric()
                || (previous.is_uppercase() && next_is_lower)
            {
                out.push('_');
            }
        }
        out.extend(c.to_lowercase());
    }
    out
}
/// The destination of a relationship that goes through a path of other relationships.
pub(crate) fn through_destination(relationship: &Relationship) -> Option<Resource> {
    let path = relationship.through_path.as_deref()?;
    relationship.source().related(path)
}
