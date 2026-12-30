use crate::{Key, Name};
use std::any::Any;
use std::fmt;
use std::sync::Arc;

/// What flows between the steps of a reactor.
///
/// Implement it for the dynamic value type of an application, or use [`AnyValue`].
pub trait Value: Clone + Send + Sync + 'static {
    /// The result of steps that were skipped, or that have nothing to return.
    fn nil() -> Self;
    /// A field or list item, for paths such as `result("user").at("id")`. A step fails when there is
    /// none.
    fn get(&self, key: &Key) -> Option<Self>;
    /// The items to iterate over in a [`Map`](crate::Map) step. `None` when it is not a collection.
    fn items(&self) -> Option<Vec<Self>>;
    fn from_items(items: Vec<Self>) -> Self;
    /// The fields of something with named fields.
    fn fields(&self) -> Option<Vec<(Name, Self)>>;
    fn from_fields(fields: Vec<(Name, Self)>) -> Self;
    /// The text of the value in a [`Template`](crate::TextTemplate) step.
    fn to_text(&self) -> String;
    /// The value as messages show it.
    fn inspect(&self) -> String {
        self.to_text()
    }
    /// Why there is nothing at `key`. `path` leads to this value.
    fn explain_missing(&self, key: &Key, path: &[Key]) -> String {
        let path = crate::name::inspect_path(path);
        format!("key `{}` not present in map at path `{path}`.", key.inspect())
    }
}

/// A value of any type, for reactors whose steps exchange plain Rust types.
///
/// ```
/// use reactor::AnyValue;
///
/// let value = AnyValue::new(5);
/// assert_eq!(value.downcast_ref::<i32>(), Some(&5));
/// ```
#[derive(Clone)]
pub struct AnyValue {
    value: Arc<dyn Any + Send + Sync>,
    text: fn(&(dyn Any + Send + Sync)) -> String,
}
impl AnyValue {
    pub fn new<T: Any + Send + Sync + fmt::Debug>(value: T) -> Self {
        AnyValue { value: Arc::new(value), text: |value| debug_text::<T>(value) }
    }
    pub fn downcast_ref<T: Any>(&self) -> Option<&T> {
        self.value.downcast_ref()
    }
    /// A copy of the value. Panics when it has another type.
    pub fn get_as<T: Any + Clone>(&self) -> T {
        self.downcast_ref::<T>()
            .unwrap_or_else(|| panic!("{self:?} is not a {}", std::any::type_name::<T>()))
            .clone()
    }
}
fn debug_text<T: Any + fmt::Debug>(value: &(dyn Any + Send + Sync)) -> String {
    if let Some(text) = value.downcast_ref::<String>() {
        return text.clone();
    }
    if let Some(text) = value.downcast_ref::<&str>() {
        return text.to_string();
    }
    value.downcast_ref::<T>().map(|value| format!("{value:?}")).unwrap_or_default()
}
impl fmt::Debug for AnyValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_text())
    }
}
impl Value for AnyValue {
    fn nil() -> Self {
        AnyValue::new(())
    }
    fn get(&self, key: &Key) -> Option<Self> {
        match key {
            Key::Index(index) => self.downcast_ref::<Vec<AnyValue>>()?.get(*index).cloned(),
            Key::Name(name) => {
                let fields = self.downcast_ref::<Vec<(Name, AnyValue)>>()?;
                fields.iter().find(|(field, _)| field == name).map(|(_, value)| value.clone())
            }
        }
    }
    fn items(&self) -> Option<Vec<Self>> {
        self.downcast_ref::<Vec<AnyValue>>().cloned()
    }
    fn from_items(items: Vec<Self>) -> Self {
        AnyValue::new(items)
    }
    fn fields(&self) -> Option<Vec<(Name, Self)>> {
        self.downcast_ref::<Vec<(Name, AnyValue)>>().cloned()
    }
    fn from_fields(fields: Vec<(Name, Self)>) -> Self {
        AnyValue::new(fields)
    }
    fn to_text(&self) -> String {
        (self.text)(&*self.value)
    }
}
