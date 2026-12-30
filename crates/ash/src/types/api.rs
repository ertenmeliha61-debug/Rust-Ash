//! `Ash.Type.*`: functions that work on any type, including arrays.

use super::*;
use crate::ErrorKind;
use crate::error::{AshError, ErrorDetail};
use crate::generator::Gen;
use crate::gettext::error_message;
use crate::load::{LoadStatement, LoadedOpts};
use crate::nesting::is_value_too_deep;
use crate::process::with_stack;
use crate::value::keyword_items;
use rand::Rng;
use std::sync::LazyLock;

/// Applies `f` to every item, up to the first error, which stays as it is.
fn map_items(values: Vec<Value>, f: impl FnMut(Value) -> TypeResult) -> TypeResult<Vec<Value>> {
    values.into_iter().map(f).collect()
}
/// Applies `f` to every item, starting with the last one, up to the first error. It gets the `index`
/// of the item.
pub fn map_with_index(
    mut values: Vec<Value>,
    mut f: impl FnMut(Value) -> TypeResult,
) -> TypeResult<Vec<Value>> {
    for (index, value) in values.iter_mut().enumerate().rev() {
        *value = f(std::mem::take(value)).map_err(|error| error_at_index(error, index, false))?;
    }
    Ok(values)
}
/// Applies `f` to every item, up to the first error. It gets the `index` of the item, also in its
/// `path`.
pub fn map_with_path(
    values: Vec<Value>,
    mut f: impl FnMut(Value) -> TypeResult,
) -> TypeResult<Vec<Value>> {
    values
        .into_iter()
        .enumerate()
        .map(|(index, value)| f(value).map_err(|error| error_at_index(error, index, true)))
        .collect()
}
fn error_at_index(error: TypeError, index: usize, with_path: bool) -> TypeError {
    let details = error.into_details().into_iter().map(|detail| match detail {
        Ok(mut detail) => {
            detail.vars.put("index", index);
            if with_path {
                let mut path = vec![Value::from(index)];
                path.extend(detail.vars.fetch("path").wrap_list());
                detail.vars.put("path", path);
            }
            Ok(detail)
        }
        Err(error) => Err(error.at_path(&[Value::from(index)])),
    });
    TypeError::from_details(details.collect())
}

/// The constraints of the items of an array.
pub fn item_constraints(constraints: &Keyword) -> &Keyword {
    static EMPTY: LazyLock<Keyword> = LazyLock::new(Keyword::new);
    constraints.get_keyword("items").unwrap_or(&EMPTY)
}
fn flag(constraints: &Keyword, name: &str) -> bool {
    constraints.get_bool(name).unwrap_or(false)
}
/// The items when `value` is a list, including keyword lists.
fn list_items(value: Value) -> Result<Vec<Value>, Value> {
    match value {
        Value::List(items) => Ok(Arc::unwrap_or_clone(items)),
        Value::Keyword(keyword) => {
            Ok(Arc::unwrap_or_clone(keyword).into_iter().map(Value::from).collect())
        }
        other => Err(other),
    }
}
/// Runs `f` on the items of a list; `nil` stays `nil` and anything else is invalid.
fn on_list(value: Value, f: impl FnOnce(Vec<Value>) -> TypeResult<Vec<Value>>) -> TypeResult {
    if value.is_nil() {
        return Ok(Value::Nil);
    }
    let items = match value {
        // An enumerable of pairs, like in Elixir.
        Value::Map(map) => {
            let entries = Arc::unwrap_or_clone(map).into_iter();
            entries.map(|(key, value)| Value::tuple([key, value])).collect()
        }
        value => list_items(value).map_err(|_| TypeError::Invalid)?,
    };
    f(items).map(Value::from)
}

/// Validates constraints against [`Type::constraints`], fills in defaults, and runs
/// [`Type::init`]. Array constraints are `min_length`, `max_length`, `nil_items?`,
/// `remove_nil_items?`, `empty_values` and `items`, the constraints of the items.
pub fn init(type_: &TypeRef, constraints: Keyword) -> Result<Keyword> {
    detect_type_cycle(type_, &constraints)?;
    match type_ {
        TypeRef::Array(inner) => {
            let mut constraints = validate_constraints(type_, constraints)?;
            let items = init(inner, item_constraints(&constraints).clone())?;
            constraints.put_first("items", items);
            Ok(constraints)
        }
        TypeRef::Module(module) => {
            // New types validate their constraints themselves.
            let constraints = match module.new_type() {
                Some(_) => constraints,
                None => validate_constraints(type_, constraints)?,
            };
            module.init(constraints).map_err(definition_error)
        }
    }
}
/// Checks constraints against the ones that the type supports, and adds defaults, without running
/// [`Type::init`]. The constraints of the items of an array are not checked.
pub fn validate_constraints(type_: &TypeRef, mut constraints: Keyword) -> Result<Keyword> {
    let specs = match type_ {
        TypeRef::Module(module) => module.constraints(),
        TypeRef::Array(_) => {
            let items = constraints.get("items").cloned();
            if let Some(items) = items.filter(|items| !items.is_nil()) {
                let Some(items) = items.to_keyword() else {
                    return Err(invalid_definition(format!(
                        "invalid value for :items option: expected keyword list, got: {items:?}"
                    )));
                };
                constraints.put("items", items);
            }
            array_constraints()
        }
    };
    constraints::validate(&specs, constraints).map_err(invalid_definition)
}
fn invalid_definition(message: String) -> AshError {
    AshError::new(ErrorKind::InvalidDsl).message(message)
}
fn definition_error(error: TypeError) -> AshError {
    match error {
        TypeError::Errors(errors) if errors.len() == 1 => errors.into_iter().next().unwrap(),
        error => invalid_definition(error_text(&error)),
    }
}
/// The messages of an error on a single line.
fn error_text(error: &TypeError) -> String {
    let texts: Vec<String> = match error {
        TypeError::Invalid => vec![error_message("is invalid").into()],
        TypeError::Details(details) => {
            details.iter().map(|d| crate::error::interpolate(&d.message, &d.vars)).collect()
        }
        TypeError::Errors(errors) => errors.iter().map(AshError::message_text).collect(),
        TypeError::Mixed(errors) => errors
            .iter()
            .map(|error| match error {
                Ok(d) => crate::error::interpolate(&d.message, &d.vars),
                Err(error) => error.message_text(),
            })
            .collect(),
    };
    texts.join(", ")
}
/// Casts the default value in a definition once, when it is defined.
pub fn cast_default(type_: &TypeRef, default: Value, constraints: &Keyword) -> Result<Value> {
    cast_input(type_, default.clone(), constraints).map_err(|error| {
        let mut message = format!("Could not cast {default:?} to {type_}");
        if error != TypeError::Invalid {
            message.push_str(&format!(": {}", error_text(&error)));
        }
        invalid_definition(message)
    })
}

/// Fails when a type contains itself through its constraints, as [`init`] would never finish.
pub fn detect_type_cycle(type_: &TypeRef, constraints: &Keyword) -> Result<()> {
    struct Node {
        type_: TypeRef,
        constraints: Keyword,
        via: Value,
    }
    fn walk(
        type_: &TypeRef,
        constraints: &Keyword,
        via: Value,
        path: &mut Vec<Node>,
    ) -> Result<()> {
        let module = match type_ {
            TypeRef::Array(inner) => {
                return walk(inner, item_constraints(constraints), via, path);
            }
            TypeRef::Module(module) => module,
        };
        let seen = path.iter().any(|n| n.type_ == *type_ && n.constraints == *constraints);
        path.push(Node { type_: type_.clone(), constraints: constraints.clone(), via });
        if seen {
            let start = path.iter().position(|node| node.type_ == *type_).unwrap_or(0);
            return Err(invalid_definition(format_cycle(
                path[start..].iter().map(|node| (&node.type_, &node.via)),
            )));
        }
        for (type_, constraints, via) in module.referenced_types(constraints) {
            walk(&type_, &constraints, via, path)?;
        }
        path.pop();
        Ok(())
    }
    walk(type_, constraints, Value::atom("root"), &mut vec![])
}
fn format_cycle<'a>(path: impl Iterator<Item = (&'a TypeRef, &'a Value)>) -> String {
    let lines: Vec<String> = path
        .enumerate()
        .map(|(depth, (type_, via))| {
            let arrow = if depth == 0 { "" } else { "└─ " };
            let node = match via {
                Value::Atom(root) if root.as_str() == "root" => type_.to_string(),
                Value::Atom(via) => format!("({via}) {type_}"),
                Value::Tuple(parts) if parts.len() == 3 && parts[0] == Value::atom("field") => {
                    format!("field {:?} (type: {:?}) -> {type_}", parts[1], parts[2])
                }
                via => format!("({via:?}) {type_}"),
            };
            format!("    {}{arrow}{node}", "  ".repeat(depth))
        })
        .collect();
    format!(
        "Recursive type cycle detected:\n\n{}\n\nSet `init?: false` on one of the fields above to \
         break the cycle, e.g.:\n\n    field: [type: ..., init?: false]\n",
        lines.join("\n")
    )
}

/// Casts with a single, non array type, see [`Type::cast_and_check`]. An empty string that is not
/// valid is treated as `nil`.
pub(super) fn cast_one<T: Type + ?Sized>(
    type_: &T,
    value: Value,
    constraints: &Keyword,
) -> TypeResult<(Value, bool)> {
    let empty = matches!(&value, Value::Str(text) if text.is_empty());
    match type_.cast_and_check(value, constraints) {
        Err(_) if empty => type_.cast_and_check(Value::Nil, constraints),
        result => result,
    }
}
/// Prepares the input of an array. Maps of items to positions become a list in that order.
fn array_input(
    inner: &TypeRef,
    value: Value,
    constraints: &Keyword,
) -> TypeResult<Option<Vec<Value>>> {
    let empty = match constraints.get("empty_values") {
        // `nil` can not stand for an empty list of lists.
        Some(Value::List(_)) if inner.is_array() && value.is_nil() => false,
        Some(Value::List(values)) => values.contains(&value),
        _ => false,
    };
    match value {
        _ if empty => Ok(Some(vec![])),
        Value::Nil => Ok(None),
        Value::Map(map) => {
            let mut entries: Vec<(Value, Value)> = Arc::unwrap_or_clone(map).into_iter().collect();
            entries.sort_by(|(_, a), (_, b)| a.cmp(b));
            Ok(Some(entries.into_iter().map(|(item, _)| item).collect()))
        }
        value => {
            list_items(value).map(Some).map_err(|_| TypeError::message(error_message("is invalid")))
        }
    }
}
/// Casts input. `nil` is always valid. A value that nests deeper than
/// [`Config::max_input_depth`](crate::config::Config::max_input_depth) never is.
pub fn cast_input(type_: &TypeRef, value: Value, constraints: &Keyword) -> TypeResult {
    refuse_deep(&value)?;
    cast_and_check(type_, value, constraints).map(|(value, _)| value)
}
fn refuse_deep(value: &Value) -> TypeResult<()> {
    if is_value_too_deep(value) {
        return Err(TypeError::message(error_message("is nested too deeply")));
    }
    Ok(())
}
/// [`cast_input`] that also tells whether the constraints of the values, but not the ones of the
/// lists they may be in, were already applied. See [`apply_remaining_constraints`].
pub(super) fn cast_and_check(
    type_: &TypeRef,
    value: Value,
    constraints: &Keyword,
) -> TypeResult<(Value, bool)> {
    match type_ {
        TypeRef::Array(inner) => {
            let Some(values) = array_input(inner, value, constraints)? else {
                return Ok((Value::Nil, true));
            };
            let constraints = item_constraints(constraints);
            let (values, checked) = match &**inner {
                TypeRef::Module(module) => {
                    with_stack(|| module.cast_and_check_array(values, constraints))?
                }
                array => all_checked(values, |v| cast_and_check(array, v, constraints))?,
            };
            Ok((values.into(), checked))
        }
        TypeRef::Module(module) => {
            if let Value::Record(record) = &value
                && module.embedded_resource() == Some(record.resource)
            {
                return Ok((value, false));
            }
            with_stack(|| cast_one(*module, value, constraints))
        }
    }
}
/// Casts every item, and tells whether all of them were checked.
pub(super) fn all_checked(
    values: Vec<Value>,
    mut cast: impl FnMut(Value) -> TypeResult<(Value, bool)>,
) -> TypeResult<(Vec<Value>, bool)> {
    let mut all_checked = true;
    let values = map_with_path(values, |value| {
        let (value, checked) = cast(value)?;
        all_checked &= checked;
        Ok(value)
    })?;
    Ok((values, all_checked))
}
/// Casts values that already come from Rust code or expressions, see [`Type::coerce`].
pub fn coerce(type_: &TypeRef, value: Value, constraints: &Keyword) -> TypeResult {
    match type_ {
        TypeRef::Array(inner) => {
            let Some(values) = array_input(inner, value, constraints)? else {
                return Ok(Value::Nil);
            };
            let constraints = item_constraints(constraints);
            map_items(values, |v| coerce(inner, v, constraints)).map(Value::from)
        }
        TypeRef::Module(module) => {
            let empty = matches!(&value, Value::Str(text) if text.is_empty());
            match module.coerce(value, constraints) {
                Err(_) if empty => module.coerce(Value::Nil, constraints),
                result => result,
            }
        }
    }
}
/// Casts a value that was loaded from a data layer.
pub fn cast_stored(type_: &TypeRef, value: Value, constraints: &Keyword) -> TypeResult {
    match type_ {
        TypeRef::Module(module) => with_stack(|| module.cast_stored(value, constraints)),
        TypeRef::Array(inner) => on_list(value, |values| {
            let constraints = item_constraints(constraints);
            match &**inner {
                TypeRef::Module(module) => {
                    with_stack(|| module.cast_stored_array(values, constraints))
                }
                array => map_items(values, |v| cast_stored(array, v, constraints)),
            }
        }),
    }
}
/// Converts to the representation that a data layer stores.
pub fn dump_to_native(type_: &TypeRef, value: Value, constraints: &Keyword) -> TypeResult {
    match type_ {
        TypeRef::Module(module) => with_stack(|| module.dump_to_native(value, constraints)),
        TypeRef::Array(inner) => on_list(value, |values| {
            let constraints = item_constraints(constraints);
            match &**inner {
                TypeRef::Module(module) => {
                    with_stack(|| module.dump_to_native_array(values, constraints))
                }
                array => map_items(values, |v| dump_to_native(array, v, constraints)),
            }
        }),
    }
}
/// Converts to a JSON compatible representation.
pub fn dump_to_embedded(type_: &TypeRef, value: Value, constraints: &Keyword) -> TypeResult {
    match type_ {
        TypeRef::Module(module) => with_stack(|| module.dump_to_embedded(value, constraints)),
        TypeRef::Array(inner) => on_list(value, |values| {
            let constraints = item_constraints(constraints);
            match &**inner {
                TypeRef::Module(module) => {
                    with_stack(|| module.dump_to_embedded_array(values, constraints))
                }
                array => map_items(values, |v| dump_to_embedded(array, v, constraints)),
            }
        }),
    }
}
/// The reverse of [`dump_to_embedded`].
pub fn cast_from_embedded(type_: &TypeRef, value: Value, constraints: &Keyword) -> TypeResult {
    match type_ {
        TypeRef::Module(module) => with_stack(|| module.cast_from_embedded(value, constraints)),
        TypeRef::Array(inner) => on_list(value, |values| {
            let constraints = item_constraints(constraints);
            match &**inner {
                TypeRef::Module(module) => {
                    with_stack(|| module.cast_from_embedded_array(values, constraints))
                }
                array => map_items(values, |v| cast_from_embedded(array, v, constraints)),
            }
        }),
    }
}
/// The reverse of [`dump_to_embedded`], for values that can come from anywhere. Always an error for
/// types that do not implement [`Type::cast_from_untrusted_embedded`].
pub fn cast_from_untrusted_embedded(
    type_: &TypeRef,
    value: Value,
    constraints: &Keyword,
) -> TypeResult {
    match type_ {
        _ if value.is_nil() => Ok(Value::Nil),
        TypeRef::Module(module) if module.casts_from_untrusted_embedded() => {
            with_stack(|| module.cast_from_untrusted_embedded(value, constraints))
        }
        TypeRef::Module(_) => Err(TypeError::Invalid),
        TypeRef::Array(inner) => {
            let values = list_items(value).map_err(|_| TypeError::Invalid)?;
            let constraints = item_constraints(constraints);
            map_items(values, |v| cast_from_untrusted_embedded(inner, v, constraints))
                .map(Value::from)
        }
    }
}
/// Whether the type implements [`Type::cast_from_untrusted_embedded`].
pub fn casts_from_untrusted_embedded(type_: &TypeRef) -> bool {
    match type_ {
        TypeRef::Module(module) => module.casts_from_untrusted_embedded(),
        TypeRef::Array(inner) => casts_from_untrusted_embedded(inner),
    }
}

/// Checks a cast value against the constraints, and may change it. Every violation in a list is
/// reported, with the `index` of the item, the ones of the last item first.
pub fn apply_constraints(type_: &TypeRef, value: Value, constraints: &Keyword) -> TypeResult {
    apply_remaining_constraints(type_, value, constraints, false)
}
/// Applies the constraints of lists, and the ones of values unless they are `checked`.
pub(super) fn apply_remaining_constraints(
    type_: &TypeRef,
    value: Value,
    constraints: &Keyword,
    checked: bool,
) -> TypeResult {
    let inner = match type_ {
        TypeRef::Module(_) if checked => return Ok(value),
        TypeRef::Module(module) => {
            return with_stack(|| module.apply_constraints(value, constraints));
        }
        TypeRef::Array(inner) => &**inner,
    };
    if value.is_nil() {
        return Ok(Value::Nil);
    }
    let values =
        list_items(value).map_err(|_| TypeError::message(error_message("must be a list")))?;
    let of_items = item_constraints(constraints);
    let custom =
        inner.module().filter(|module| !checked && module.custom_apply_constraints_array());
    let nil_items = flag(constraints, "nil_items?");
    let remove_nil_items = flag(constraints, "remove_nil_items?");

    let mut items = Vec::with_capacity(values.len());
    let mut errors: Vec<Vec<Result<ErrorDetail, AshError>>> = vec![];
    for (index, value) in values.into_iter().enumerate() {
        let result = match custom {
            Some(_) => Ok(value),
            None => apply_remaining_constraints(inner, value, of_items, checked),
        };
        match result {
            Ok(Value::Nil) if !nil_items => {
                if !remove_nil_items {
                    items.push(Value::Nil);
                    errors.push(vec![Ok(ErrorDetail {
                        message: error_message("no nil values").into(),
                        vars: crate::kw! { index: index },
                    })]);
                }
            }
            Ok(value) => items.push(value),
            Err(error) => {
                items.push(Value::Nil);
                errors.push(error_at_index(error, index, false).into_details());
            }
        }
    }
    // The errors of the last item come first, and the one of the length last.
    let mut errors: Vec<_> = errors.into_iter().rev().flatten().collect();
    errors.extend(length_error(items.len(), constraints).map(Ok));
    if !errors.is_empty() {
        return Err(TypeError::from_details(errors));
    }
    match custom {
        Some(module) => {
            with_stack(|| module.apply_constraints_array(items, of_items)).map(Value::from)
        }
        None => Ok(Value::from(items)),
    }
}
fn length_error(length: usize, constraints: &Keyword) -> Option<ErrorDetail> {
    let limit = |name| constraints.get_int(name);
    let length = length as i128;
    if let Some(max) = limit("max_length").filter(|max| length > *max) {
        let message = error_message("must have %{max} or fewer items").into();
        return Some(ErrorDetail { message, vars: crate::kw! { max: max } });
    }
    limit("min_length").filter(|min| length < *min).map(|min| ErrorDetail {
        message: error_message("must have %{min} or more items").into(),
        vars: crate::kw! { min: min },
    })
}
/// [`cast_input`] followed by [`apply_constraints`].
pub fn cast(type_: &TypeRef, value: Value, constraints: &Keyword) -> TypeResult {
    refuse_deep(&value)?;
    let (value, checked) = cast_and_check(type_, value, constraints)?;
    apply_remaining_constraints(type_, value, constraints, checked)
}
/// Whether the value already is a value of the type, without casting. A best effort.
pub fn matches_type(type_: &TypeRef, value: &Value, constraints: &Keyword) -> bool {
    match (type_, value) {
        (TypeRef::Module(module), value) => module.matches_type(value, constraints),
        (TypeRef::Array(inner), Value::List(values)) => {
            let constraints = item_constraints(constraints);
            values.iter().all(|v| matches_type(inner, v, constraints))
        }
        (TypeRef::Array(_), Value::Keyword(pairs)) => {
            matches_type(type_, &Value::from(keyword_items(pairs)), constraints)
        }
        _ => false,
    }
}
/// Whether two cast values are equal according to the type.
pub fn equal(type_: &TypeRef, left: &Value, right: &Value, constraints: &Keyword) -> bool {
    match (type_, left, right) {
        (_, Value::Nil, Value::Nil) => true,
        (TypeRef::Module(module), left, right) => module.equal(left, right, constraints),
        (TypeRef::Array(inner), Value::List(left), Value::List(right)) => {
            let constraints = item_constraints(constraints);
            left.len() == right.len()
                && left.iter().zip(&**right).all(|(l, r)| equal(inner, l, r, constraints))
        }
        _ => false,
    }
}
/// Lets the constraints of types that need it refer to the changeset, query or action input that a
/// value is cast for.
pub fn include_source<'a>(
    type_: &TypeRef,
    constraints: &Keyword,
    source: impl Into<crate::SubjectRef<'a>>,
) -> Keyword {
    let source = source.into();
    match type_ {
        TypeRef::Module(module) => module.include_source(constraints, source),
        TypeRef::Array(inner) => {
            let items = include_source(inner, item_constraints(constraints), source);
            constraints.clone().with("items", items)
        }
    }
}
type ArrayChange<'a> = &'a dyn Fn(&[Value], Vec<Value>) -> TypeResult<Vec<Value>>;

/// Runs a callback for the change of a list. A new value of `nil` removes all items, and stays
/// `nil` when nothing is left.
fn change_array(old: &Value, new: Value, f: ArrayChange<'_>) -> TypeResult {
    let old = old.as_list().unwrap_or_default();
    match new {
        Value::Nil => f(old, vec![]).map(|v| if v.is_empty() { Value::Nil } else { v.into() }),
        Value::List(new) => f(old, Arc::unwrap_or_clone(new)).map(Value::from),
        other => Ok(other),
    }
}
/// Lets the type see the old and the new cast value of an update.
pub fn handle_change(
    type_: &TypeRef,
    old: &Value,
    new: Value,
    constraints: &Keyword,
) -> TypeResult {
    match type_ {
        TypeRef::Module(module) => with_stack(|| module.handle_change(old, new, constraints)),
        TypeRef::Array(inner) => match inner.module() {
            Some(module) if module.handle_change_array_enabled() => {
                let constraints = item_constraints(constraints);
                change_array(old, new, &|old, new| {
                    module.handle_change_array(old, new, constraints)
                })
            }
            _ => Ok(new),
        },
    }
}
/// Lets the type see the old value and the new value of an update before it is cast.
pub fn prepare_change(
    type_: &TypeRef,
    old: &Value,
    new: Value,
    constraints: &Keyword,
) -> TypeResult {
    match type_ {
        TypeRef::Module(module) => with_stack(|| module.prepare_change(old, new, constraints)),
        TypeRef::Array(inner) => match inner.module() {
            Some(module) if module.prepare_change_array_enabled() => {
                let constraints = item_constraints(constraints);
                change_array(old, new, &|old, new| {
                    module.prepare_change_array(old, new, constraints)
                })
            }
            _ => Ok(new),
        },
    }
}
/// Turns maps with integer keys, or strings of integers, into lists, as HTML forms send lists that
/// way. Applies to arrays only.
pub fn handle_indexed_maps(type_: &TypeRef, value: Value) -> Value {
    let (TypeRef::Array(inner), Value::Map(map)) = (type_, &value) else { return value };
    if map.is_empty() {
        return value;
    }
    let entries: Option<Vec<(i128, &Value)>> = map
        .iter()
        .map(|(key, value)| match key {
            Value::Int(index) => Some((*index, value)),
            Value::Str(index) => Some((index.parse().ok()?, value)),
            _ => None,
        })
        .collect();
    let Some(mut entries) = entries else { return value };
    entries.sort_by_key(|(index, _)| *index);
    entries
        .into_iter()
        .map(|(_, v)| handle_indexed_maps(inner, v.clone()))
        .collect::<Vec<_>>()
        .into()
}

/// How a data layer stores the type.
pub fn storage_type(type_: &TypeRef, constraints: &Keyword) -> StorageType {
    match type_ {
        TypeRef::Module(module) => module.storage_type(constraints),
        TypeRef::Array(inner) => {
            StorageType::Array(Box::new(storage_type(inner, item_constraints(constraints))))
        }
    }
}

const NESTED_ARRAYS: &str = "cannot currently atomically update doubly nested arrays";

/// Casts the new value of an atomic update. Plain values are cast and checked right away.
pub fn cast_atomic(type_: &TypeRef, value: Expr, constraints: &Keyword) -> TypeResult<Atomic> {
    let now = |value| {
        let value = cast(type_, value, constraints)?;
        Ok(Atomic::Atomic(Expr::Value(value)))
    };
    match type_ {
        TypeRef::Array(inner) => {
            let Some(module) = inner.module() else {
                return Ok(Atomic::NotAtomic(NESTED_ARRAYS.into()));
            };
            let handles_change =
                module.handle_change_array_enabled() || module.prepare_change_array_enabled();
            let value = match value.to_value() {
                Some(value) if !handles_change => return now(value),
                Some(value) => Expr::Value(cast_input(type_, value, constraints)?),
                None => value,
            };
            module.cast_atomic_array(value, item_constraints(constraints))
        }
        TypeRef::Module(module) => match value.to_value() {
            Some(value) if !module.handles_change() => now(value),
            _ => module.cast_atomic(value, constraints),
        },
    }
}
/// Adds checks for the constraints to the new value of an atomic update.
pub fn apply_atomic_constraints(
    type_: &TypeRef,
    value: Expr,
    constraints: &Keyword,
) -> TypeResult<Expr> {
    match type_ {
        TypeRef::Module(module) => module.apply_atomic_constraints(value, constraints),
        TypeRef::Array(inner) => match inner.module() {
            Some(module) => {
                module.apply_atomic_constraints_array(value, item_constraints(constraints))
            }
            None => Err(TypeError::message(NESTED_ARRAYS)),
        },
    }
}
/// Applies `f` to the items of a literal list; other expressions are returned as they are.
pub(super) fn map_atomic_items(
    value: Expr,
    f: impl FnMut(Expr) -> TypeResult<Expr>,
) -> TypeResult<Expr> {
    match atomic_items(value) {
        Ok(items) => items.into_iter().map(f).collect::<TypeResult<Vec<_>>>().map(Expr::from),
        Err(value) => Ok(value),
    }
}
pub(super) fn cast_atomic_items(
    value: Expr,
    mut f: impl FnMut(Expr) -> TypeResult<Atomic>,
) -> TypeResult<Atomic> {
    let items = match atomic_items(value) {
        Ok(items) => items,
        Err(value) if value.is_nil() => return Ok(Atomic::Atomic(value)),
        Err(_) => {
            return Ok(Atomic::NotAtomic("Cannot cast a non-literal list atomically".into()));
        }
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match f(item)? {
            Atomic::Atomic(item) => out.push(item),
            not_atomic => return Ok(not_atomic),
        }
    }
    Ok(Atomic::Atomic(Expr::from(out)))
}
fn atomic_items(value: Expr) -> std::result::Result<Vec<Expr>, Expr> {
    match value {
        Expr::List(items) => Ok(items),
        Expr::Value(Value::List(items)) => {
            Ok(Arc::unwrap_or_clone(items).into_iter().map(Expr::value).collect())
        }
        value => Err(value),
    }
}
/// Whether an attribute of the type can be set atomically at all.
pub fn may_support_atomic_update(type_: &TypeRef, constraints: &Keyword) -> bool {
    match type_ {
        TypeRef::Module(module) => module.may_support_atomic_update(constraints),
        TypeRef::Array(inner) => may_support_atomic_update(inner, item_constraints(constraints)),
    }
}
/// Whether data layers should cast values of the type in queries.
pub fn cast_in_query(type_: &TypeRef, constraints: &Keyword) -> bool {
    match type_ {
        TypeRef::Module(module) => module.cast_in_query(constraints),
        TypeRef::Array(inner) => cast_in_query(inner, item_constraints(constraints)),
    }
}
/// Whether the type, or the type of the items, is an embedded resource.
pub fn embedded(type_: &TypeRef) -> bool {
    match type_ {
        TypeRef::Module(module) => module.embedded(),
        TypeRef::Array(inner) => embedded(inner),
    }
}
/// Whether the data layer stores the type as several values. Never true for arrays.
pub fn composite(type_: &TypeRef, constraints: &Keyword) -> bool {
    type_.module().is_some_and(|module| module.composite(constraints))
}
pub fn composite_types(type_: &TypeRef, constraints: &Keyword) -> Vec<CompositeField> {
    type_.module().map(|module| module.composite_types(constraints)).unwrap_or_default()
}
pub fn describe(type_: &TypeRef, constraints: &Keyword) -> Option<String> {
    match type_ {
        TypeRef::Module(module) => module.describe(constraints),
        TypeRef::Array(inner) => describe(inner, constraints).map(|inner| format!("{inner}[]")),
    }
}
/// Generates valid values of the type.
pub fn generator(type_: &TypeRef, constraints: &Keyword) -> Option<Gen> {
    let inner = match type_ {
        TypeRef::Module(module) => return module.generator(constraints),
        TypeRef::Array(inner) => (**inner).clone(),
    };
    let items = item_constraints(constraints).clone();
    let item = generator(&inner, &items)?;
    let nil_items = flag(constraints, "nil_items?");
    let length = |name| constraints.get_int(name).and_then(|n| usize::try_from(n).ok());
    let min = length("min_length").unwrap_or(0);
    let max = length("max_length").unwrap_or(min + 5).max(min);
    Some(Gen::new(move |rng| {
        let length = rng.random_range(min..=max);
        let mut values = Vec::with_capacity(length);
        while values.len() < length {
            if nil_items && rng.random_bool(0.2) {
                values.push(Value::Nil);
                continue;
            }
            let value = item.generate(rng);
            // Some values, such as blank strings, turn into nil when they are cast.
            if nil_items || !matches!(cast(&inner, value.clone(), &items), Ok(Value::Nil)) {
                values.push(value);
            }
        }
        values.into()
    }))
}
/// Whether values of the type can be compared with `==`.
pub fn simple_equality(type_: &TypeRef) -> bool {
    match type_ {
        TypeRef::Module(module) => module.simple_equality(),
        TypeRef::Array(inner) => simple_equality(inner),
    }
}
/// Whether values of the type can be compared with `==` as they are, or after
/// [`to_simple_equality_comparable`].
pub fn simple_equality_comparable(type_: &TypeRef) -> bool {
    match type_ {
        TypeRef::Module(module) => module.simple_equality_comparable(),
        TypeRef::Array(inner) => simple_equality_comparable(inner),
    }
}
/// Converts to a value that can be compared with `==` and be used as a map key. `None` when the type
/// has no such form.
pub fn to_simple_equality_comparable(type_: &TypeRef, value: Value) -> Option<Value> {
    match (type_, value) {
        (_, Value::Nil) => Some(Value::Nil),
        (TypeRef::Module(module), value) if module.simple_equality() => Some(value),
        (TypeRef::Module(module), value) => module.to_simple_equality_comparable(value),
        (TypeRef::Array(inner), Value::List(values)) => Arc::unwrap_or_clone(values)
            .into_iter()
            .map(|value| to_simple_equality_comparable(inner, value))
            .collect::<Option<Vec<_>>>()
            .map(Value::from),
        (TypeRef::Array(_), value) => Some(value),
    }
}
/// How stable the stored form of a value is.
pub fn storage_stability(type_: &TypeRef, constraints: &Keyword) -> StorageStability {
    match type_ {
        TypeRef::Module(module) => module.storage_stability(constraints),
        TypeRef::Array(inner) => storage_stability(inner, item_constraints(constraints)),
    }
}
/// The type that the type can stand in for in the arguments of functions. Composite types act as
/// maps.
pub fn acts_as(type_: &TypeRef, constraints: &Keyword) -> Option<TypeRef> {
    match type_ {
        TypeRef::Array(inner) => acts_as(inner, item_constraints(constraints)).map(TypeRef::array),
        TypeRef::Module(module) => module
            .acts_as(constraints)
            .or_else(|| module.composite(constraints).then(|| TypeRef::from("map"))),
    }
}
/// The type of the items of an array, or the type parameter of any other generic type.
pub fn type_parameter(type_: &TypeRef, constraints: &Keyword) -> Option<(TypeRef, Keyword)> {
    match type_ {
        TypeRef::Array(inner) => Some(((**inner).clone(), item_constraints(constraints).clone())),
        TypeRef::Module(module) => module.type_parameter(constraints),
    }
}
/// Replaces the type parameter, see [`type_parameter`].
pub fn with_type_parameter(
    type_: &TypeRef,
    constraints: Keyword,
    parameter: (TypeRef, Keyword),
) -> (TypeRef, Keyword) {
    match type_ {
        TypeRef::Array(_) => (TypeRef::array(parameter.0), constraints.with("items", parameter.1)),
        TypeRef::Module(module) => {
            (type_.clone(), module.with_type_parameter(constraints, parameter))
        }
    }
}
/// The types mentioned by the constraints.
pub fn referenced_types(type_: &TypeRef, constraints: &Keyword) -> Vec<(TypeRef, Keyword, Value)> {
    match type_ {
        TypeRef::Module(module) => module.referenced_types(constraints),
        TypeRef::Array(inner) => referenced_types(inner, item_constraints(constraints)),
    }
}

/// Whether values of the type can have things loaded on them.
pub fn can_load(type_: &TypeRef, constraints: &Keyword) -> bool {
    match type_ {
        TypeRef::Module(module) => module.can_load(constraints),
        TypeRef::Array(inner) => can_load(inner, item_constraints(constraints)),
    }
}
/// Loads on many values of a type, and returns them in the same order. For an array type, every
/// value is a list. `nil`, not loaded and forbidden values are returned as they are.
pub fn load(
    type_: &TypeRef,
    values: Vec<Value>,
    load: &LoadStatement,
    constraints: &Keyword,
    context: &TypeLoadContext,
) -> Result<Vec<Value>> {
    let skip =
        |value: &Value| value.is_nil() || value.is_not_loaded() || value.is_forbidden_field();
    if let TypeRef::Array(inner) = type_ {
        // Load on the items of all lists at once.
        let mut items = vec![];
        let shape: Vec<Result<usize, Value>> = values
            .into_iter()
            .map(|value| match value {
                Value::List(list) => {
                    items.extend(list.iter().cloned());
                    Ok(list.len())
                }
                other => Err(other),
            })
            .collect();
        let loaded = self::load(inner, items, load, item_constraints(constraints), context)?;
        let mut loaded = loaded.into_iter();
        return Ok(shape
            .into_iter()
            .map(|entry| match entry {
                Ok(length) => Value::from(loaded.by_ref().take(length).collect::<Vec<_>>()),
                Err(other) => other,
            })
            .collect());
    }
    let TypeRef::Module(module) = type_ else { unreachable!("arrays are handled above") };
    if values.iter().all(skip) {
        return Ok(values);
    }
    if !module.can_load(constraints) {
        return Err(AshError::new(ErrorKind::InvalidLoad).with("load", format!("{load:?}")));
    }
    if !values.iter().any(skip) {
        return with_stack(|| module.load(values, load, constraints, context));
    }
    let mut out = Vec::with_capacity(values.len());
    let mut loadable = vec![];
    for value in values {
        if skip(&value) {
            out.push(Some(value));
        } else {
            out.push(None);
            loadable.push(value);
        }
    }
    let loaded = with_stack(|| module.load(loadable, load, constraints, context))?;
    let mut loaded = loaded.into_iter();
    Ok(out.into_iter().map(|v| v.or_else(|| loaded.next()).unwrap_or_default()).collect())
}
/// Whether `path` is loaded on a value, or on all (or any) values of a list.
pub fn loaded(
    type_: &TypeRef,
    value: &Value,
    path: &[Atom],
    constraints: &Keyword,
    opts: &LoadedOpts,
) -> bool {
    match (type_, value) {
        (_, Value::List(values)) => {
            // Items of arrays are values of the inner type, with its constraints.
            let (type_, constraints) = match type_ {
                TypeRef::Array(inner) => (&**inner, item_constraints(constraints)),
                module => (module, constraints),
            };
            let mut results = values.iter().map(|v| loaded(type_, v, path, constraints, opts));
            if opts.any { results.any(|loaded| loaded) } else { results.all(|loaded| loaded) }
        }
        (TypeRef::Array(inner), value) => {
            loaded(inner, value, path, item_constraints(constraints), opts)
        }
        (TypeRef::Module(module), value) => module.loaded(value, path, constraints, opts),
    }
}
/// Combines two load statements for a type.
pub fn merge_load(
    type_: &TypeRef,
    left: &LoadStatement,
    right: &LoadStatement,
    constraints: &Keyword,
    context: &MergeLoadContext,
) -> Result<LoadStatement> {
    match type_ {
        TypeRef::Module(module) => module.merge_load(left, right, constraints, context),
        TypeRef::Array(inner) => {
            merge_load(inner, left, right, item_constraints(constraints), context)
        }
    }
}
/// The rewrites that are needed to give calculations inside of the value what they asked for.
pub fn get_rewrites(
    type_: &TypeRef,
    merged_load: &LoadStatement,
    calculation: &crate::query::QueryCalculation,
    constraints: &Keyword,
) -> Vec<Rewrite> {
    match type_ {
        TypeRef::Module(module) => module.get_rewrites(merged_load, calculation, constraints),
        TypeRef::Array(inner) => {
            get_rewrites(inner, merged_load, calculation, item_constraints(constraints))
        }
    }
}
/// Applies the rewrites of [`get_rewrites`].
pub fn rewrite(
    type_: &TypeRef,
    value: Value,
    rewrites: &[Rewrite],
    constraints: &Keyword,
) -> Value {
    match (type_, value) {
        (_, value @ (Value::Nil | Value::NotLoaded(_) | Value::ForbiddenField(_))) => value,
        (TypeRef::Array(inner), Value::List(values)) => {
            let constraints = item_constraints(constraints);
            Arc::unwrap_or_clone(values)
                .into_iter()
                .map(|value| rewrite(inner, value, rewrites, constraints))
                .collect::<Vec<_>>()
                .into()
        }
        (TypeRef::Array(_), value) => value,
        (TypeRef::Module(module), value) => module.rewrite(value, rewrites, constraints),
    }
}

/// Turns the error of a type into full errors for a field: `InvalidAttribute` by default,
/// `InvalidArgument` and friends when `kind` says so.
///
/// A detail with the variable `field` or `fields` is about something inside of the value, so the
/// field becomes the end of the path.
pub fn errors_for_field(
    error: TypeError,
    field: Atom,
    kind: crate::ErrorKind,
    value: Option<&Value>,
) -> Vec<AshError> {
    let mut out = vec![];
    for error in error.into_details() {
        let mut detail = match error {
            Ok(detail) => detail,
            Err(error) => {
                let leaves = if error.is_class() { error.errors().to_vec() } else { vec![error] };
                out.extend(leaves.into_iter().map(|e| e.at_path(&[field.into()])));
                continue;
            }
        };
        let mut path = detail.vars.delete("path").unwrap_or_default().wrap_list();
        let mut fields = detail.vars.delete("fields").unwrap_or_default().wrap_list();
        let single = detail.vars.delete("field").unwrap_or_default().wrap_list();
        if fields.is_empty() {
            fields = single;
        }
        if fields.is_empty() {
            fields.push(field.into());
        } else {
            path.insert(0, field.into());
        }
        for field in fields {
            let mut error = AshError::new(kind)
                .with("field", field)
                .message(detail.message.clone())
                .vars(&detail.vars);
            if let Some(value) = value {
                error = error.value(value.clone());
            }
            out.push(error.at_path(&path));
        }
    }
    out
}

/// The type of a runtime value, for expressions that contain plain values. For a list, the type that
/// all items have in common.
pub fn infer(value: &Value) -> Option<TypeRef> {
    let name = match value {
        Value::List(values) => {
            let mut types = values.iter().filter(|value| !value.is_nil()).map(infer);
            let first = types.next()??;
            return types
                .all(|type_| type_.as_ref() == Some(&first))
                .then(|| TypeRef::array(first));
        }
        Value::Bool(_) => "boolean",
        Value::Int(_) => "integer",
        Value::Float(_) => "float",
        Value::Decimal(_) => "decimal",
        Value::Atom(_) => "atom",
        Value::Str(_) => "string",
        Value::Binary(_) => "binary",
        Value::CiString(_) => "ci_string",
        Value::Date(_) => "date",
        Value::Time(_) => "time",
        Value::NaiveDateTime(_) => "naive_datetime",
        Value::DateTime(_) => "utc_datetime_usec",
        Value::Duration(_) => "duration",
        Value::Tuple(_) => "tuple",
        Value::Map(_) => "map",
        Value::Keyword(_) => "keyword",
        Value::Vector(_) => "vector",
        Value::File(_) => "file",
        Value::Function(_) => "function",
        Value::Type(_) | Value::Resource(_) | Value::Domain(_) => "module",
        Value::Record(record) => {
            return registry::get_type(record.resource.name().as_str());
        }
        Value::Struct(value) => return registry::get_type(value.name.as_str()),
        _ => return None,
    };
    registry::get_type(name)
}
