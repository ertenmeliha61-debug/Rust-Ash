//! Building generators out of other generators (the part of `StreamData` that Ash needs).

use super::Gen;
use crate::{Map, Value};
use rand::Rng;
use rand::rngs::StdRng;
use std::collections::BTreeMap;
use std::ops::RangeInclusive;

/// How often [`Gen::filter`] tries again before it gives up.
const MAX_FILTER_TRIES: usize = 1000;
/// The longest list or string that is generated when there is no limit.
const DEFAULT_MAX_LENGTH: usize = 20;

/// The characters of [`Gen::string`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StringKind {
    /// `a-z`, `A-Z`, `0-9`
    Alphanumeric,
    /// Printable ASCII, including space.
    Ascii,
    /// Any printable character.
    Printable,
    /// Any valid UTF-8.
    Utf8,
}
impl StringKind {
    fn char(self, rng: &mut StdRng) -> char {
        const ALPHANUMERIC: &[u8] =
            b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
        match self {
            StringKind::Alphanumeric => {
                ALPHANUMERIC[rng.random_range(0..ALPHANUMERIC.len())] as char
            }
            StringKind::Ascii => rng.random_range(' '..='~'),
            StringKind::Printable => match rng.random_range(0..4) {
                0 => rng.random_range('\u{a1}'..='\u{17f}'),
                1 => rng.random_range('\u{4e00}'..='\u{9fa5}'),
                _ => rng.random_range(' '..='~'),
            },
            StringKind::Utf8 => match rng.random_range(0..3) {
                0 => rng.random::<char>(),
                _ => rng.random_range('\0'..='\u{7f}'),
            },
        }
    }
}

/// Generators of [`Value`]s.
impl Gen {
    /// Always the same value.
    pub fn constant(value: impl Into<Value>) -> Self {
        let value = value.into();
        Gen::new(move |_| value.clone())
    }
    pub fn boolean() -> Self {
        Gen::new(|rng| Value::Bool(rng.random()))
    }
    pub fn integer(range: RangeInclusive<i128>) -> Self {
        assert!(!range.is_empty(), "can not generate an integer in the empty range {range:?}");
        Gen::new(move |rng| Value::Int(rng.random_range(range.clone())))
    }
    pub fn float(range: RangeInclusive<f64>) -> Self {
        assert!(!range.is_empty(), "can not generate a float in the empty range {range:?}");
        Gen::new(move |rng| Value::Float(rng.random_range(range.clone())))
    }
    /// A string with a length, in characters, in the given range.
    pub fn string(kind: StringKind, length: RangeInclusive<usize>) -> Self {
        assert!(!length.is_empty(), "can not generate a string of an empty range of lengths");
        Gen::new(move |rng| {
            let length = rng.random_range(length.clone());
            Value::from((0..length).map(|_| kind.char(rng)).collect::<String>())
        })
    }
    /// A string of characters in the given ranges.
    pub fn string_of(characters: Vec<RangeInclusive<char>>, length: RangeInclusive<usize>) -> Self {
        assert!(!characters.is_empty(), "can not generate a string without characters");
        Gen::new(move |rng| {
            let length = rng.random_range(length.clone());
            let character = |_| {
                let range = characters[rng.random_range(0..characters.len())].clone();
                rng.random_range(range)
            };
            Value::from((0..length).map(character).collect::<String>())
        })
    }
    /// Alphanumeric strings of a reasonable length.
    pub fn alphanumeric() -> Self {
        Gen::string(StringKind::Alphanumeric, 1..=DEFAULT_MAX_LENGTH)
    }
    /// A binary with a length, in bytes, in the given range.
    pub fn binary(length: RangeInclusive<usize>) -> Self {
        Gen::new(move |rng| {
            let length = rng.random_range(length.clone());
            Value::binary((0..length).map(|_| rng.random::<u8>()).collect::<Vec<u8>>())
        })
    }
    /// One of the given values.
    pub fn member_of(values: impl IntoIterator<Item = impl Into<Value>>) -> Self {
        let values: Vec<Value> = values.into_iter().map(Into::into).collect();
        assert!(!values.is_empty(), "can not pick a member of nothing");
        Gen::new(move |rng| values[rng.random_range(0..values.len())].clone())
    }
    /// A list with a length in the given range.
    pub fn list_of(item: impl Into<Gen>, length: RangeInclusive<usize>) -> Self {
        let item = item.into();
        assert!(!length.is_empty(), "can not generate a list of an empty range of lengths");
        Gen::new(move |rng| {
            let length = rng.random_range(length.clone());
            Value::list((0..length).map(|_| item.generate(rng)).collect::<Vec<_>>())
        })
    }
    /// A tuple with one value of each generator.
    pub fn tuple(items: Vec<Gen>) -> Self {
        Gen::new(move |rng| {
            Value::tuple(items.iter().map(|item| item.generate(rng)).collect::<Vec<_>>())
        })
    }
    /// A map with every key. Values that are not generators are constants.
    pub fn fixed_map(entries: impl Into<Map>) -> Self {
        Gen::map_of(entries, Map::new()).map(Value::from)
    }
    /// A map with a random subset of the keys.
    pub fn optional_map(entries: impl Into<Map>) -> Self {
        Gen::map_of(Map::new(), entries).map(Value::from)
    }
    /// A map where only the `optional` keys may be missing (`Ash.Generator.mixed_map/2`).
    pub fn mixed_map(entries: impl Into<Map>, optional: &[impl AsRef<str>]) -> Self {
        let is_optional = |key: &Value| {
            key.as_text().is_some_and(|key| optional.iter().any(|name| name.as_ref() == key))
        };
        let (optional, required): (Vec<_>, Vec<_>) =
            entries.into().into_iter().partition(|(key, _)| is_optional(key));
        Gen::map_of(required.into_iter().collect::<Map>(), optional.into_iter().collect::<Map>())
            .map(Value::from)
    }
    /// Maps with all of the `required` entries, and some of the `optional` ones.
    pub fn map_of(required: impl Into<Map>, optional: impl Into<Map>) -> Gen<Map> {
        let generators = |map: Map| -> BTreeMap<Value, Gen> {
            map.into_iter().map(|(key, value)| (key, Gen::from(value))).collect()
        };
        let (required, optional) = (generators(required.into()), generators(optional.into()));
        Gen::new(move |rng| {
            let mut map = Map::new();
            for (key, generator) in &required {
                map.insert(key.clone(), generator.generate(rng));
            }
            for (key, generator) in &optional {
                if rng.random() {
                    map.insert(key.clone(), generator.generate(rng));
                }
            }
            map
        })
    }
    /// `nil` some of the time.
    pub fn or_nil(self) -> Self {
        Gen::one_of(vec![Gen::constant(Value::Nil), self])
    }
}

/// Combinators for generators of anything.
impl<T: 'static> Gen<T> {
    /// Calls a function every time.
    pub fn repeatedly(f: impl Fn() -> T + Send + Sync + 'static) -> Self {
        Gen::new(move |_| f())
    }
    /// A value of one of the generators.
    pub fn one_of(generators: Vec<Gen<T>>) -> Self {
        assert!(!generators.is_empty(), "can not pick one of no generators");
        Gen::new(move |rng| {
            let index = rng.random_range(0..generators.len());
            generators[index].generate(rng)
        })
    }
    /// Like [`Gen::one_of`], where a generator with a higher weight is picked more often.
    pub fn frequency(generators: Vec<(u32, Gen<T>)>) -> Self {
        let total: u32 = generators.iter().map(|(weight, _)| weight).sum();
        assert!(total > 0, "at least one generator needs a weight");
        Gen::new(move |rng| {
            let mut at = rng.random_range(0..total);
            for (weight, generator) in &generators {
                if at < *weight {
                    return generator.generate(rng);
                }
                at -= weight;
            }
            unreachable!("the position is smaller than the sum of all weights")
        })
    }
    pub fn map<U: 'static>(self, f: impl Fn(T) -> U + Send + Sync + 'static) -> Gen<U> {
        Gen::new(move |rng| f(self.generate(rng)))
    }
    /// Generates with the generator that `f` makes from a value.
    pub fn bind<U: 'static>(self, f: impl Fn(T) -> Gen<U> + Send + Sync + 'static) -> Gen<U> {
        Gen::new(move |rng| {
            let value = self.generate(rng);
            f(value).generate(rng)
        })
    }
    /// Only values that match. Panics when it can not find one.
    pub fn filter(self, f: impl Fn(&T) -> bool + Send + Sync + 'static) -> Self {
        Gen::new(move |rng| {
            (0..MAX_FILTER_TRIES).map(|_| self.generate(rng)).find(|value| f(value)).unwrap_or_else(
                || {
                    panic!(
                        "failed to generate a value that matches the filter in \
                         {MAX_FILTER_TRIES} tries; the filter is too narrow"
                    )
                },
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{list, map};

    #[test]
    fn values_stay_in_their_range() {
        for value in Gen::integer(3..=5).sample_many(100) {
            assert!((3..=5).contains(&value.as_int().unwrap()));
        }
        for value in Gen::float(0.5..=1.5).sample_many(100) {
            assert!((0.5..=1.5).contains(&value.as_f64().unwrap()));
        }
        for value in Gen::string(StringKind::Alphanumeric, 2..=4).sample_many(100) {
            let text = value.as_str().unwrap();
            assert!((2..=4).contains(&text.chars().count()));
            assert!(text.chars().all(|c| c.is_ascii_alphanumeric()));
        }
        for value in Gen::list_of(Gen::boolean(), 1..=3).sample_many(100) {
            assert!((1..=3).contains(&value.as_list().unwrap().len()));
        }
    }

    #[test]
    fn seeds_are_reproducible() {
        let generator = Gen::string(StringKind::Utf8, 0..=30);
        assert_eq!(generator.sample_seeded(7, 10), generator.sample_seeded(7, 10));
    }

    #[test]
    fn maps_mix_constants_and_generators() {
        let generator =
            Gen::mixed_map(map! { a: 1, b: Gen::member_of([2, 3]), c: Gen::boolean() }, &["c"]);
        let maps = generator.sample_many(100);
        for value in &maps {
            let map = value.as_map().unwrap();
            assert_eq!(map.get_atom("a"), Some(&Value::from(1)));
            assert!(map.get_atom("b").unwrap().as_int().unwrap() >= 2);
        }
        assert!(maps.iter().any(|m| m.as_map().unwrap().has_name("c")));
        assert!(maps.iter().any(|m| !m.as_map().unwrap().has_name("c")));
    }

    #[test]
    fn combinators_compose() {
        let generator = Gen::integer(1..=3)
            .bind(|length| Gen::list_of(Gen::constant("x"), 0..=length.as_int().unwrap() as usize))
            .filter(|list| !list.as_list().unwrap().is_empty())
            .map(|list| list.as_list().unwrap().len());
        assert!(generator.sample_many(100).into_iter().all(|length| (1..=3).contains(&length)));
        assert_eq!(Gen::from(list![1, 2]).sample(), list![1, 2]);
        assert_eq!(
            Gen::frequency(vec![(0, Gen::constant(1)), (5, Gen::constant(2))]).sample(),
            Value::from(2)
        );
    }

    #[test]
    #[should_panic(expected = "too narrow")]
    fn impossible_filters_give_up() {
        Gen::boolean().filter(|_| false).sample();
    }
}
