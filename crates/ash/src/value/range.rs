//! Relations between ranges (`Ash.Range`). They follow PostgreSQL's ranges: every range contains
//! the empty range, and they sort by their lower, then by their upper bound.

use super::{Bounds, Range, Value};
use crate::comparable;
use std::cmp::Ordering;

/// Allen's thirteen interval relations, from furthest before to furthest after.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RangeRelation {
    Precedes,
    Meets,
    Overlaps,
    FinishedBy,
    Contains,
    Starts,
    Equals,
    StartedBy,
    During,
    Finishes,
    OverlappedBy,
    MetBy,
    PrecededBy,
}
impl RangeRelation {
    pub const ALL: [RangeRelation; 13] = [
        RangeRelation::Precedes,
        RangeRelation::Meets,
        RangeRelation::Overlaps,
        RangeRelation::FinishedBy,
        RangeRelation::Contains,
        RangeRelation::Starts,
        RangeRelation::Equals,
        RangeRelation::StartedBy,
        RangeRelation::During,
        RangeRelation::Finishes,
        RangeRelation::OverlappedBy,
        RangeRelation::MetBy,
        RangeRelation::PrecededBy,
    ];
    pub fn as_str(&self) -> &'static str {
        match self {
            RangeRelation::Precedes => "precedes",
            RangeRelation::Meets => "meets",
            RangeRelation::Overlaps => "overlaps",
            RangeRelation::FinishedBy => "finished_by",
            RangeRelation::Contains => "contains",
            RangeRelation::Starts => "starts",
            RangeRelation::Equals => "equals",
            RangeRelation::StartedBy => "started_by",
            RangeRelation::During => "during",
            RangeRelation::Finishes => "finishes",
            RangeRelation::OverlappedBy => "overlapped_by",
            RangeRelation::MetBy => "met_by",
            RangeRelation::PrecededBy => "preceded_by",
        }
    }
}

impl Bounds {
    pub fn new(lower_inclusive: bool, upper_inclusive: bool) -> Self {
        match (lower_inclusive, upper_inclusive) {
            (true, false) => Bounds::IncludeLower,
            (true, true) => Bounds::Inclusive,
            (false, false) => Bounds::Exclusive,
            (false, true) => Bounds::IncludeUpper,
        }
    }
    pub fn lower_inclusive(&self) -> bool {
        matches!(self, Bounds::IncludeLower | Bounds::Inclusive)
    }
    pub fn upper_inclusive(&self) -> bool {
        matches!(self, Bounds::IncludeUpper | Bounds::Inclusive)
    }
    /// `"[)"`, `"[]"`, `"()"` or `"(]"`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Bounds::IncludeLower => "[)",
            Bounds::Inclusive => "[]",
            Bounds::Exclusive => "()",
            Bounds::IncludeUpper => "(]",
        }
    }
    /// The reverse of [`Bounds::as_str`].
    pub fn parse(text: &str) -> Option<Self> {
        [Bounds::IncludeLower, Bounds::Inclusive, Bounds::Exclusive, Bounds::IncludeUpper]
            .into_iter()
            .find(|bounds| bounds.as_str() == text)
    }
}

/// Where the end of `left` is relative to the start of `right`.
enum Seam {
    Gap,
    Meets,
    Shares,
}

impl Range {
    /// `[lower, upper)`. `nil` bounds are infinite.
    pub fn new(lower: impl Into<Value>, upper: impl Into<Value>) -> Self {
        Range {
            lower: lower.into().into_option(),
            upper: upper.into().into_option(),
            bounds: Bounds::IncludeLower,
            empty: false,
        }
    }
    pub fn with_bounds(mut self, bounds: Bounds) -> Self {
        self.bounds = bounds;
        self
    }
    /// The range that holds no values.
    pub fn empty() -> Self {
        Range { empty: true, ..Default::default() }
    }
    /// Whether the range holds no values: marked as empty, or with bounds that hold nothing, such
    /// as `[3, 1)` and `[1, 1)`.
    pub fn is_empty(&self) -> bool {
        if self.empty {
            return true;
        }
        match (&self.lower, &self.upper) {
            (Some(lower), Some(upper)) => match comparable::compare(lower, upper) {
                Ordering::Less => false,
                Ordering::Equal => self.bounds != Bounds::Inclusive,
                Ordering::Greater => true,
            },
            _ => false,
        }
    }
    /// Whether `value`, which can be another range, lies within the range.
    pub fn contains(&self, value: &Value) -> bool {
        match value {
            Value::Range(range) => self.contains_range(range),
            value => self.contains_value(value),
        }
    }
    pub fn contains_range(&self, other: &Range) -> bool {
        use RangeRelation::*;
        other.is_empty()
            || matches!(self.relation(other), Some(Contains | StartedBy | FinishedBy | Equals))
    }
    fn contains_value(&self, value: &Value) -> bool {
        let above_lower =
            self.lower.as_ref().is_none_or(|lower| match comparable::compare(value, lower) {
                Ordering::Greater => true,
                Ordering::Equal => self.bounds.lower_inclusive(),
                Ordering::Less => false,
            });
        let below_upper =
            self.upper.as_ref().is_none_or(|upper| match comparable::compare(value, upper) {
                Ordering::Less => true,
                Ordering::Equal => self.bounds.upper_inclusive(),
                Ordering::Greater => false,
            });
        !self.is_empty() && above_lower && below_upper
    }
    /// Whether the ranges share a value.
    pub fn intersects(&self, other: &Range) -> bool {
        !self.is_empty()
            && !other.is_empty()
            && matches!(self.seam(other), Seam::Shares)
            && matches!(other.seam(self), Seam::Shares)
    }
    /// Whether one range starts where the other ends, without a gap or a shared value.
    pub fn is_adjacent(&self, other: &Range) -> bool {
        matches!(self.relation(other), Some(RangeRelation::Meets | RangeRelation::MetBy))
    }
    /// Which of Allen's relations this range has to `other`. `None` when either is empty.
    pub fn relation(&self, other: &Range) -> Option<RangeRelation> {
        use Ordering::*;
        use RangeRelation::*;
        if self.is_empty() || other.is_empty() {
            return None;
        }
        Some(match (self.seam(other), other.seam(self)) {
            (Seam::Gap, _) => Precedes,
            (Seam::Meets, _) => Meets,
            (_, Seam::Meets) => MetBy,
            (_, Seam::Gap) => PrecededBy,
            _ => match (self.compare_lower(other), self.compare_upper(other)) {
                (Less, Less) => Overlaps,
                (Less, Equal) => FinishedBy,
                (Less, Greater) => Contains,
                (Equal, Less) => Starts,
                (Equal, Equal) => Equals,
                (Equal, Greater) => StartedBy,
                (Greater, Less) => During,
                (Greater, Equal) => Finishes,
                (Greater, Greater) => OverlappedBy,
            },
        })
    }
    /// The sort order: empty ranges first, then by lower and upper bound. Unlike `Ord`, it compares
    /// the bounds as numbers, dates and so on.
    pub fn compare(&self, other: &Range) -> Ordering {
        match (self.is_empty(), other.is_empty()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => self.compare_lower(other).then_with(|| self.compare_upper(other)),
        }
    }
    fn compare_lower(&self, other: &Range) -> Ordering {
        match (&self.lower, &other.lower) {
            (None, None) => Ordering::Equal,
            (None, _) => Ordering::Less,
            (_, None) => Ordering::Greater,
            // `[1` starts before `(1`.
            (Some(left), Some(right)) => comparable::compare(left, right)
                .then_with(|| other.bounds.lower_inclusive().cmp(&self.bounds.lower_inclusive())),
        }
    }
    fn compare_upper(&self, other: &Range) -> Ordering {
        match (&self.upper, &other.upper) {
            (None, None) => Ordering::Equal,
            (None, _) => Ordering::Greater,
            (_, None) => Ordering::Less,
            // `5)` ends before `5]`.
            (Some(left), Some(right)) => comparable::compare(left, right)
                .then_with(|| self.bounds.upper_inclusive().cmp(&other.bounds.upper_inclusive())),
        }
    }
    /// Where this range ends compared to where `other` starts.
    fn seam(&self, other: &Range) -> Seam {
        let (Some(upper), Some(lower)) = (&self.upper, &other.lower) else {
            return Seam::Shares;
        };
        match comparable::compare(upper, lower) {
            Ordering::Less => Seam::Gap,
            Ordering::Greater => Seam::Shares,
            Ordering::Equal => {
                match (self.bounds.upper_inclusive(), other.bounds.lower_inclusive()) {
                    (true, true) => Seam::Shares,
                    (false, false) => Seam::Gap,
                    _ => Seam::Meets,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(text: &str) -> Range {
        let bounds = Bounds::parse(&format!("{}{}", &text[..1], &text[text.len() - 1..])).unwrap();
        let (lower, upper) = text[1..text.len() - 1].split_once(',').unwrap();
        let bound = |s: &str| s.parse::<i64>().ok();
        Range::new(bound(lower), bound(upper)).with_bounds(bounds)
    }

    #[test]
    fn emptiness() {
        for empty in ["[1,1)", "(1,1]", "(1,1)", "[3,1]"] {
            assert!(range(empty).is_empty(), "{empty}");
        }
        for not_empty in ["[1,1]", "[,1)", "[1,)", "(,)"] {
            assert!(!range(not_empty).is_empty(), "{not_empty}");
        }
        assert!(Range::empty().is_empty());
    }

    #[test]
    fn containment_of_values() {
        for (text, inside, outside) in [
            ("[1,5)", &[1, 4][..], &[0, 5][..]),
            ("[1,5]", &[1, 5], &[0, 6]),
            ("(1,5)", &[2, 4], &[1, 5]),
            ("(1,5]", &[5], &[1]),
            ("(,5)", &[-1000], &[5]),
            ("[1,)", &[1000], &[0]),
            ("(,)", &[0], &[]),
            // Nothing is in an empty range
            ("[5,5)", &[], &[5]),
            ("[9,5)", &[], &[5, 7, 9]),
        ] {
            let range = range(text);
            for value in inside {
                assert!(range.contains(&(*value).into()), "{value} in {text}");
            }
            for value in outside {
                assert!(!range.contains(&(*value).into()), "{value} not in {text}");
            }
        }
        let day = |text: &str| Value::from(crate::value::iso8601::parse_date(text).unwrap());
        let february = Range::new(day("2026-01-31"), day("2026-03-01"));
        assert!(february.contains(&day("2026-02-01")));
        assert!(!february.contains(&day("2026-03-02")));
    }

    #[test]
    fn containment() {
        assert!(range("[1,5)").contains(&1.into()));
        assert!(!range("(1,5)").contains(&1.into()));
        assert!(!range("[1,5)").contains(&5.into()));
        assert!(range("[1,5]").contains(&Value::Float(5.0)));
        assert!(range("(,)").contains(&7.into()));
        assert!(!Range::empty().contains(&7.into()));
        assert!(range("[1,5)").contains(&range("[1,3)").into()));
        assert!(range("[1,5)").contains(&range("[2,5)").into()));
        assert!(!range("[1,5)").contains(&range("[2,5]").into()));
        assert!(range("[1,5)").contains(&range("[2,3)").into()));
        assert!(range("[1,5)").contains(&range("[1,5)").into()));
        assert!(!range("[1,5)").contains(&range("[3,9)").into()));
        assert!(range("(,)").contains(&range("[1,5)").into()));
        assert!(!range("[1,5)").contains(&range("(,5)").into()));
        assert!(range("[1,5)").contains(&Range::empty().into()));
        assert!(!Range::empty().contains(&range("[1,5)").into()));
        assert!(Range::empty().contains(&Range::empty().into()));
    }

    #[test]
    fn intersection_and_adjacency() {
        for (left, right, intersect, adjacent) in [
            ("[1,5)", "[4,9)", true, false),
            ("[1,10)", "[3,5)", true, false),
            ("[1,3]", "[3,5)", true, false),
            ("(,3)", "[2,)", true, false),
            ("[1,)", "[1000,)", true, false),
            ("(,)", "[3,4)", true, false),
            // Exactly one of them has the value in the middle
            ("[1,5)", "[5,9)", false, true),
            ("(1,5)", "[5,9)", false, true),
            ("[1,5)", "[5,9]", false, true),
            ("[1,5]", "(5,9)", false, true),
            // Or none
            ("[1,5)", "(5,9)", false, false),
            ("(1,5)", "(5,9)", false, false),
            ("[1,5)", "[6,9)", false, false),
            ("[5,5)", "(,)", false, false),
            ("[5,5)", "[5,5)", false, false),
            ("[5,5)", "[1,5)", false, false),
        ] {
            let ranges = (range(left), range(right));
            for (left, right) in [(&ranges.0, &ranges.1), (&ranges.1, &ranges.0)] {
                assert_eq!(left.intersects(right), intersect, "{left:?} {right:?}");
                assert_eq!(left.is_adjacent(right), adjacent, "{left:?} {right:?}");
            }
        }
        assert!(!Range::empty().is_adjacent(&Range::empty()));
        let day = |text: &str| Value::from(crate::value::iso8601::parse_date(text).unwrap());
        let january = Range::new(day("2026-01-01"), day("2026-02-01"));
        let from_february = Range::new(day("2026-02-01"), Value::Nil);
        assert!(!january.intersects(&from_february));
        let from_last_day = Range::new(day("2026-01-31"), Value::Nil);
        assert!(from_last_day.intersects(&from_february) && from_last_day.intersects(&january));
    }

    #[test]
    fn allen_relations() {
        let cases = [
            ("[1,2)", "[3,5)", "precedes"),
            ("[1,3)", "[3,5)", "meets"),
            ("[1,4)", "[3,5)", "overlaps"),
            ("[1,5)", "[3,5)", "finished_by"),
            ("[1,9)", "[3,5)", "contains"),
            ("[3,4)", "[3,5)", "starts"),
            ("[3,5)", "[3,5)", "equals"),
            ("[3,)", "[3,5)", "started_by"),
            ("(3,4)", "[3,5)", "during"),
            ("[4,5)", "[3,5)", "finishes"),
            ("[4,9)", "[3,5)", "overlapped_by"),
            ("[5,9)", "[3,5)", "met_by"),
            ("(5,9)", "[3,5)", "preceded_by"),
        ];
        assert_eq!(cases.len(), RangeRelation::ALL.len());
        for (i, (left, right, expected)) in cases.into_iter().enumerate() {
            let relation = RangeRelation::ALL[i];
            assert_eq!(relation.as_str(), expected);
            assert_eq!(range(left).relation(&range(right)), Some(relation), "{left} {right}");
            // The other way round, it is as far from the end of the list
            let converse = RangeRelation::ALL[RangeRelation::ALL.len() - 1 - i];
            assert_eq!(range(right).relation(&range(left)), Some(converse), "{right} {left}");
        }
        let empty = range("[1,1)");
        assert_eq!(empty.relation(&range("[3,5)")), None);
        assert_eq!(range("[3,5)").relation(&empty), None);
        assert_eq!(empty.relation(&empty), None);
        for (left, right, relation) in [
            ("[1,5]", "[5,9)", RangeRelation::Overlaps),
            ("[1,5)", "(5,9)", RangeRelation::Precedes),
            ("(,)", "[1,5)", RangeRelation::Contains),
            ("[1,)", "[1,5)", RangeRelation::StartedBy),
            ("(,5)", "[1,5)", RangeRelation::FinishedBy),
        ] {
            assert_eq!(range(left).relation(&range(right)), Some(relation), "{left} {right}");
        }
    }

    #[test]
    fn sort_order() {
        for (left, right, expected) in [
            ("[1,9)", "[5,9)", Ordering::Less),
            ("[1,3)", "[1,9)", Ordering::Less),
            ("[1,9)", "[1,9)", Ordering::Equal),
            ("[1,5)", "(1,5)", Ordering::Less),
            ("[1,5)", "[1,5]", Ordering::Less),
            ("(,5)", "[1,5)", Ordering::Less),
            ("[1,)", "[1,5)", Ordering::Greater),
            ("(1,9)", "[1,3)", Ordering::Greater),
            ("[1,1)", "(,)", Ordering::Less),
            ("[1,1)", "[2,2)", Ordering::Equal),
        ] {
            let (left, right) = (range(left), range(right));
            assert_eq!(left.compare(&right), expected, "{left:?} {right:?}");
            assert_eq!(right.compare(&left), expected.reverse(), "{right:?} {left:?}");
            let values = (Value::from(left), Value::from(right));
            assert_eq!(comparable::compare(&values.0, &values.1), expected);
        }
        let mut ranges: Vec<Range> =
            ["(1,5)", "[1,5]", "[1,)", "[1,5)", "(,9)"].map(range).to_vec();
        ranges.push(Range::empty());
        ranges.sort_by(Range::compare);
        let mut sorted = vec![Range::empty()];
        sorted.extend(["(,9)", "[1,5)", "[1,5]", "[1,)", "(1,5)"].map(range));
        assert_eq!(ranges, sorted);
        assert_eq!(
            format!("{:?}", ranges[1]),
            "%Ash.Range{lower: nil, upper: 9, bounds: :\"()\", empty?: false}"
        );
    }
}
