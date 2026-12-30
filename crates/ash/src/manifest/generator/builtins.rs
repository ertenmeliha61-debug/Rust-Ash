//! The names and descriptions of the built in operators and functions. They are part of the JSON
//! representation, so they are the ones of the modules in Ash for Elixir.

use crate::expr::Operator;

/// The operators of filters, in the order of `Ash.Filter.builtin_operators/0`, with their module and
/// description.
pub(super) const OPERATORS: [(Operator, &str, &str); 15] = [
    (
        Operator::IsNil,
        "IsNil",
        "left is_nil true/false

This predicate matches if the left is nil when the right is `true` or if the
left is not nil when the right is `false`
",
    ),
    (
        Operator::Eq,
        "Eq",
        "left == right

The simplest operator, matches if the left and right are equal.

For comparison, this compares as mutually exclusive with other equality
and `is_nil` checks that have the same reference on the left side
",
    ),
    (
        Operator::NotEq,
        "NotEq",
        "left != right

In comparison, simplifies to `not(left == right)`
",
    ),
    (
        Operator::In,
        "In",
        r#"left in [1, 2, 3]

this predicate matches if the left is in the list on the right

For comparison, this simplifies to a set of "or equals", e.g
`{:or, {:or, {:or, left == 1}, left == 2}, left == 3}`
"#,
    ),
    (
        Operator::LessThan,
        "LessThan",
        "left < right

Does not simplify, but is used as the simplification value for
`Ash.Query.Operator.LessThanOrEqual`, `Ash.Query.Operator.GreaterThan` and
`Ash.Query.Operator.GreaterThanOrEqual`.

When comparing predicates, it is mutually exclusive with `Ash.Query.Operator.IsNil`.
Additionally, it compares as mutually inclusive with any `Ash.Query.Operator.Eq` and
any `Ash.Query.Operator.LessThan` who's right sides are less than it, and mutually
exclusive with any `Ash.Query.Operator.Eq` or `Ash.Query.Operator.GreaterThan` who's
right side's are greater than or equal to it.
",
    ),
    (
        Operator::GreaterThan,
        "GreaterThan",
        "left > right

In comparison, simplifies to `not(left < right + 1)`, so it will never need to be compared against.
",
    ),
    (
        Operator::LessThanOrEqual,
        "LessThanOrEqual",
        "left <= right

In comparison, simplifies to `left < right + 1`, so it will never need to be compared against.
",
    ),
    (
        Operator::GreaterThanOrEqual,
        "GreaterThanOrEqual",
        "left >= right

In comparison, simplifies to `not(left < right)`, so it will never need to be compared against.
",
    ),
    (Operator::AndThen, "Basic.And", ""),
    (Operator::OrElse, "Basic.Or", ""),
    (Operator::Concat, "Basic.Concat", ""),
    (Operator::Div, "Basic.Div", ""),
    (Operator::Minus, "Basic.Minus", ""),
    (Operator::Times, "Basic.Times", ""),
    (Operator::Plus, "Basic.Plus", ""),
];

/// The built in functions with their module and description.
pub(super) const FUNCTIONS: [(&str, &str, &str); 39] = [
    (
        "ago",
        "Ago",
        "Subtracts the given interval or Duration from the current time in UTC.

For example:
   deleted_at > ago(7, :day)
   deleted_at > ago(Duration.new!(day: 7))

Documentation + available intervals inspired by the corresponding ecto interval implementation
",
    ),
    (
        "at",
        "At",
        "Gets an element in the list by index
",
    ),
    (
        "composite_type",
        "CompositeType",
        "Constructs a composite type in a way that is natively understood by the data layer

To do this, provide a tuple matching the format expected by the type in question.
Check that type's documentation for this information.
",
    ),
    (
        "contains",
        "Contains",
        r#"Returns true if the first string contains the second.

Case insensitive strings are accounted for on either side.

   contains("foo", "fo")
   true

   contains(%Ash.CiString{:string "foo"}, "FoO")
   true

   contains("foo", %Ash.CiString{:string "FOO"})
   true
"#,
    ),
    (
        "count_nils",
        "CountNils",
        "Returns the count of nil.

    count_nil([nil, 1, nil]) # 2
",
    ),
    (
        "date_add",
        "DateAdd",
        "Adds the given interval or Duration to a date

For example:
   activates_at < date_add(today(), 7, :day)
   activates_at < date_add(today(), Duration.new!(day: 7))

When every argument is known (no references, no `today()`), the result is computed
before the expression reaches the data layer, so it is sent as a plain value.

Documentation + available intervals inspired by the corresponding ecto interval implementation
",
    ),
    (
        "datetime_add",
        "DateTimeAdd",
        "Adds the given interval or Duration to a datetime, in UTC

For example:
   activates_at < datetime_add(now(), 7, :day)
   activates_at < datetime_add(now(), Duration.new!(day:7))

When every argument is known (no references, no `now()`), the result is computed
before the expression reaches the data layer, so it is sent as a plain value.

Documentation + available intervals inspired by the corresponding ecto interval implementation
",
    ),
    (
        "fragment",
        "Fragment",
        r#"Embeds a raw data layer expression (e.g. SQL) in an Ash expression.

The first argument can be:

* A string, with `?` placeholders that are filled by the remaining arguments in order.
  Use `\?` for a literal question mark.
* A function, which is applied to the remaining arguments.
* An MFA (`{module, function, args}`), which is called with `args` followed by the remaining arguments.

For example:
   fragment("lower(?)", name)
"#,
    ),
    (
        "from_now",
        "FromNow",
        "Adds the given interval or Duration from the current time in UTC.

For example:
   expires_at < from_now(7, :day)
   expires_at < from_now(Duration.new!(day: 7))

Documentation + available intervals inspired by the corresponding ecto interval implementation
",
    ),
    (
        "get_path",
        "GetPath",
        "Gets the value at the provided path in the value, which must be a map or embed.

If you are using a datalayer that provides a `type` function (like AshPostgres), it is a good idea to
wrap your call in that function, e.g `type(author[:bio][:title], :string)`, since data layers that depend
on knowing types may not be able to infer the type from the path. Ash may eventually be able to figure out
the type, in the case that the path consists of only embedded attributes.

If an atom key is provided, access is *indiscriminate* of atoms vs strings. The atom key is checked first.
If a string key is provided, that is the only thing that is checked. If the value will or may be a struct, be sure to use atoms.

The data layer may handle this differently, for example, AshPostgres only checks
strings at the data layer (because that's all it can be in the database anyway).

Available in query expressions using bracket syntax, e.g `foo[:bar][:baz]`.
",
    ),
    (
        "has",
        "Has",
        "Returns true if the second argument is found in the first

   contains([1, 2, 3], 1)
   true

   contains([1, 2, 3], 4)
   false

   contains(nil, 1)
   nil
",
    ),
    (
        "is_distinct_from",
        "IsDistinctFrom",
        "is_distinct_from(left, right)

SQL's IS DISTINCT FROM operator.
Unlike `!=`, this operator treats NULL as a comparable value.

When both sides cannot return NULL, this simplifies to `!=` for better performance.
",
    ),
    (
        "is_nil",
        "IsNil",
        "true if the provided field is nil
",
    ),
    (
        "is_not_distinct_from",
        "IsNotDistinctFrom",
        "is_not_distinct_from(left, right)

SQL's IS NOT DISTINCT FROM operator (NULL-safe equality).
Unlike `==`, this operator treats NULL as equal to NULL.

When both sides cannot return NULL, this simplifies to `==` for better performance.
",
    ),
    (
        "if",
        "If",
        "If predicate is truthy, then the second argument is returned, otherwise the third.
",
    ),
    (
        "intersects",
        "Intersects",
        "Returns true if the two arguments intersect.

   intersects([1, 2, 3], [1])
   true

   intersects([1, 2, 3], [4])
   false

   intersects([1], nil)
   nil

   intersects(nil, [1])
   nil
",
    ),
    (
        "lazy",
        "Lazy",
        "Runs the provided MFA and returns the result as a known value.

Evaluated just before running the query.
",
    ),
    (
        "length",
        "Length",
        "Returns the length of a list attribute defined by the composite type `{:array, Type}`.

    length(roles)

If the attribute allows nils:

    length(roles || [])

",
    ),
    (
        "-",
        "Minus",
        "Negates the value
",
    ),
    (
        "now",
        "Now",
        "Returns the current datetime
",
    ),
    (
        "range_adjacent",
        "RangeAdjacent",
        "Returns true if two ranges are adjacent, meeting with no gap and no shared point.

The seam counts only when exactly one side includes it. Symmetric, and an empty
range is adjacent to nothing.

   range_adjacent(range1, range2)
",
    ),
    (
        "range_contains",
        "RangeContains",
        "Returns true if a range holds a value, which may be a point or another range.

An unbounded end holds everything beyond it, and an empty range holds no point. A
bound holds its own value only when it is inclusive.

   range_contains(range, value)
",
    ),
    (
        "range_lower",
        "RangeLower",
        "Returns a range's lower endpoint, of its inner type.

Nil where the range is unbounded at that end, and where it is empty.

   range_lower(range)
",
    ),
    (
        "range_overlaps",
        "RangeOverlaps",
        "Returns true if two ranges overlap (share at least one point).

Maps to the Postgres range overlap operator `&&`, and answers in an expression what
`Ash.Range.intersects?/2` answers at runtime. Used, among other things, to relate
two temporal resources (`range_overlaps(parent(valid_at), valid_at)`).

   range_overlaps(range1, range2)
",
    ),
    (
        "range_upper",
        "RangeUpper",
        "Returns a range's upper endpoint, of its inner type.

Nil where the range is unbounded at that end, and where it is empty.

   range_upper(range)
",
    ),
    (
        "error",
        "Error",
        r#"If the predicate is truthy, the provided exception is raised with the provided values.

This exception is not "raised" in the Elixir sense, but the entire expression fails to
evaluate with the given error. Various data layers will handle this differently.
"#,
    ),
    (
        "rem",
        "Rem",
        "Rounds a float, decimal or integer to the given number of points
",
    ),
    (
        "round",
        "Round",
        "Rounds a float, decimal or integer to the given number of points
",
    ),
    (
        "today",
        "Today",
        "Returns the current date.
",
    ),
    (
        "type",
        "Type",
        "Casts the value to a given type. Can also be used to provide type hints to data layers, where appropriate.
",
    ),
    (
        "start_of_day",
        "StartOfDay",
        r#"Converts a date or datetime into the start of day

Accepts an optional time zone, in the same format that can be passed to
`DateTime.new/3`.

For example:
   start_of_day(now()) < a_datetime()
   start_of_day(now(), "Europe/Copenhagen") < a_datetime()
"#,
    ),
    (
        "string_downcase",
        "StringDowncase",
        "Downcase a string
",
    ),
    (
        "string_ends_with",
        "StringEndsWith",
        r#"Returns true if the first string ends with the second.

Case insensitive strings are accounted for on either side.

   string_ends_with("foo", "oo")
   true

   string_ends_with(%Ash.CiString{string: "foo"}, "OO")
   true

   string_ends_with("foo", %Ash.CiString{string: "OO"})
   true
"#,
    ),
    (
        "string_join",
        "StringJoin",
        r#"Joins a list of values.

Ignores `nil` values and concatenates the remaining non-nil values. An optional
joiner can be provided.

    string_join([first_name, last_name], " ")

    string_join([item_a, item_b])
"#,
    ),
    (
        "string_length",
        "StringLength",
        "Returns the length of a string.

Without a unit argument, the length is counted in codepoints, unless the
backwards-compatibility key `config :ash, :default_string_length_count` is set to
`:mixed`, in which case it is counted in graphemes (see the backwards compatibility
guide). An optional second argument selects a unit explicitly:

- `:graphemes` - counts unicode graphemes, i.e `String.length/1`.
- `:codepoints` - counts unicode codepoints. This matches how most SQL data layers
  count the length of a string.
- `:bytes` - counts bytes, i.e `byte_size/1`.

A single grapheme may be made up of an unbounded number of codepoints
(e.g. a base character followed by many combining marks), so counting graphemes
places no effective bound on the size of a value. Use `:codepoints` or `:bytes`
when the length is being used as a limit.

Data layers cannot count graphemes, so `:graphemes` is only supported where the
expression is evaluated in Elixir. Note that `string_length/1` is translated to the
data layer's native length function, which counts codepoints, regardless of the
configured default.

    string_length(name)
    string_length(name, :bytes)
",
    ),
    (
        "string_position",
        "StringPosition",
        r#"Returns the zero-based position of a substring within a string, nil if the string does not contain the substring.

Case insensitive strings are accounted for on either side.

   string_position("foo", "fo")
   0

   string_position(%Ash.CiString{string: "foo"}, "FoO")
   0

   string_position("foo", %Ash.CiString{string: "FOO"})
   0
"#,
    ),
    (
        "string_split",
        "StringSplit",
        r#"Split a string into a list of strings

Splits a string on the given delimiter. The delimiter defaults to a single space. Also supports options.

Keep in mind, this function does *not* support regexes the way that `String.split/3` does, only raw strings.

    string_split(employee_code)
    string_split(full_name, "foo")
    string_split(full_name, "foo", trim?: true)

## Options

* `:trim?` (`t:boolean/0`) - Whether or not to trim empty strings from the beginning or end of the result. Equivalent to the `trim` option to `String.split/3` The default value is `false`.


"#,
    ),
    (
        "string_starts_with",
        "StringStartsWith",
        r#"Returns true if the first string starts with the second.

Case insensitive strings are accounted for on either side.

   string_starts_with("foo", "fo")
   true

   string_starts_with(%Ash.CiString{string: "foo"}, "FoO")
   false

   string_starts_with(%Ash.CiString{string: "foo"}, "Fo")
   true
"#,
    ),
    (
        "string_trim",
        "StringTrim",
        "Trims whitespace from a string
",
    ),
];
