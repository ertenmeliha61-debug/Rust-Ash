use super::*;
use crate::gettext::error_message;
use crate::types::registry;
use crate::types::{Atomic, ConstraintKind, ConstraintSpec};
use crate::value::FunctionValue;
use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::LazyLock;

/// `:term`: any value. Data layers must be able to store a [`Value`] as it is.
pub struct TermType;
/// `:function`: a [`FunctionValue`].
pub struct FunctionType;
/// `:module`: a type, resource or domain, or anything registered with [`register_module`]. Stored
/// by name.
pub struct ModuleType;

impl Type for TermType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.Term")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Custom(crate::atom!("term"))
    }
    fn matches_type(&self, _value: &Value, _constraints: &Keyword) -> bool {
        true
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn cast_stored(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        Ok(value)
    }
}

static FUNCTIONS: LazyLock<RwLock<HashMap<String, FunctionValue>>> =
    LazyLock::new(Default::default);

fn capture(name: &str, arity: usize) -> String {
    format!("&{name}/{arity}")
}
/// Makes a function known by name, so that `:function` attributes with the `mfa` constraint can
/// store a reference to it. Call it on startup, before stored functions are read.
pub fn register_function(function: FunctionValue) -> FunctionValue {
    let key = capture(&function.name, function.arity);
    FUNCTIONS.write().insert(key, function.clone());
    function
}

impl Type for FunctionType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.Function")
    }
    fn storage_type(&self, constraints: &Keyword) -> StorageType {
        if constraints.get_bool("mfa") == Some(true) {
            StorageType::String
        } else {
            StorageType::Custom(crate::atom!("term"))
        }
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        vec![
            ConstraintSpec::new(
                "mfa",
                ConstraintKind::Bool,
                "Restricts the value to functions that are known by name, see `register_function`. \
                 They are stored as a string, such as `\"&my_app.callback/2\"`. Other functions can \
                 only be kept by data layers that hold values in memory.",
            )
            .default(false),
            ConstraintSpec::new(
                "arity",
                ConstraintKind::PosInteger,
                "Enforces a specific arity on the provided function",
            ),
        ]
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        matches!(value, Value::Function(_))
    }
    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        let Value::Function(function) = &value else { return Ok(value) };
        if constraints.get_bool("mfa") == Some(true)
            && !FUNCTIONS.read().contains_key(&capture(&function.name, function.arity))
        {
            return Err("anonymous functions and closures cannot be stored; use a \
                        &Module.function/arity capture"
                .into());
        }
        match constraints.get_int("arity") {
            Some(arity) if arity != function.arity as i128 => Err(TypeError::detail(
                error_message("Expected a function of arity %{arity}"),
                crate::kw! { arity: arity },
            )),
            _ => Ok(value),
        }
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match value {
            Value::Function(_) => Ok(value),
            _ => Err(TypeError::Invalid),
        }
    }
    /// Reads by the shape of the value, so that the `mfa` constraint can be added later.
    fn cast_stored(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match &value {
            Value::Nil | Value::Function(_) => Ok(value),
            Value::Str(name) => {
                let function = FUNCTIONS.read().get(&**name).cloned();
                function.map(Value::Function).ok_or(TypeError::Invalid)
            }
            _ => Err(TypeError::Invalid),
        }
    }
    fn dump_to_native(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match &value {
            Value::Function(function) if constraints.get_bool("mfa") == Some(true) => {
                let name = capture(&function.name, function.arity);
                if FUNCTIONS.read().contains_key(&name) {
                    Ok(name.into())
                } else {
                    Err(TypeError::Invalid)
                }
            }
            Value::Nil | Value::Function(_) => Ok(value),
            _ => Err(TypeError::Invalid),
        }
    }
}

static MODULES: LazyLock<RwLock<HashMap<Atom, Vec<Atom>>>> = LazyLock::new(Default::default);

/// Makes a name a valid value of the `:module` type, along with the traits that it implements, which
/// are checked by the `behaviour` and `protocol` constraints.
pub fn register_module(name: impl Into<Atom>, implements: &[&str]) -> Value {
    let name = name.into();
    MODULES.write().insert(name, implements.iter().map(|name| Atom::new(name)).collect());
    Value::Atom(name)
}
/// Resolves the name of a type, resource, domain or registered module.
fn find_module(value: &Value) -> Option<Value> {
    use Value::*;
    match value {
        Type(_) | Resource(_) | Domain(_) => return Some(value.clone()),
        Atom(name) if MODULES.read().contains_key(name) => return Some(value.clone()),
        _ => {}
    }
    let name = value.as_text()?;
    if let Some(module) = crate::Atom::existing(name).filter(|n| MODULES.read().contains_key(n)) {
        return Some(Atom(module));
    }
    // A name can be the short name of a type, which is not a module.
    let type_ = registry::get_type(name).filter(|type_| type_.name() == name);
    let existing = crate::Atom::existing(name)?;
    crate::Resource::lookup(existing)
        .map(Resource)
        .or_else(|| crate::Domain::lookup(existing).map(Domain))
        .or_else(|| type_.map(Type))
}
fn implements(module: &Value, behaviour: Atom) -> bool {
    let behaviour = behaviour.as_str().trim_start_matches("Elixir.");
    match module {
        Value::Type(type_) => match behaviour {
            "Ash.Type" => true,
            "Ash.Type.Enum" => type_.module().is_some_and(|module| module.enum_type().is_some()),
            "Ash.Type.NewType" => type_.module().is_some_and(|module| module.new_type().is_some()),
            _ => false,
        },
        Value::Resource(resource) => {
            behaviour == "Ash.Resource" || behaviour == "Ash.Type" && resource.is_embedded()
        }
        Value::Domain(_) => behaviour == "Ash.Domain",
        Value::Atom(name) => {
            let modules = MODULES.read();
            modules.get(name).is_some_and(|all| all.iter().any(|name| *name == *behaviour))
        }
        _ => false,
    }
}

impl Type for ModuleType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.Module")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::String
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        vec![
            ConstraintSpec::new(
                "behaviour",
                ConstraintKind::Atom,
                "Allows constraining the module a one which implements a behaviour: `Ash.Type`, \
                 `Ash.Type.Enum`, `Ash.Type.NewType`, `Ash.Resource`, `Ash.Domain`, or one named in \
                 `register_module`.",
            ),
            ConstraintSpec::new(
                "protocol",
                ConstraintKind::Atom,
                "Allows constraining the module a one which implements a protocol",
            ),
        ]
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        is_atom(value)
    }
    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        let mut errors = vec![];
        for kind in ["behaviour", "protocol"] {
            let required = constraints.get(kind).and_then(Value::as_text).map(Atom::new);
            if let Some(required) = required.filter(|required| !implements(&value, *required)) {
                errors.push(detail(
                    &format!("module %{{module}} does not implement the %{{{kind}}} {kind}"),
                    crate::kw! { module: value.clone() }.with(kind, required),
                ));
            }
        }
        unless_errors(value, errors)
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match &value {
            Value::Nil => Ok(value),
            Value::Str(name) if name.is_empty() => Ok(Value::Nil),
            value => find_module(value).ok_or(TypeError::Invalid),
        }
    }
    fn casts_from_untrusted_embedded(&self) -> bool {
        true
    }
    fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_input(value, constraints)
    }
    fn cast_stored(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match &value {
            Value::Nil => Ok(value),
            value => find_module(value).ok_or(TypeError::Invalid),
        }
    }
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match value {
            Value::Nil => Ok(value),
            value if is_atom(&value) => {
                let text = match &value {
                    Value::Type(type_) => type_.name().to_string(),
                    Value::Resource(resource) => resource.name().to_string(),
                    Value::Domain(domain) => domain.name().to_string(),
                    value => value.to_string(),
                };
                Ok(text.into())
            }
            _ => Err(TypeError::Invalid),
        }
    }
    fn cast_atomic(&self, value: Expr, _constraints: &Keyword) -> TypeResult<Atomic> {
        Ok(Atomic::Atomic(value))
    }
}
