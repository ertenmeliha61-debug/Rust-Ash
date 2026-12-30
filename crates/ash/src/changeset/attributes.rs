//! Changing attributes, and setting arguments.

use super::errors::InputKind;
use super::*;
use crate::ErrorKind;
use crate::config::{self, LogLevel};
use crate::error::{TypeError, jaro_distance};
use crate::resource::{Argument, Attribute};
use crate::types;
use crate::value::RecordState;

/// How an attribute is changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ChangeMode {
    /// Ignore that the attribute is not writable.
    pub force: bool,
    /// Remember the cast value, also when it is equal to the current one or invalid.
    pub store_casted: bool,
}

impl Changeset {
    // Attributes
    /// Casts and sets an attribute. An error when it is not writable.
    ///
    /// Setting an attribute to its current value is not a change. Use this before building the
    /// changeset for an action, and [`Changeset::force_change_attribute`] in changes and hooks.
    pub fn change_attribute(self, attribute: impl Into<Atom>, value: impl Into<Value>) -> Self {
        self.warn_already_validated("change_attribute", Some("force_change_attribute"));
        self.do_change_attribute(attribute.into(), value.into(), ChangeMode::default())
    }
    /// [`Changeset::change_attribute`] for each entry of a map.
    pub fn change_attributes(self, changes: impl Into<Map>) -> Self {
        self.warn_already_validated("change_attributes", Some("force_change_attributes"));
        named(changes.into()).fold(self, |changeset, (name, value)| {
            changeset.do_change_attribute(name, value, ChangeMode::default())
        })
    }
    /// Sets an attribute unless it is already changing.
    pub fn change_new_attribute(self, attribute: impl Into<Atom>, value: impl Into<Value>) -> Self {
        let value = value.into();
        self.change_new_attribute_lazy(attribute, || value)
    }
    /// [`Changeset::change_new_attribute`] with a function that is only called when it is needed.
    pub fn change_new_attribute_lazy<V: Into<Value>>(
        self,
        attribute: impl Into<Atom>,
        f: impl FnOnce() -> V,
    ) -> Self {
        self.warn_already_validated("change_new_attribute", Some("force_change_new_attribute"));
        let attribute = attribute.into();
        if self.changing_attribute(attribute) {
            self
        } else {
            self.do_change_attribute(attribute, f().into(), ChangeMode::default())
        }
    }
    /// Sets an attribute and marks it as set by a default.
    pub fn change_default_attribute(
        self,
        attribute: impl Into<Atom>,
        value: impl Into<Value>,
    ) -> Self {
        self.warn_already_validated("change_default_attribute", None);
        let attribute = attribute.into();
        let known = self.resource.attribute(attribute).is_some();
        let changeset = self.do_change_attribute(attribute, value.into(), ChangeMode::default());
        if known { changeset.mark_default(attribute) } else { changeset }
    }
    /// Sets an attribute without checking that it is writable. Can be used in changes and hooks.
    pub fn force_change_attribute(
        self,
        attribute: impl Into<Atom>,
        value: impl Into<Value>,
    ) -> Self {
        let mode = ChangeMode { force: true, store_casted: false };
        self.do_change_attribute(attribute.into(), value.into(), mode)
    }
    /// [`Changeset::force_change_attribute`] for each entry of a map.
    pub fn force_change_attributes(self, changes: impl Into<Map>) -> Self {
        named(changes.into())
            .fold(self, |changeset, (name, value)| changeset.force_change_attribute(name, value))
    }
    /// [`Changeset::force_change_attribute`] unless the attribute is already changing.
    pub fn force_change_new_attribute(
        self,
        attribute: impl Into<Atom>,
        value: impl Into<Value>,
    ) -> Self {
        let value = value.into();
        self.force_change_new_attribute_lazy(attribute, || value)
    }
    /// [`Changeset::force_change_new_attribute`] with a function that is only called when it is needed.
    pub fn force_change_new_attribute_lazy<V: Into<Value>>(
        self,
        attribute: impl Into<Atom>,
        f: impl FnOnce() -> V,
    ) -> Self {
        let attribute = attribute.into();
        if self.changing_attribute(attribute) {
            self
        } else {
            self.force_change_attribute(attribute, f())
        }
    }
    /// Applies a function to the new value of an attribute, if it changes.
    pub fn update_change<V: Into<Value>>(
        self,
        attribute: impl Into<Atom>,
        f: impl FnOnce(Value) -> V,
    ) -> Self {
        let attribute = attribute.into();
        match self.fetch_change(attribute) {
            Some(value) => self.force_change_attribute(attribute, f(value)),
            None => self,
        }
    }
    /// Forgets the change of an attribute or relationship.
    pub fn clear_change(mut self, field: impl Into<Atom>) -> Self {
        let field = field.into();
        if self.resource.attribute(field).is_some() {
            self.attributes.shift_remove(&field);
            self.atomics.retain(|(name, _)| *name != field);
        } else if self.resource.relationship(field).is_some() {
            self.relationships.shift_remove(&field);
        }
        self
    }

    pub(super) fn do_change_attribute(self, name: Atom, value: Value, mode: ChangeMode) -> Self {
        let Some(attribute) = self.resource.attribute(name) else {
            let error = AshError::new(ErrorKind::NoSuchAttribute)
                .resource(self.resource)
                .with("attribute", name);
            return self.add_error(error);
        };
        if !attribute.writable && !mode.force {
            let error = "Attribute is not writable";
            return self.add_invalid_errors(InputKind::Attribute, name, &value, error);
        }
        let mut last_value = types::handle_indexed_maps(&attribute.type_, value.clone());
        match self.cast_attribute(attribute, &mut last_value) {
            Err(error) => {
                let mut changeset =
                    self.add_invalid_errors(InputKind::Attribute, name, &value, error);
                if mode.store_casted {
                    changeset.casted_attributes.put(name, last_value);
                }
                changeset
            }
            Ok(casted) => self.put_attribute(attribute, casted, mode),
        }
    }
    /// Runs all steps from the input to the value of the attribute. `last_value` is the result of
    /// the last step that worked.
    fn cast_attribute(
        &self,
        attribute: &Attribute,
        last_value: &mut Value,
    ) -> std::result::Result<Value, TypeError> {
        let type_ = &attribute.type_;
        let constraints = types::include_source(type_, &attribute.constraints, self);
        let old = (self.action_type != ActionType::Create)
            .then(|| self.fetch_data(attribute.name).unwrap_or(Value::Nil));
        if let Some(old) = &old {
            *last_value = types::prepare_change(type_, old, last_value.clone(), &constraints)?;
        }
        *last_value = types::cast_input(type_, last_value.clone(), &constraints)?;
        if let Some(old) = &old {
            *last_value = types::handle_change(type_, old, last_value.clone(), &constraints)?;
        }
        *last_value = types::apply_constraints(type_, last_value.clone(), &constraints)?;
        Ok(last_value.clone())
    }
    /// Stores a cast value, unless the record already has it.
    fn put_attribute(mut self, attribute: &Attribute, casted: Value, mode: ChangeMode) -> Self {
        let name = attribute.name;
        // The current value, if it is known.
        let current = match &self.data {
            _ if self.action_type == ActionType::Create => None,
            ChangesetData::NotAvailable => None,
            ChangesetData::Record(record) if mode.force && record.state == RecordState::Built => {
                None
            }
            ChangesetData::Record(record) => match record.value(name) {
                Value::ForbiddenField(_) | Value::NotLoaded(_) if mode.force => None,
                Value::ForbiddenField(_) | Value::NotLoaded(_) => Some(Value::Nil),
                value => Some(value),
            },
        };
        let unchanged = current.is_some_and(|current| {
            (current.is_nil() && casted.is_nil())
                || types::equal(&attribute.type_, &casted, &current, &attribute.constraints)
        });
        self.defaults.retain(|default| *default != name);
        if mode.store_casted {
            self.casted_attributes.put(name, casted.clone());
        }
        if mode.force && self.phase == Phase::Pending {
            self.attribute_changes.insert(name, casted.clone());
        }
        if unchanged {
            self.attributes.shift_remove(&name);
        } else {
            self.attributes.insert(name, casted);
        }
        self
    }
    pub(super) fn mark_default(mut self, attribute: Atom) -> Self {
        if !self.defaults.contains(&attribute) {
            self.defaults.push(attribute);
        }
        self
    }

    // Arguments
    /// Casts and sets an argument. Set arguments before building the changeset for an action.
    pub fn set_argument(self, argument: impl Into<Atom>, value: impl Into<Value>) -> Self {
        self.warn_already_validated("set_argument", Some("force_set_argument"));
        self.do_set_argument(argument.into(), value.into(), false)
    }
    /// [`Changeset::set_argument`] for each entry of a map.
    pub fn set_arguments(self, arguments: impl Into<Map>) -> Self {
        named(arguments.into())
            .fold(self, |changeset, (name, value)| changeset.set_argument(name, value))
    }
    /// Sets an argument that is not public. Unknown arguments are ignored.
    pub fn set_private_argument(self, argument: impl Into<Atom>, value: impl Into<Value>) -> Self {
        self.do_set_private_argument(
            argument.into(),
            value.into(),
            "can't set public arguments with set_private_argument/3",
        )
    }
    pub(crate) fn set_private_arguments_for_action(self, arguments: Option<&Map>) -> Self {
        let Some(arguments) = arguments else {
            return self;
        };
        named(arguments.clone()).fold(self, |changeset, (name, value)| {
            let message = "can't set public arguments using the private_arguments option.";
            changeset.do_set_private_argument(name, value, message)
        })
    }
    fn do_set_private_argument(self, name: Atom, value: Value, message: &str) -> Self {
        match self.action.as_ref().and_then(|action| action.argument(name)) {
            None => self,
            Some(argument) if argument.public => {
                self.add_invalid_errors(InputKind::Argument, name, &value, message)
            }
            Some(_) => self.set_argument(name, value),
        }
    }
    /// Sets an argument after the action was validated, for use in changes and hooks.
    pub fn force_set_argument(self, argument: impl Into<Atom>, value: impl Into<Value>) -> Self {
        self.do_set_argument(argument.into(), value.into(), false)
    }
    /// [`Changeset::force_set_argument`] for each entry of a map.
    pub fn force_set_arguments(self, arguments: impl Into<Map>) -> Self {
        named(arguments.into())
            .fold(self, |changeset, (name, value)| changeset.force_set_argument(name, value))
    }
    /// Removes an argument, as if it was not given.
    pub fn delete_argument(self, argument: impl Into<Atom>) -> Self {
        self.warn_already_validated("delete_argument", None);
        self.force_delete_argument(argument)
    }
    /// Removes an argument after the action was validated.
    pub fn force_delete_argument(mut self, argument: impl Into<Atom>) -> Self {
        self.arguments.shift_remove(&argument.into());
        self
    }

    pub(super) fn do_set_argument(mut self, name: Atom, value: Value, store_casted: bool) -> Self {
        let Some(action) = self.action.clone() else {
            if store_casted {
                self.casted_arguments.put(name, value.clone());
            }
            self.arguments.insert(name, value);
            return self;
        };
        let Some(argument) = action.argument(name) else {
            let error = self.no_such_input(&action, &Value::Atom(name));
            return self.add_error(error);
        };
        let mut casted = None;
        let list = types::handle_indexed_maps(&argument.type_, value.clone());
        match self.cast_argument(argument, list, &mut casted) {
            Ok(value) => {
                if store_casted {
                    self.casted_arguments.put(name, value.clone());
                }
                self.arguments.insert(name, value);
                self
            }
            Err(error) => {
                let mut changeset =
                    self.add_invalid_errors(InputKind::Argument, name, &value, error);
                if let Some(casted) = casted
                    && store_casted
                {
                    changeset.casted_arguments.put(name, casted);
                }
                changeset
            }
        }
    }
    fn cast_argument(
        &self,
        argument: &Argument,
        value: Value,
        casted: &mut Option<Value>,
    ) -> std::result::Result<Value, TypeError> {
        let constraints = types::include_source(&argument.type_, &argument.constraints, self);
        let value = types::cast_input(&argument.type_, value, &constraints)?;
        *casted = Some(value.clone());
        types::apply_constraints(&argument.type_, value, &constraints)
    }

    /// The error for input that the action does not accept.
    pub(super) fn no_such_input(&self, action: &Action, input: &Value) -> AshError {
        let inputs = self.resource.action_inputs(action.name);
        no_such_input(self.resource, action, input, inputs)
    }

    /// Changes after the action was validated are not validated any more.
    fn warn_already_validated(&self, function: &str, alternative: Option<&str>) {
        let Some(action) = self.validated_for_action else {
            return;
        };
        config::log_with(LogLevel::Warn, || {
            let advice = match alternative {
                Some(alternative) => format!(
                    "For safety, we prevent any changes after that point because they will bypass \
validations or other action logic.. To proceed anyway,
you can use `{alternative}`. However, you should prefer a pattern like the below, which makes
any custom changes *before* calling the action."
                ),
                None => format!(
                    "For safety, we prevent any changes using `{function}` after that point \
because they will bypass validations or other action logic.
Instead, you should change or set this value before calling the action, like so:"
                ),
            };
            format!(
                "Changeset has already been validated for action {action:?}.

{advice}

  Changeset::new(resource)
      .{function}(...)
      .for_action(...)"
            )
        });
    }
}

/// The entries of a map whose keys are names.
pub(super) fn named(map: Map) -> impl Iterator<Item = (Atom, Value)> {
    map.into_iter().filter_map(|(name, value)| Some((Atom::new(name.as_text()?), value)))
}

/// The error for input that an action does not accept, with suggestions among the valid `inputs`.
/// Private arguments are not mentioned.
pub(crate) fn no_such_input(
    resource: Resource,
    action: &Action,
    input: &Value,
    inputs: &[Atom],
) -> AshError {
    let is_private = |name: &Atom| {
        action.argument(*name).is_some_and(|argument| !argument.public)
            && !action.accepted().contains(name)
    };
    let inputs: Vec<Atom> = inputs.iter().copied().filter(|name| !is_private(name)).collect();
    let text = input.to_string();
    let mut similar: Vec<(f64, Atom)> = inputs
        .iter()
        .map(|name| (jaro_distance(name, &text), *name))
        .filter(|(score, _)| *score >= 0.8)
        .collect();
    similar.sort_by(|(left, _), (right, _)| left.total_cmp(right));
    AshError::new(ErrorKind::NoSuchInput)
        .resource(resource)
        .with("action", action.name)
        .with("input", input.clone())
        .with("inputs", inputs)
        .with("did_you_mean", similar.into_iter().map(|(_, name)| name).collect::<Vec<_>>())
}

/// The values of a map whose keys are all integers, or strings of integers, in their order.
pub(super) fn indexed_values(map: &Map) -> Option<Vec<Value>> {
    if map.is_empty() {
        return None;
    }
    let mut items = map
        .iter()
        .map(|(key, value)| {
            let index = match key {
                Value::Int(index) => *index,
                Value::Str(index) => index.parse().ok()?,
                _ => return None,
            };
            Some((index, value.clone()))
        })
        .collect::<Option<Vec<(i128, Value)>>>()?;
    items.sort_by_key(|(index, _)| *index);
    Some(items.into_iter().map(|(_, value)| value).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_with_indexes_have_ordered_values() {
        let map = |entries: &[(&str, i64)]| -> Map {
            entries.iter().map(|(k, v)| (Value::str(k), Value::from(*v))).collect()
        };
        let entries = map(&[("10", 3), ("0", 1), ("2", 2)]);
        assert_eq!(indexed_values(&entries), Some(vec![1.into(), 2.into(), 3.into()]));
        assert_eq!(indexed_values(&map(&[("0", 1), ("a", 2)])), None);
        assert_eq!(indexed_values(&Map::new()), None);
    }
}
