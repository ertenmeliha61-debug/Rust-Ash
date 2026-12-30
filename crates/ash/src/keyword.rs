//! Ordered `name => value` lists, the counterpart of Elixir keyword lists. Constraints and
//! options are keywords.

use crate::{Atom, Value};
use std::fmt;

/// An ordered list of `(Atom, Value)` pairs. Duplicate keys are allowed; lookups return the first.
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Keyword(pub Vec<(Atom, Value)>);

impl Keyword {
    pub fn new() -> Self {
        Keyword(Vec::new())
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// The first value of a key.
    pub fn get(&self, key: impl Into<Atom>) -> Option<&Value> {
        let key = key.into();
        self.0.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }
    /// The value for `key`, treating a missing key as `nil`.
    pub fn fetch(&self, key: impl Into<Atom>) -> Value {
        self.get(key).cloned().unwrap_or(Value::Nil)
    }
    pub fn has_key(&self, key: impl Into<Atom>) -> bool {
        self.get(key).is_some()
    }
    /// Sets `key`, replacing every existing entry for it (`Keyword.put/3`).
    pub fn put(&mut self, key: impl Into<Atom>, value: impl Into<Value>) -> &mut Self {
        let key = key.into();
        let value = value.into();
        if let Some(pos) = self.0.iter().position(|(k, _)| *k == key) {
            self.0[pos].1 = value;
            let mut index = 0;
            self.0.retain(|(k, _)| {
                let keep = *k != key || index == pos;
                index += 1;
                keep
            });
        } else {
            self.0.push((key, value));
        }
        self
    }
    /// Like [`Keyword::put`], but the entry becomes the first one. This is what `Keyword.put/3` does
    /// in Elixir. The order of constraints is the order of their errors.
    pub fn put_first(&mut self, key: impl Into<Atom>, value: impl Into<Value>) -> &mut Self {
        let key = key.into();
        self.0.retain(|(k, _)| *k != key);
        self.0.insert(0, (key, value.into()));
        self
    }
    /// Adds a value, unless the key exists.
    pub fn put_new(&mut self, key: impl Into<Atom>, value: impl Into<Value>) -> &mut Self {
        let key = key.into();
        if !self.has_key(key) {
            self.0.push((key, value.into()));
        }
        self
    }
    /// Builder style [`Keyword::put`].
    pub fn with(mut self, key: impl Into<Atom>, value: impl Into<Value>) -> Self {
        self.put(key, value);
        self
    }
    /// Removes a key, and returns its first value.
    pub fn delete(&mut self, key: impl Into<Atom>) -> Option<Value> {
        let key = key.into();
        let found = self.get(key).cloned();
        self.0.retain(|(k, _)| *k != key);
        found
    }
    /// `Keyword.merge/2`: entries of `other` win, and come last.
    pub fn merge(mut self, other: &Keyword) -> Self {
        self.0.retain(|(k, _)| !other.has_key(*k));
        self.0.extend(other.iter().cloned());
        self
    }
    /// Only the entries with these keys.
    pub fn take(&self, keys: &[&str]) -> Self {
        Keyword(self.0.iter().filter(|(k, _)| keys.contains(&k.as_str())).cloned().collect())
    }
    /// The entries without these keys.
    pub fn drop_keys(&self, keys: &[&str]) -> Self {
        Keyword(self.0.iter().filter(|(k, _)| !keys.contains(&k.as_str())).cloned().collect())
    }
    pub fn keys(&self) -> impl Iterator<Item = Atom> + '_ {
        self.0.iter().map(|(k, _)| *k)
    }
    pub fn iter(&self) -> std::slice::Iter<'_, (Atom, Value)> {
        self.0.iter()
    }
    pub fn get_bool(&self, key: impl Into<Atom>) -> Option<bool> {
        self.get(key).and_then(Value::as_bool)
    }
    pub fn get_int(&self, key: impl Into<Atom>) -> Option<i128> {
        self.get(key).and_then(Value::as_int)
    }
    pub fn get_atom(&self, key: impl Into<Atom>) -> Option<Atom> {
        self.get(key).and_then(Value::as_atom)
    }
    pub fn get_str(&self, key: impl Into<Atom>) -> Option<&str> {
        self.get(key).and_then(Value::as_str)
    }
    pub fn get_list(&self, key: impl Into<Atom>) -> Option<&[Value]> {
        self.get(key).and_then(Value::as_list)
    }
    /// A nested keyword list. Maps with atom keys are not converted.
    pub fn get_keyword(&self, key: impl Into<Atom>) -> Option<&Keyword> {
        self.get(key).and_then(Value::as_keyword)
    }
}

impl fmt::Debug for Keyword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[")?;
        for (i, (k, v)) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{}: {v:?}", k.as_key())?;
        }
        f.write_str("]")
    }
}
impl<K: Into<Atom>, V: Into<Value>> FromIterator<(K, V)> for Keyword {
    fn from_iter<T: IntoIterator<Item = (K, V)>>(iter: T) -> Self {
        Keyword(iter.into_iter().map(|(k, v)| (k.into(), v.into())).collect())
    }
}
impl<K: Into<Atom>, V: Into<Value>, const N: usize> From<[(K, V); N]> for Keyword {
    fn from(value: [(K, V); N]) -> Self {
        value.into_iter().collect()
    }
}
impl IntoIterator for Keyword {
    type Item = (Atom, Value);
    type IntoIter = std::vec::IntoIter<(Atom, Value)>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
impl<'a> IntoIterator for &'a Keyword {
    type Item = &'a (Atom, Value);
    type IntoIter = std::slice::Iter<'a, (Atom, Value)>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// Builds a [`Keyword`](crate::Keyword): `kw!{ min_length: 3, allow_empty: false }`.
///
/// Keys that are not Rust identifiers can be written as string literals:
/// `kw!{ "allow_empty?": true }`.
#[macro_export]
macro_rules! kw {
    () => { $crate::Keyword::new() };
    ($($key:tt : $value:expr),+ $(,)?) => {
        $crate::Keyword(::std::vec![$(($crate::__kw_key!($key), $crate::Value::from($value))),+])
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __kw_key {
    ($key:ident) => {
        $crate::atom!(::std::stringify!($key))
    };
    ($key:literal) => {
        $crate::atom!($key)
    };
}
