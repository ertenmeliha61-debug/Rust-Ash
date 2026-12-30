//! The `precision` constraint of dates and times, and the types that fix it.

use super::*;
use crate::types::{ConstraintKind, ConstraintSpec};

pub(super) fn precision_spec() -> ConstraintSpec {
    let values = vec![Value::atom("microsecond"), Value::atom("second")];
    ConstraintSpec::new("precision", ConstraintKind::OneOf(values), "The precision of the values")
        .default(Value::atom("second"))
}
pub(super) fn has_microseconds(constraints: &Keyword) -> bool {
    constraints.get_atom("precision").is_some_and(|precision| precision == "microsecond")
}

/// Moves the precision to the front.
pub(super) fn init_precision(mut constraints: Keyword) -> Keyword {
    let precision = constraints.delete("precision").unwrap_or(Value::atom("second"));
    constraints.put_first("precision", precision);
    constraints
}

/// Defines a type that is another type with a fixed precision.
macro_rules! fixed_precision {
    ($(#[$doc:meta])* $type_:ident, $name:literal, $subtype:ident, $precision:literal, $acts_as:expr) => {
        $(#[$doc])*
        pub struct $type_;

        impl NewType for $type_ {
            fn subtype_of(&self) -> TypeRef {
                $subtype::type_ref()
            }
            fn subtype_constraints(&self) -> Keyword {
                crate::kw! { precision: crate::atom!($precision) }
            }
        }
        impl $type_ {
            fn with_precision(constraints: &Keyword) -> Keyword {
                constraints.clone().with("precision", crate::atom!($precision))
            }
        }
        impl Type for $type_ {
            fn name(&self) -> Atom {
                crate::atom!($name)
            }
            fn new_type(&self) -> Option<&dyn NewType> {
                Some(self)
            }
            fn referenced_types(&self, constraints: &Keyword) -> Vec<(TypeRef, Keyword, Value)> {
                let constraints = Self::with_precision(constraints);
                vec![($subtype::type_ref(), constraints, Value::atom("subtype_of"))]
            }
            fn constraints(&self) -> Vec<ConstraintSpec> {
                $subtype.constraints()
            }
            fn init(&self, constraints: Keyword) -> TypeResult<Keyword> {
                let specs = self.constraints();
                crate::types::new_type::validate_names(self.name(), &specs, &constraints)?;
                let constraints = Self::with_precision(&constraints);
                Ok(crate::types::init(&$subtype::type_ref(), constraints)?)
            }
            fn acts_as(&self, _constraints: &Keyword) -> Option<TypeRef> {
                $acts_as
            }
            fn storage_type(&self, constraints: &Keyword) -> StorageType {
                $subtype.storage_type(&Self::with_precision(constraints))
            }
            fn matches_type(&self, value: &Value, constraints: &Keyword) -> bool {
                $subtype.matches_type(value, &Self::with_precision(constraints))
            }
            fn cast_input(&self, value: Value, constraints: &Keyword) -> TypeResult {
                $subtype.cast_input(value, &Self::with_precision(constraints))
            }
            fn coerce(&self, value: Value, constraints: &Keyword) -> TypeResult {
                $subtype.coerce(value, &Self::with_precision(constraints))
            }
            fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
                $subtype.cast_stored(value, &Self::with_precision(constraints))
            }
            fn dump_to_native(&self, value: Value, constraints: &Keyword) -> TypeResult {
                $subtype.dump_to_native(value, &Self::with_precision(constraints))
            }
            fn dump_to_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
                $subtype.dump_to_embedded(value, &Self::with_precision(constraints))
            }
            fn casts_from_untrusted_embedded(&self) -> bool {
                true
            }
            fn cast_from_untrusted_embedded(
                &self,
                value: Value,
                constraints: &Keyword,
            ) -> TypeResult {
                self.cast_from_embedded(value, constraints)
            }
            fn cast_atomic(&self, value: Expr, _constraints: &Keyword) -> TypeResult<Atomic> {
                Ok(Atomic::Atomic(value))
            }
            fn describe(&self, constraints: &Keyword) -> Option<String> {
                $subtype.describe(constraints)
            }
            fn generator(&self, constraints: &Keyword) -> Option<Gen> {
                $subtype.generator(&Self::with_precision(constraints))
            }
        }
    };
}
pub(super) use fixed_precision;
