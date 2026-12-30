//! Completes single entities: resolves options whose default depends on other options, validates
//! the constraints of types, and casts default values.

use super::{auto_types, type_cycles};
use crate::error::TypeError;
use crate::resource::*;
use crate::types::{self, StorageStability};
use crate::{AshError, Atom, Keyword, Result, TypeRef, Value};
use std::collections::HashMap;

type Counts = HashMap<(&'static str, Atom, Atom), usize>;
/// Remembers how many entities of each name were completed, so that each one is completed once.
#[derive(Default)]
pub(super) struct Completed {
    completed: Counts,
    /// The ones that this pass came across.
    found: Counts,
}

impl Completed {
    fn is_new(&mut self, kind: &'static str, owner: Atom, name: Atom) -> bool {
        let found = self.found.entry((kind, owner, name)).or_default();
        *found += 1;
        let completed = self.completed.entry((kind, owner, name)).or_default();
        let is_new = *found > *completed;
        *completed = (*completed).max(*found);
        is_new
    }

    pub fn complete(&mut self, dsl: &mut ResourceDsl) -> Result<()> {
        self.found.clear();
        let module = dsl.name;
        for attribute in &mut dsl.attributes {
            if self.is_new("attribute", module, attribute.name) {
                complete_attribute(module, attribute)?;
            }
        }
        for relationship in &mut dsl.relationships {
            if self.is_new("relationship", module, relationship.name) {
                complete_relationship(relationship);
            }
        }
        for calculation in &mut dsl.calculations {
            let name = calculation.name;
            if self.is_new("calculation", module, name) && !auto_types::is_auto(&calculation.type_)
            {
                let path = ["calculations", "calculate", &name];
                complete_type(module, &path, &calculation.type_, &mut calculation.constraints)?;
            }
            for argument in &mut calculation.arguments {
                let argument_name = argument.name;
                if self.is_new("calculation argument", name, argument_name) {
                    let path = ["calculations", "calculate", &name, "argument", &argument_name];
                    complete_argument(module, &path, argument)?;
                }
            }
        }
        for action in &mut dsl.actions {
            self.complete_action(module, action)?;
        }
        for interface in &mut dsl.interfaces {
            self.complete_interface(module, "code_interface", interface)?;
        }
        for interface in &mut dsl.calculation_interfaces {
            self.complete_calculation_interface(module, "code_interface", interface)?;
        }
        Ok(())
    }

    fn complete_action(&mut self, module: Atom, action: &mut Action) -> Result<()> {
        let name = action.name;
        let type_ = action.type_.as_str();
        for argument in &mut action.arguments {
            let argument_name = argument.name;
            if self.is_new("argument", name, argument_name) && !auto_types::is_auto(&argument.type_)
            {
                let path = ["actions", type_, &name, "argument", &argument_name];
                complete_argument(module, &path, argument)?;
            }
        }
        for metadata in &mut action.metadata {
            if self.is_new("metadata", name, metadata.name) {
                let path = ["actions", type_, &name, "metadata", &metadata.name];
                complete_type(module, &path, &metadata.type_, &mut metadata.constraints)?;
                cast_default(
                    module,
                    &path,
                    &metadata.type_,
                    &metadata.constraints,
                    &mut metadata.default,
                )?;
            }
        }
        if !self.is_new("action", module, name) {
            return Ok(());
        }
        if let Some(returns) = &action.returns {
            let path = ["actions", type_, &name];
            complete_type(module, &path, returns, &mut action.constraints)?;
        }
        check_positive(module, &["actions", type_, &name], "timeout", action.timeout)?;
        if let Some(pagination) = &action.pagination {
            let path = ["actions", type_, &name, "pagination"];
            if !pagination.keyset && !pagination.offset {
                return Err(AshError::dsl(module, &path, "Must enable `keyset?` or `offset?`"));
            }
            check_positive(module, &path, "default_limit", pagination.default_limit)?;
            check_positive(module, &path, "max_page_size", pagination.max_page_size)?;
        }
        if action.manual.is_some() {
            action.require_atomic = false;
        }
        Ok(())
    }

    pub fn complete_interface(
        &mut self,
        module: Atom,
        section: &str,
        interface: &mut Interface,
    ) -> Result<()> {
        if !interface.get_by.is_empty() || interface.get_by_identity.is_some() {
            interface.get = true;
        }
        if interface.get {
            interface.require_reference = false;
        }
        let path = [section, "define", &interface.name];
        self.complete_custom_inputs(module, &path, interface.name, &mut interface.custom_inputs)
    }

    pub fn complete_calculation_interface(
        &mut self,
        module: Atom,
        section: &str,
        interface: &mut CalculationInterface,
    ) -> Result<()> {
        let path = [section, "define_calculation", &interface.name];
        self.complete_custom_inputs(module, &path, interface.name, &mut interface.custom_inputs)
    }

    fn complete_custom_inputs(
        &mut self,
        module: Atom,
        path: &[&str],
        interface: Atom,
        inputs: &mut [CustomInput],
    ) -> Result<()> {
        for input in inputs {
            let argument = &mut input.argument;
            if self.is_new("custom input", interface, argument.name) {
                let name = argument.name;
                complete_argument(module, &[path, &["custom_input", &name]].concat(), argument)?;
            }
        }
        Ok(())
    }
}

fn check_positive<T: PartialEq + From<u8>>(
    module: Atom,
    path: &[&str],
    option: &str,
    value: Option<T>,
) -> Result<()> {
    if value != Some(T::from(0)) {
        return Ok(());
    }
    let message = format!("invalid value for :{option} option: expected positive integer, got: 0");
    Err(AshError::dsl(module, path, message))
}

/// Checks that global changes and preparations only run on types of actions that have them.
pub(super) fn check_action_types(dsl: &mut ResourceDsl) -> Result<()> {
    use ActionType::{Action, Create, Destroy, Read, Update};
    let changes = dsl.changes.iter().map(|c| ("changes", &c.on, &[Create, Update, Destroy][..]));
    let preparations =
        dsl.preparations.iter().map(|p| ("preparations", &p.on, &[Read, Action][..]));
    for (section, on, allowed) in changes.chain(preparations) {
        if let Some(type_) = on.iter().find(|type_| !allowed.contains(type_)) {
            let allowed: Vec<Atom> = allowed.iter().map(ActionType::as_atom).collect();
            return Err(dsl.error(
                &[section],
                format!(
                    "invalid value for :on option: expected one of {allowed:?}, got: {:?}",
                    type_.as_atom()
                ),
            ));
        }
    }
    let invalid =
        |a: &&AggregateDef| !matches!(a.multitenancy, None | Some(MultitenancyMode::Bypass));
    if let Some(aggregate) = dsl.aggregates.iter().find(invalid) {
        return Err(dsl.error(
            &["aggregates", aggregate.kind.as_str(), &aggregate.name],
            "invalid value for :multitenancy option: expected one of [:bypass]",
        ));
    }
    Ok(())
}

fn complete_attribute(module: Atom, attribute: &mut Attribute) -> Result<()> {
    let name = attribute.name;
    let path = ["attributes", "attribute", &name];
    let type_ = &attribute.type_;
    complete_type(module, &path, type_, &mut attribute.constraints)?;
    cast_default(module, &path, type_, &attribute.constraints, &mut attribute.default)?;
    cast_default(module, &path, type_, &attribute.constraints, &mut attribute.update_default)?;
    // The stability of embedded resources depends on another definition: `Resource::sortable`
    // looks at them.
    if !types::embedded(type_)
        && types::storage_stability(type_, &attribute.constraints) != StorageStability::Stable
    {
        attribute.sortable = false;
    }
    Ok(())
}

fn complete_argument(module: Atom, path: &[&str], argument: &mut Argument) -> Result<()> {
    let type_ = &argument.type_;
    complete_type(module, path, type_, &mut argument.constraints)?;
    cast_default(module, path, type_, &argument.constraints, &mut argument.default)
}

fn complete_type(
    module: Atom,
    path: &[&str],
    type_: &TypeRef,
    constraints: &mut Keyword,
) -> Result<()> {
    if let Err(message) = type_cycles::detect(type_, constraints) {
        return Err(AshError::dsl(module, path, message));
    }
    match types::init(type_, std::mem::take(constraints)) {
        Ok(completed) => {
            *constraints = completed;
            Ok(())
        }
        Err(error) => Err(AshError::dsl(module, path, error.message_text())),
    }
}

/// Casts a static default. A `nil` default is no default.
fn cast_default(
    module: Atom,
    path: &[&str],
    type_: &TypeRef,
    constraints: &Keyword,
    default: &mut Option<DefaultValue>,
) -> Result<()> {
    let value = match default {
        Some(DefaultValue::Value(Value::Nil)) => {
            *default = None;
            return Ok(());
        }
        // Casting to an embedded resource runs one of its actions, which has to wait until the
        // definition is used.
        Some(DefaultValue::Value(_)) if types::embedded(type_) => return Ok(()),
        Some(DefaultValue::Value(value)) => value,
        _ => return Ok(()),
    };
    let reason = match types::cast_input(type_, value.clone(), constraints) {
        Ok(cast) => {
            *value = cast;
            return Ok(());
        }
        Err(error) => inspect_error(error),
    };
    Err(AshError::dsl(module, path, format!("Could not cast {value:?} to {type_:?}: {reason}")))
}

/// The way the original shows the error of a type: its message, or `[message: "..", max: 3]`.
fn inspect_error(error: TypeError) -> String {
    let errors: Vec<Value> = (error.into_details().into_iter())
        .map(|detail| match detail {
            Err(error) => Value::from(error.message_text()),
            Ok(detail) => {
                let mut keyword = Keyword::new().with("message", detail.message.to_string());
                keyword.0.extend(detail.vars);
                match keyword.len() {
                    1 => keyword.fetch("message"),
                    _ => Value::keyword(keyword),
                }
            }
        })
        .collect();
    match &errors[..] {
        [error] if !matches!(error, Value::Keyword(error) if error.has_key("index")) => {
            format!("{error:?}")
        }
        _ => format!("{:?}", Value::from(errors)),
    }
}

fn complete_relationship(relationship: &mut Relationship) {
    let name = relationship.name;
    let id = Atom::new("id");
    match relationship.type_ {
        RelationshipType::BelongsTo => {
            relationship.source_attribute.get_or_insert_with(|| Atom::new(&format!("{name}_id")));
            relationship.destination_attribute.get_or_insert(id);
            relationship.attribute_public.get_or_insert(relationship.public);
            relationship.attribute_writable.get_or_insert(relationship.writable);
        }
        RelationshipType::HasOne | RelationshipType::HasMany => {
            relationship.source_attribute.get_or_insert(id);
            relationship.no_attributes |= relationship.manual.is_some();
            if relationship.type_ == RelationshipType::HasOne {
                relationship.from_many |=
                    relationship.sort.is_some() || relationship.offset.is_some();
            }
        }
        RelationshipType::ManyToMany => {
            relationship.source_attribute.get_or_insert(id);
            relationship.destination_attribute.get_or_insert(id);
            relationship
                .join_relationship
                .get_or_insert_with(|| Atom::new(&format!("{name}_join_assoc")));
        }
    }
}
