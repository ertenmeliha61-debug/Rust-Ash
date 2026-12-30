//! Lookup of types by name.

use super::{Type, TypeRef, builtin, composite};
use crate::{Atom, config};
use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::LazyLock;

/// Implemented by everything that can be named as a type in the DSLs: unit structs that implement
/// [`Type`], enums, new types, typed structs, and embedded resources.
pub trait AsType {
    fn type_ref() -> TypeRef;
}

/// A built in type with its short name.
pub(crate) type BuiltinType = (&'static str, &'static dyn Type);

/// The built in types by short name and by full name. Does not depend on the configuration, whose
/// defaults contain types.
static BUILTIN: LazyLock<HashMap<Atom, &'static BuiltinType>> = LazyLock::new(|| {
    builtin_types()
        .flat_map(|entry| [(Atom::new(entry.0), entry), (entry.1.name(), entry)])
        .collect()
});
static REGISTERED: LazyLock<RwLock<HashMap<Atom, TypeRef>>> = LazyLock::new(Default::default);

fn builtin_types() -> impl Iterator<Item = &'static BuiltinType> {
    composite::TYPES.iter().chain(builtin::TYPES)
}

/// Finds a type by short name (`string`), configured custom name, or full name
/// (`Ash.Type.String`). Arrays can be written as `{:array, name}`.
pub fn get_type(name: &str) -> Option<TypeRef> {
    if let Some((_, type_)) = BUILTIN.get(name) {
        return Some(TypeRef::Module(*type_));
    }
    if name == "auto" {
        return Some(crate::resource::transformers::AutoType.into());
    }
    if let Some(type_) = REGISTERED.read().get(name) {
        return Some(type_.clone());
    }
    if let Some(inner) = name.strip_prefix("{:array, ").and_then(|n| n.strip_suffix('}')) {
        return get_type(inner.trim_start_matches(':')).map(TypeRef::array);
    }
    config::get()
        .custom_types
        .iter()
        .find(|(short, type_)| short.as_str() == name || type_.name().as_str() == name)
        .map(|(_, type_)| type_.clone())
}
/// [`get_type`] that panics with the list of valid names when there is no such type.
pub fn get_type_or_panic(name: &str) -> TypeRef {
    get_type(name).unwrap_or_else(|| {
        let names: Vec<String> = short_names()
            .iter()
            .map(|(short, type_)| format!("  {short:?} -> {}", type_.name()))
            .collect();
        panic!(
            "`{name}` is not a valid type.\n\nValid types include any custom types, or the \
             following short codes (alongside the types they map to):\n\n{}",
            names.join("\n")
        )
    })
}
/// Makes a type available to [`get_type`] by its full name. Types defined by macros register
/// themselves.
pub fn register(type_: TypeRef) {
    REGISTERED.write().insert(type_.name(), type_);
}
/// Whether the type is one of the types that come with Ash.
pub fn is_builtin(type_: &TypeRef) -> bool {
    type_.module().is_some_and(|module| BUILTIN.contains_key(&module.name()))
}
/// The short name of a built in or custom type.
pub fn short_name(type_: &dyn Type) -> Option<Atom> {
    let name = type_.name();
    if let Some((short, _)) = BUILTIN.get(&name) {
        return Some(Atom::new(short));
    }
    config::get()
        .custom_types
        .iter()
        .find(|(_, custom)| custom.module().is_some_and(|module| module.name() == name))
        .map(|(short, _)| *short)
}
/// The short names of the custom and built in types, with their types.
pub fn short_names() -> Vec<(Atom, TypeRef)> {
    let builtin = builtin_types().map(|(short, type_)| (Atom::new(short), TypeRef::Module(*type_)));
    config::get().custom_types.iter().cloned().chain(builtin).collect()
}
