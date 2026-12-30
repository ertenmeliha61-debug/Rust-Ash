use super::display;
use crate::{Atom, Keyword, Value};
use indexmap::IndexMap;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

/// A map with arbitrary keys, iterated in term order.
///
/// Input maps can have atom or string keys. [`Map::get_name`] looks a name up both ways, atom
/// first, which is how Ash treats action inputs.
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Map(pub BTreeMap<Value, Value>);

impl Map {
    pub fn new() -> Self {
        Map(BTreeMap::new())
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// Inserts any key. Returns the value it had.
    pub fn insert(&mut self, key: impl Into<Value>, value: impl Into<Value>) -> Option<Value> {
        self.0.insert(key.into(), value.into())
    }
    /// Inserts with an atom key.
    pub fn put(&mut self, name: impl Into<Atom>, value: impl Into<Value>) -> &mut Self {
        self.0.insert(Value::Atom(name.into()), value.into());
        self
    }
    /// Builder style [`Map::put`].
    pub fn with(mut self, name: impl Into<Atom>, value: impl Into<Value>) -> Self {
        self.put(name, value);
        self
    }
    /// The value of exactly this key. See [`Map::get_name`] for names.
    pub fn get(&self, key: &Value) -> Option<&Value> {
        self.0.get(key)
    }
    /// The value of an atom key.
    pub fn get_atom(&self, name: impl Into<Atom>) -> Option<&Value> {
        self.0.get(&Value::Atom(name.into()))
    }
    /// The value under the *string* key `name`, or under the atom key with the same text.
    pub fn get_str(&self, name: &str) -> Option<&Value> {
        self.0
            .get(&Value::str(name))
            .or_else(|| Atom::existing(name).and_then(|a| self.0.get(&Value::Atom(a))))
    }
    /// The value under the atom key `name`, or under the string key with the same text.
    pub fn get_name(&self, name: impl Into<Atom>) -> Option<&Value> {
        let name = name.into();
        self.0.get(&Value::Atom(name)).or_else(|| self.0.get(&Value::str(name.as_str())))
    }
    pub fn has_name(&self, name: impl Into<Atom>) -> bool {
        self.get_name(name).is_some()
    }
    /// Removes a name in both its atom and string form, returning the value (atom form first).
    pub fn remove_name(&mut self, name: impl Into<Atom>) -> Option<Value> {
        let name = name.into();
        let string = self.0.remove(&Value::str(name.as_str()));
        self.0.remove(&Value::Atom(name)).or(string)
    }
    pub fn remove(&mut self, key: &Value) -> Option<Value> {
        self.0.remove(key)
    }
    pub fn contains_key(&self, key: &Value) -> bool {
        self.0.contains_key(key)
    }
    pub fn iter(&self) -> std::collections::btree_map::Iter<'_, Value, Value> {
        self.0.iter()
    }
    pub fn iter_mut(&mut self) -> std::collections::btree_map::IterMut<'_, Value, Value> {
        self.0.iter_mut()
    }
    pub fn keys(&self) -> impl Iterator<Item = &Value> {
        self.0.keys()
    }
    pub fn values(&self) -> impl Iterator<Item = &Value> {
        self.0.values()
    }
    /// `Map.merge/2`: entries of `other` win.
    pub fn merge(mut self, other: Map) -> Self {
        self.0.extend(other.0);
        self
    }
    /// Recursively merges nested maps; other values of `other` win (`Ash.Helpers.deep_merge_maps/2`).
    pub fn deep_merge(mut self, other: Map) -> Self {
        for (key, value) in other.0 {
            let merged = match (self.0.remove(&key), value) {
                (Some(Value::Map(left)), Value::Map(right)) => {
                    let (left, right) = (Arc::unwrap_or_clone(left), Arc::unwrap_or_clone(right));
                    Value::map(crate::process::with_stack(|| left.deep_merge(right)))
                }
                (_, value) => value,
            };
            self.0.insert(key, merged);
        }
        self
    }
}

impl fmt::Debug for Map {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("%{")?;
        let has_names = self.0.keys().all(|key| display::name(key).is_some());
        for (i, (k, v)) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            match display::name(k).filter(|_| has_names) {
                Some(name) => write!(f, "{}: {v:?}", name.as_key())?,
                None => write!(f, "{k:?} => {v:?}")?,
            }
        }
        f.write_str("}")
    }
}
impl<K: Into<Value>, V: Into<Value>> FromIterator<(K, V)> for Map {
    fn from_iter<T: IntoIterator<Item = (K, V)>>(iter: T) -> Self {
        Map(iter.into_iter().map(|(k, v)| (k.into(), v.into())).collect())
    }
}
/// String slices used as keys become *atom* keys, since that is what nearly every caller wants.
impl<V: Into<Value>, const N: usize> From<[(&str, V); N]> for Map {
    fn from(value: [(&str, V); N]) -> Self {
        Map(value.into_iter().map(|(k, v)| (Value::Atom(Atom::new(k)), v.into())).collect())
    }
}
/// No entries.
impl From<()> for Map {
    fn from(_: ()) -> Self {
        Map::new()
    }
}
impl From<&Map> for Map {
    fn from(value: &Map) -> Self {
        value.clone()
    }
}
impl From<Keyword> for Map {
    fn from(value: Keyword) -> Self {
        value.into_iter().rev().map(|(k, v)| (Value::Atom(k), v)).collect()
    }
}
/// The arguments or changes of a subject.
impl From<IndexMap<Atom, Value>> for Map {
    fn from(value: IndexMap<Atom, Value>) -> Self {
        value.into_iter().collect()
    }
}
impl From<&IndexMap<Atom, Value>> for Map {
    fn from(value: &IndexMap<Atom, Value>) -> Self {
        value.iter().map(|(name, value)| (*name, value.clone())).collect()
    }
}
impl From<&Keyword> for Map {
    fn from(value: &Keyword) -> Self {
        value.clone().into()
    }
}
impl IntoIterator for Map {
    type Item = (Value, Value);
    type IntoIter = std::collections::btree_map::IntoIter<Value, Value>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
impl<'a> IntoIterator for &'a Map {
    type Item = (&'a Value, &'a Value);
    type IntoIter = std::collections::btree_map::Iter<'a, Value, Value>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
/// The value of a name, given as an atom or a string. Panics when there is none.
impl std::ops::Index<&str> for Map {
    type Output = Value;
    fn index(&self, name: &str) -> &Value {
        self.get_name(name).unwrap_or_else(|| panic!("there is no key `{name}` in {self:?}"))
    }
}
