use super::*;
use crate::generator::Gen;
use crate::gettext::error_message;
use crate::types::{Atomic, ConstraintKind, ConstraintSpec};
use rand::seq::IndexedRandom;

/// `:atom`, stored as a string.
pub struct AtomType;

/// Strings become atoms only when the atom exists already, or with `unsafe_to_atom?`.
fn cast_text(text: &str, constraints: &Keyword) -> TypeResult {
    match text {
        "nil" => return Ok(Value::Nil),
        "true" => return Ok(Value::Bool(true)),
        "false" => return Ok(Value::Bool(false)),
        _ => {}
    }
    let atom = if constraints.get_bool("unsafe_to_atom?") == Some(true) {
        Some(Atom::new(text))
    } else {
        Atom::existing(text)
    };
    atom.map(Value::Atom).ok_or(TypeError::Invalid)
}

impl Type for AtomType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.Atom")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::String
    }
    fn acts_as(&self, _constraints: &Keyword) -> Option<TypeRef> {
        Some(StringType::type_ref())
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        vec![
            ConstraintSpec::new(
                "one_of",
                ConstraintKind::Any,
                "Allows constraining the value of an atom to a pre-defined list",
            ),
            ConstraintSpec::new(
                "unsafe_to_atom?",
                ConstraintKind::Bool,
                "Allows casting to atoms that don't yet exist in the system. Atoms are never \
                 freed, so do not use this for untrusted input.",
            )
            .default(false),
        ]
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        is_atom(value)
    }
    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        let Some(one_of) = constraints.get_list("one_of") else { return Ok(value) };
        if value.is_nil() || one_of.contains(&value) {
            return Ok(value);
        }
        let list: Vec<String> = one_of.iter().map(Value::to_string).collect();
        Err(TypeError::detail(
            error_message("atom must be one of %{atom_list}, got: %{value}"),
            crate::kw! { atom_list: list.join(", "), value: value },
        ))
    }
    fn cast_input(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match value {
            Value::Str(text) if text.is_empty() => Ok(Value::Nil),
            Value::Str(text) => cast_text(&text, constraints),
            value if is_atom(&value) => Ok(value),
            _ => Err(TypeError::Invalid),
        }
    }
    /// Strings stay strings, so that comparing with user input does not create atoms.
    fn coerce(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match value {
            Value::Str(_) => Ok(value),
            value if is_atom(&value) => Ok(value),
            _ => Err(TypeError::Invalid),
        }
    }
    fn casts_from_untrusted_embedded(&self) -> bool {
        true
    }
    fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.coerce(value, constraints)
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match value {
            Value::Str(text) => cast_text(&text, constraints),
            value if is_atom(&value) => Ok(value),
            _ => Err(TypeError::Invalid),
        }
    }
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match value {
            Value::Nil | Value::Str(_) => Ok(value),
            value if is_atom(&value) => Ok(Value::from(value.to_string())),
            _ => Err(TypeError::Invalid),
        }
    }
    fn cast_atomic(&self, value: Expr, _constraints: &Keyword) -> TypeResult<Atomic> {
        Ok(Atomic::Atomic(value))
    }
    fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        let values = match constraints.get_list("one_of") {
            Some(one_of) if !one_of.is_empty() => one_of.to_vec(),
            _ => ["example", "atom", "value"].map(Value::atom).to_vec(),
        };
        Some(Gen::new(move |rng| values.choose(rng).cloned().unwrap_or_default()))
    }
}
