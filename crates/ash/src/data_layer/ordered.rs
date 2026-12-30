//! Reading the first records of a table in memory that already has the order of a query.
//!
//! Tables are ordered maps from primary keys to rows. A query that is sorted by primary key, like
//! the ones for each batch of a stream, only has to look at the rows after its keyset, until it has
//! as many records as it needs.

use super::memory::{Row, cast_row};
use crate::error::Result;
use crate::expr::{BoolOp, Operator, RefField};
use crate::filter::{Filter, fetch_simple_equality_predicate};
use crate::sort::Sort;
use crate::types::{self, StorageType};
use crate::{Atom, Expr, Record, Resource, Value};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ops::{Bound, Deref, DerefMut};
use std::sync::Arc;

/// Counts how often a value may have been changed.
#[derive(Default)]
pub struct Versioned<T> {
    value: T,
    version: u64,
}
impl<T> Versioned<T> {
    pub fn new(value: T) -> Self {
        Versioned { value, version: 0 }
    }
    pub fn version(&self) -> u64 {
        self.version
    }
}
impl<T> Deref for Versioned<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}
impl<T> DerefMut for Versioned<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.version += 1;
        &mut self.value
    }
}

/// Some rows, and the version of the table that they were read from.
pub struct Chunk<K> {
    pub rows: Vec<(K, Arc<Row>)>,
    pub version: u64,
}
/// Reads at most `count` rows from `start` on, with what a transaction wrote over what is stored.
pub fn read_chunk<K: Ord + Clone>(
    stored: &Versioned<BTreeMap<K, Arc<Row>>>,
    written: Option<&BTreeMap<K, Option<Arc<Row>>>>,
    start: Bound<K>,
    descending: bool,
    count: usize,
) -> Chunk<K> {
    fn next<I: DoubleEndedIterator>(iter: &mut I, descending: bool) -> Option<I::Item> {
        if descending { iter.next_back() } else { iter.next() }
    }
    let range = match descending {
        true => (Bound::Unbounded, start),
        false => (start, Bound::Unbounded),
    };
    let empty = BTreeMap::new();
    let mut stored_rows = stored.range(range.clone());
    let mut written_rows = written.unwrap_or(&empty).range(range);
    let mut row = next(&mut stored_rows, descending);
    let mut change = next(&mut written_rows, descending);
    let mut rows = vec![];
    while rows.len() < count {
        let order = match (&row, &change) {
            (None, None) => break,
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (Some((row, _)), Some((change, _))) if descending => change.cmp(row),
            (Some((row, _)), Some((change, _))) => row.cmp(change),
        };
        if order == Ordering::Less {
            rows.extend(row.map(|(key, row)| (key.clone(), row.clone())));
        } else if let Some((key, Some(row))) = change {
            rows.push((key.clone(), row.clone()));
        }
        if order.is_le() {
            row = next(&mut stored_rows, descending);
        }
        if order.is_ge() {
            change = next(&mut written_rows, descending);
        }
    }
    Chunk { rows, version: stored.version() }
}

/// How to go through a table to find the records of a query in their order.
#[derive(Debug, PartialEq)]
pub struct Scan {
    descending: bool,
    /// All matching keys are in this place or later.
    start: Option<Place>,
}
/// A place in the order of the keys: right before or right after all keys that start with some
/// values.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    values: Vec<Value>,
    after: bool,
}
impl Scan {
    /// `None` when the query is not sorted by exactly the primary key, when the order of the
    /// table may be another one, or when the filter has to look at all records.
    pub fn new(resource: Resource, sort: &Sort, filter: Option<&Filter>) -> Option<Self> {
        let filter = filter.and_then(|filter| filter.expression.as_ref());
        if filter.is_some_and(super::memory::raises) {
            return None;
        }
        let keys = resource.primary_key();
        let descending = !sort.first()?.order.is_ascending();
        let is_key = |(item, key): (&crate::sort::SortItem, &Atom)| {
            matches!(&item.field, RefField::Name(_) | RefField::Attribute(_))
                && item.field.name() == *key
                && item.order.is_ascending() != descending
        };
        if sort.len() != keys.len() || !sort.iter().zip(keys).all(is_key) {
            return None;
        }
        let mut fields = vec![];
        for key in keys {
            let attribute = resource.attribute(*key)?;
            let storage = types::storage_type(&attribute.type_, &attribute.constraints);
            if !matches!(storage, StorageType::Uuid | StorageType::String | StorageType::Integer)
                || !types::simple_equality(&attribute.type_)
            {
                return None;
            }
            fields.push((*key, storage));
        }
        let start = filter.and_then(|expr| Place::of_first(expr, &fields, descending));
        Some(Scan { descending, start })
    }

    /// Finds the first `needed` records. `key` makes a key, or the beginning of one, from its
    /// values, `read` reads rows, and `filter` keeps the records that match.
    pub fn run<K: Clone>(
        &self,
        resource: Resource,
        needed: usize,
        key: impl Fn(Vec<Value>) -> K,
        mut read: impl FnMut(Bound<K>, bool, usize) -> Result<Chunk<K>>,
        mut filter: impl FnMut(Vec<Record>) -> Result<Vec<Record>>,
    ) -> Result<Vec<Record>> {
        let first = match &self.start {
            None => Bound::Unbounded,
            Some(Place { values, after }) => {
                let complete = values.len() == resource.primary_key().len();
                match (complete, after) {
                    (true, true) => Bound::Excluded(key(values.clone())),
                    // A part of a key comes before all keys that start with it.
                    (false, _) if self.descending => Bound::Unbounded,
                    _ => Bound::Included(key(values.clone())),
                }
            }
        };
        let mut start = first.clone();
        let mut version = None;
        let mut count = needed;
        let mut found = vec![];
        while found.len() < needed {
            let chunk = read(start, self.descending, count)?;
            if version.is_some_and(|version| version != chunk.version) {
                // Somebody wrote in between, so the parts do not belong together. Read it at once.
                (start, version, count) = (first.clone(), None, usize::MAX);
                found.clear();
                continue;
            }
            version = Some(chunk.version);
            let complete = chunk.rows.len() < count;
            let Some((last, _)) = chunk.rows.last() else { break };
            start = Bound::Excluded(last.clone());
            let records = chunk.rows.iter().map(|(_, row)| cast_row(row, resource));
            found.extend(filter(records.collect::<Result<_>>()?)?);
            if complete {
                break;
            }
            count = count.saturating_mul(2);
        }
        found.truncate(needed);
        Ok(found)
    }
}
impl Place {
    /// Finds out from a filter where the first matching key can be. `fields` are those of the key
    /// that are left to look at.
    fn of_first(expr: &Expr, fields: &[(Atom, StorageType)], descending: bool) -> Option<Self> {
        let (field, rest) = fields.split_first()?;
        if let Some(value) = fetch_simple_equality_predicate(expr, field.0) {
            let further = Place::of_first(expr, rest, descending);
            let mut place = further.unwrap_or(Place { values: vec![], after: false });
            place.values.insert(0, comparable(field, value)?);
            return Some(place);
        }
        match expr {
            Expr::Bool(op, left, right) => {
                let left = Place::of_first(left, fields, descending);
                let right = Place::of_first(right, fields, descending);
                match (op, left, right) {
                    (BoolOp::And, Some(left), Some(right)) => {
                        Some(if left.is_later(&right, descending) { left } else { right })
                    }
                    (BoolOp::And, left, right) => left.or(right),
                    (_, Some(left), Some(right)) => {
                        Some(if left.is_later(&right, descending) { right } else { left })
                    }
                    _ => None,
                }
            }
            Expr::Op(op) => {
                let Expr::Ref(reference) = &op.left else { return None };
                if !reference.relationship_path.is_empty() || reference.name() != field.0 {
                    return None;
                }
                let after = match (op.op, descending) {
                    (Operator::GreaterThan, false) | (Operator::LessThan, true) => true,
                    (Operator::GreaterThanOrEqual, false) | (Operator::LessThanOrEqual, true) => {
                        false
                    }
                    _ => return None,
                };
                Some(Place { values: vec![comparable(field, op.right.to_value()?)?], after })
            }
            _ => None,
        }
    }
    fn is_later(&self, other: &Place, descending: bool) -> bool {
        for (own, other) in self.values.iter().zip(&other.values) {
            match if descending { other.cmp(own) } else { own.cmp(other) } {
                Ordering::Equal => {}
                order => return order == Ordering::Greater,
            }
        }
        match self.values.len().cmp(&other.values.len()) {
            Ordering::Equal => self.after && !other.after,
            // The shorter one is before or after everything that starts like the longer one.
            Ordering::Less => self.after,
            Ordering::Greater => !other.after,
        }
    }
}
/// The value, unless it could be compared in another way than the order of the keys.
fn comparable((_, storage): &(Atom, StorageType), value: Value) -> Option<Value> {
    let is_exact = matches!(
        (storage, &value),
        (StorageType::Uuid | StorageType::String, Value::Str(_))
            | (StorageType::Integer, Value::Int(_))
    );
    is_exact.then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Query;
    use crate::resource::{Attribute, ResourceDsl};
    use std::sync::LazyLock;

    static LINE: LazyLock<Resource> = LazyLock::new(|| {
        let key = |name: &str, type_: &str| Attribute {
            primary_key: true,
            allow_nil: false,
            ..Attribute::new(name, type_)
        };
        ResourceDsl::new("OrderedUnitLine")
            .add(key("order", "integer"))
            .add(key("item", "string"))
            .add(Attribute::new("amount", "integer"))
            .build()
            .unwrap()
    });
    fn scan(filter: Expr, sort: &[(&str, crate::sort::SortOrder)]) -> Option<Scan> {
        let query = Query::new(*LINE).filter(filter).sort(sort.to_vec());
        assert!(query.valid, "{:?}", query.errors);
        Scan::new(*LINE, &query.sort, query.filter.as_ref())
    }
    /// A comparison of a field with a value.
    fn is(field: &str, operator: &str, value: impl Into<Value>) -> Expr {
        Expr::op(operator, Expr::field(field), Expr::Value(value.into()))
    }
    use crate::sort::SortOrder::{Asc, Desc};
    const ASCENDING: &[(&str, crate::sort::SortOrder)] = &[("order", Asc), ("item", Asc)];
    const DESCENDING: &[(&str, crate::sort::SortOrder)] = &[("order", Desc), ("item", Desc)];

    #[test]
    fn filters_tell_where_to_start() {
        let place = |values: &[Value], after| Some(Place { values: values.to_vec(), after });
        let start = |filter: Expr, sort| scan(filter, sort).unwrap().start;
        let one = Value::from(1);
        let keyset = || is("order", ">", 1).or(is("order", "==", 1).and(is("item", ">", "a")));
        assert_eq!(start(keyset(), ASCENDING), place(&[one.clone(), "a".into()], true));
        assert_eq!(start(keyset(), DESCENDING), None);
        let filtered = keyset().and(is("amount", ">", 3)).and(is("order", ">", 0));
        assert_eq!(start(filtered, ASCENDING), place(&[one.clone(), "a".into()], true));
        let before = is("order", "<", 1).or(is("order", "==", 1).and(is("item", "<", "a")));
        assert_eq!(start(before, DESCENDING), place(&[one.clone(), "a".into()], true));
        assert_eq!(start(is("order", ">", 1), ASCENDING), place(std::slice::from_ref(&one), true));
        let either = is("order", ">=", 1).or(is("order", ">", 3));
        assert_eq!(start(either, ASCENDING), place(&[one], false));
        assert_eq!(start(is("order", ">", 1).or(is("amount", ">", 1)), ASCENDING), None);
        assert_eq!(start(is("item", ">", "a"), ASCENDING), None);
    }

    #[test]
    fn only_the_order_of_the_table_can_be_used() {
        assert!(scan(Expr::from(true), &[("order", Asc), ("item", Desc)]).is_none());
        assert!(scan(Expr::from(true), &[("item", Asc), ("order", Asc)]).is_none());
        assert!(scan(Expr::from(true), &[("order", Asc)]).is_none());
        assert!(scan(Expr::from(true), &[]).is_none());
    }

    /// The versions that the table has at each read, and how many rows each read asks for.
    fn read(versions: &[u64], needed: usize) -> (usize, Vec<usize>) {
        let mut stored = Versioned::<BTreeMap<_, _>>::default();
        for order in 0..100 {
            let row = Row::from_iter([
                (Atom::new("order"), Value::from(order)),
                (Atom::new("item"), Value::from("a")),
            ]);
            stored.insert(vec![Value::from(order), "a".into()], Arc::new(row));
        }
        let mut counts = vec![];
        let read = |start, descending, count| {
            let version = *versions.get(counts.len()).or(versions.last()).unwrap();
            counts.push(count);
            Ok(Chunk { version, ..read_chunk(&stored, None, start, descending, count) })
        };
        let every_fifth = |records: Vec<Record>| {
            let matches = |record: &Record| record["order"].as_int().unwrap() % 5 == 0;
            Ok(records.into_iter().filter(matches).collect())
        };
        let scan = scan(is("order", ">", 9), ASCENDING).unwrap();
        let found = scan.run(*LINE, needed, |values| values, read, every_fifth).unwrap();
        assert!(found.iter().zip(2..).all(|(r, i)| r["order"] == Value::from(i * 5)), "{found:?}");
        (found.len(), counts)
    }
    #[test]
    fn reads_no_more_than_needed() {
        assert_eq!(read(&[1], 4), (4, vec![4, 8, 16]));
        assert_eq!(read(&[1], 50), (18, vec![50, 100]));
        // A table that changes in between is read at once.
        assert_eq!(read(&[1, 2], 4), (4, vec![4, 8, usize::MAX]));
        assert_eq!(read(&[1, 2, 3, 4], 4), (4, vec![4, 8, usize::MAX]));
    }
}
