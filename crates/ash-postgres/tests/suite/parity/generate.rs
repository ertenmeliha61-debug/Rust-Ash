//! Random values and expressions.

use ash::UtcDateTime;
use ash::prelude::*;
use ash::sort::SortOrder;
use ash::value::decimal;
use jiff::{SignedDuration, civil};
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;
use rand::{Rng, SeedableRng};

pub struct Generator(StdRng);

/// What a value of a type is generated for, and which operators it has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Text,
    Ci,
    Int,
    Float,
    Decimal,
    Bool,
    Status,
    Symbol,
    Date,
    Time,
    At,
    AtUsec,
    Naive,
    Duration,
    Binary,
    Uuid,
}
use Kind::*;

pub const FIELDS: &[(&str, Kind)] = &[
    ("text", Text),
    ("other", Text),
    ("ci", Ci),
    ("int", Int),
    ("big", Int),
    ("float", Float),
    ("decimal", Decimal),
    ("flag", Bool),
    ("active", Bool),
    ("status", Status),
    ("kind", Symbol),
    ("date", Date),
    ("time", Time),
    ("at", At),
    ("at_usec", AtUsec),
    ("naive", Naive),
    ("duration", Duration),
    ("binary", Binary),
    ("reference", Uuid),
];

const WORDS: &[&str] = &[
    "",
    "a",
    "A",
    "ab",
    "aB",
    "b",
    " b ",
    "é",
    "É",
    "z%",
    "_",
    "a_b",
    "'",
    "\\",
    "\"q\"",
    "$1",
    "?",
    "straße",
    "日本",
    "; drop table x",
    "ΑΣ",
    "ας",
];

impl Generator {
    pub fn new(seed: u64) -> Self {
        Generator(StdRng::seed_from_u64(seed))
    }
    pub fn below(&mut self, limit: usize) -> usize {
        self.0.random_range(0..limit)
    }
    pub fn chance(&mut self, percent: u32) -> bool {
        self.0.random_ratio(percent, 100)
    }
    pub fn pick<T: Clone>(&mut self, items: &[T]) -> T {
        items.choose(&mut self.0).expect("there are items").clone()
    }
    pub fn uuid(&mut self) -> Value {
        let bytes: [u8; 16] = self.0.random();
        let id = bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        // A valid version and variant.
        let id =
            format!("{}-{}-4{}-a{}-{}", &id[..8], &id[8..12], &id[13..16], &id[17..20], &id[20..]);
        id.into()
    }

    /// A value of a kind. There are few of each, so that some are equal.
    pub fn value(&mut self, kind: Kind) -> Value {
        match kind {
            Text => self.pick(WORDS).into(),
            Ci => Value::ci_string(self.pick(WORDS)),
            Int => match self.below(12) {
                0 => Value::Int(i64::MAX.into()),
                1 => Value::Int(i64::MIN.into()),
                2 => Value::Int(1 << 53),
                _ => self.0.random_range(-5..15).into(),
            },
            Float => self
                .pick(&[
                    0.0,
                    -0.0,
                    0.1,
                    0.3,
                    0.1 + 0.2,
                    1.0,
                    1.5,
                    -2.5,
                    1e16,
                    1e-7,
                    3.0,
                    123456.789,
                ])
                .into(),
            Decimal => {
                let text = self.pick(&[
                    "0",
                    "1",
                    "1.0",
                    "1.50",
                    "1.5",
                    "-2.5",
                    "0.1",
                    "0.3",
                    "0.30000000000000004",
                    "3",
                    "1e3",
                    "123456.789",
                    "0.0000001",
                    "123456789012.12",
                ]);
                decimal::parse(text).unwrap().into()
            }
            Bool => self.chance(50).into(),
            Status => Value::atom(self.pick(&["draft", "open", "closed"])),
            Symbol => Value::atom(self.pick(&["a", "b", "c"])),
            Date => self.date().into(),
            Time => self.time().into(),
            At => UtcDateTime::from_civil(self.date().to_datetime(self.time())).into(),
            AtUsec => {
                let micros = self.pick(&[0, 1, 500_000, 999_999]);
                let at = self.date().to_datetime(self.time()) + SignedDuration::from_micros(micros);
                UtcDateTime::from_civil(at).into()
            }
            Naive => self.date().to_datetime(self.time()).into(),
            Kind::Duration => {
                let (amount, unit) = (self.0.random_range(-3..4), self.pick(UNITS));
                ash::value::Duration::of(amount, unit).unwrap().into()
            }
            Binary => Value::binary(self.pick(&[&b""[..], b"a", b"\x00", b"\xff\x00", b"ab"])),
            Uuid => {
                let last = self.below(4);
                format!("6b2f5a0e-93c3-4a6f-8a52-00000000000{last}").into()
            }
        }
    }
    fn date(&mut self) -> civil::Date {
        let dates = ["2024-02-29", "2024-01-31", "2023-12-31", "1969-12-31", "2024-03-01"];
        self.pick(&dates).parse().unwrap()
    }
    fn time(&mut self) -> civil::Time {
        self.pick(&["00:00:00", "12:30:00", "23:59:59"]).parse().unwrap()
    }
    pub fn value_or_nil(&mut self, kind: Kind) -> Value {
        if self.chance(20) { Value::Nil } else { self.value(kind) }
    }
    pub fn values(&mut self, kind: Kind, nils: bool) -> Value {
        let count = self.below(4);
        let one = |g: &mut Self| if nils { g.value_or_nil(kind) } else { g.value(kind) };
        (0..count).map(|_| one(self)).collect::<Vec<_>>().into()
    }

    /// Input for a new record.
    pub fn record(&mut self, big: usize) -> Map {
        let mut input = self.input(85);
        input.put("id", self.uuid());
        input.put("big", big);
        input
    }
    /// Input for a new record, or for some attributes of an update.
    pub fn input(&mut self, percent: u32) -> Map {
        let mut input = Map::new();
        for (name, kind) in FIELDS {
            if *name != "big" && *name != "active" && self.chance(percent) {
                input.put(*name, self.value_or_nil(*kind));
            }
        }
        if self.chance(percent) {
            input.put("active", self.chance(50));
        }
        if self.chance(percent) {
            input.put("tags", self.values(Text, false));
        }
        if self.chance(percent) {
            input.put("numbers", self.values(Int, false));
        }
        if self.chance(percent) {
            let meta = map! {
                ("name"): self.value_or_nil(Text),
                ("count"): self.value_or_nil(Int),
                ("list"): self.values(Int, true),
                ("flag"): self.value(Bool),
            };
            input.put("meta", meta);
        }
        if self.chance(percent) {
            let info = map! {
                name: self.value_or_nil(Text),
                count: self.value_or_nil(Int),
                price: self.value_or_nil(Decimal),
                day: self.value_or_nil(Date),
            };
            input.put("info", info);
        }
        if self.chance(percent) {
            input.put("address", self.address());
        }
        if self.chance(percent) {
            let addresses: Vec<Value> = (0..self.below(3)).map(|_| self.address().into()).collect();
            input.put("addresses", addresses);
        }
        input
    }
    fn address(&mut self) -> Map {
        map! {
            street: self.value_or_nil(Text),
            number: self.value_or_nil(Int),
            since: self.value_or_nil(Date),
            size: self.value_or_nil(Decimal),
        }
    }

    // ------------------------------------------------------------------------------ Expressions

    /// A condition of any kind.
    pub fn condition(&mut self, depth: usize) -> Expr {
        if depth == 0 {
            return self.predicate(0);
        }
        match self.below(10) {
            0..=2 => self.condition(depth - 1).and(self.condition(depth - 1)),
            3..=5 => self.condition(depth - 1).or(self.condition(depth - 1)),
            6..=7 => self.condition(depth - 1).not(),
            _ => self.predicate(depth),
        }
    }
    fn field_of(&mut self, kind: Kind) -> Expr {
        let fields: Vec<&str> =
            FIELDS.iter().filter(|(_, other)| *other == kind).map(|(name, _)| *name).collect();
        Expr::field(self.pick(&fields))
    }
    fn call(name: &str, args: Vec<Expr>) -> Expr {
        Expr::call(name, args)
    }
    fn predicate(&mut self, depth: usize) -> Expr {
        let (_, kind) = self.pick(FIELDS);
        match self.below(20) {
            0..=6 => {
                let operator = self.pick(&["==", "!=", "<", "<=", ">", ">="]);
                let left = self.expression(kind, depth);
                let right = if self.chance(70) {
                    self.value(kind).into()
                } else {
                    self.expression(kind, depth)
                };
                Expr::op(operator, left, right)
            }
            // Numbers of different types.
            7..=8 => {
                let operator = self.pick(&["==", "!=", "<", "<=", ">", ">="]);
                let kinds = [Int, Float, Float, Decimal, Decimal];
                let (left, right) = (self.pick(&kinds), self.pick(&kinds));
                let left = self.expression(left, depth);
                let right = if self.chance(50) {
                    self.value(right).into()
                } else {
                    self.expression(right, depth)
                };
                Expr::op(operator, left, right)
            }
            9..=10 => {
                let field = self.expression(kind, depth);
                // An empty text is equal to a `nil` in the list in memory.
                let nils = !matches!(kind, Text | Ci | Binary);
                Expr::op("in", field, self.values(kind, nils))
            }
            11 => {
                let kind = if matches!(kind, Text | Ci | Binary) { Int } else { kind };
                let items = vec![self.expression(kind, 0), self.value(kind).into()];
                Expr::op("in", self.expression(kind, 0), Expr::List(items))
            }
            12 => Expr::op("is_nil", self.expression(kind, depth), self.chance(50)),
            13 => {
                let name = self.pick(&["is_distinct_from", "is_not_distinct_from"]);
                // An empty text is not distinct from `nil` in memory.
                let kind = if matches!(kind, Text | Ci | Binary) { Int } else { kind };
                let right = if self.chance(50) {
                    self.value_or_nil(kind).into()
                } else {
                    self.expression(kind, 0)
                };
                Self::call(name, vec![self.expression(kind, 0), right])
            }
            14..=15 => {
                let name = self.pick(&["contains", "string_starts_with", "string_ends_with"]);
                let (left, right) = (self.pick(&[Text, Ci]), self.pick(&[Text, Ci]));
                let left = self.expression(left, depth);
                let right = if self.chance(80) {
                    self.value(right).into()
                } else {
                    self.expression(right, 0)
                };
                Self::call(name, vec![left, right])
            }
            16 => match self.below(4) {
                0 => Self::call("has", vec![Expr::field("tags"), self.value(Text).into()]),
                1 => Expr::op("in", self.value(Int), Expr::field("numbers")),
                2 => Self::call("has", vec![Expr::field("numbers"), Expr::field("int")]),
                _ => {
                    let values = self.values(Text, false);
                    Self::call("intersects", vec![Expr::field("tags"), values.into()])
                }
            },
            17 => self.json_predicate(),
            18 => Expr::field(self.pick(&["flag", "active"])),
            _ => {
                let operator = self.pick(&["==", "<", ">="]);
                let (name, kind) = self.pick(&[("double", Int), ("label", Text)]);
                Expr::op(operator, Expr::field(name), self.value(kind))
            }
        }
    }
    fn path(field: &str, path: &[Value]) -> Expr {
        Self::call("get_path", vec![Expr::field(field), Value::from(path.to_vec()).into()])
    }
    fn json_predicate(&mut self) -> Expr {
        let atom = |name: &str| Value::atom(name);
        let operator = self.pick(&["==", "!=", "<", ">="]);
        let equality = self.pick(&["==", "!="]);
        match self.below(13) {
            9 => Expr::op(equality, Expr::field("tags"), self.values(Text, false)),
            10 => Expr::op(equality, Expr::field("numbers"), self.values(Int, false)),
            11 => {
                let info = map! { name: self.value(Text), count: self.value(Int) };
                Expr::op(equality, Expr::field("info"), info)
            }
            12 => Expr::op(equality, Expr::field("addresses"), Value::from(Vec::<Value>::new())),
            0 => Expr::op(equality, Self::path("meta", &["name".into()]), self.value(Text)),
            1 => Expr::op(equality, Self::path("meta", &["count".into()]), self.value(Int)),
            2 => {
                let path = Self::path("meta", &["list".into(), self.pick(&[0, 1, -1]).into()]);
                Expr::op("in", path, self.values(Int, false))
            }
            3 => Expr::op("is_nil", Self::path("meta", &["name".into()]), self.chance(50)),
            4 => Expr::op(operator, Self::path("info", &[atom("count")]), self.value(Int)),
            5 => Expr::op(operator, Self::path("info", &[atom("price")]), self.value(Decimal)),
            // Texts in JSON have the order of the database.
            6 => Expr::op(equality, Self::path("address", &[atom("street")]), self.value(Text)),
            7 => Expr::op(operator, Self::path("address", &[atom("since")]), self.value(Date)),
            _ => Expr::op(equality, Self::path("info", &[atom("name")]), Expr::field("text")),
        }
    }

    /// An expression with a value of a kind, which depends on the record.
    pub fn expression(&mut self, kind: Kind, depth: usize) -> Expr {
        if depth == 0 || self.chance(40) {
            return self.field_of(kind);
        }
        let depth = depth - 1;
        if self.chance(15) {
            let (condition, then) = (self.condition(depth), self.expression(kind, depth));
            let otherwise = match self.below(3) {
                0 => Expr::Value(Value::Nil),
                1 => self.value(kind).into(),
                _ => self.expression(kind, depth),
            };
            return Self::call("if", vec![condition, then, otherwise]);
        }
        if self.chance(10) {
            let operator = self.pick(&["||", "&&"]);
            return Expr::op(operator, self.expression(kind, depth), self.expression(kind, depth));
        }
        match kind {
            Text => match self.below(5) {
                0 => Self::call("string_downcase", vec![self.expression(Text, depth)]),
                1 => Self::call("string_trim", vec![self.expression(Text, depth)]),
                2 => {
                    let items =
                        Expr::List(vec![self.expression(Text, 0), self.expression(Text, 0)]);
                    Self::call("string_join", vec![items, self.value(Text).into()])
                }
                3 => Self::call("at", vec![Expr::field("tags"), self.pick(&[0, 1, -1]).into()]),
                _ => Expr::op("<>", self.expression(Text, depth), self.value(Text)),
            },
            Ci => Expr::op("<>", self.expression(Ci, depth), self.value(Text)),
            Int => match self.below(9) {
                0..=2 => {
                    let operator = self.pick(&["+", "-", "*"]);
                    // Three factors of 64 bits do not fit into 128.
                    Expr::op(operator, self.expression(Int, 0), Value::from(self.pick(&[1, 2, -3])))
                }
                3 => Self::call("string_length", vec![self.expression(Text, depth)]),
                4 => Self::call("length", vec![Expr::field(self.pick(&["tags", "numbers"]))]),
                5 => Self::call("rem", vec![self.expression(Int, 0), self.pick(&[2, 3]).into()]),
                6 => Expr::op("-", self.expression(Date, depth), self.value(Date)),
                7 => Expr::op("-", self.expression(AtUsec, 0), self.value(AtUsec)),
                _ => {
                    let items = vec![self.expression(Text, 0), self.expression(Int, 0)];
                    Self::call("count_nils", vec![Expr::List(items)])
                }
            },
            Float => match self.below(3) {
                0 => Expr::op("/", self.expression(Int, 0), Value::from(self.pick(&[2, 3, 7]))),
                1 => Self::call("round", vec![self.expression(Float, depth)]),
                _ => Expr::op(self.pick(&["+", "*"]), self.expression(Float, 0), self.value(Float)),
            },
            Decimal => match self.below(3) {
                0 => Self::call(
                    "round",
                    vec![self.expression(Decimal, 0), self.pick(&[0, 1, 2]).into()],
                ),
                1 => Expr::op("/", self.expression(Decimal, 0), decimal::parse("4").unwrap()),
                _ => Expr::op(
                    self.pick(&["+", "-", "*"]),
                    self.expression(Decimal, 0),
                    self.value(Decimal),
                ),
            },
            Bool => self.condition(depth),
            Date => {
                let unit = Value::atom(self.pick(&["day", "week", "month", "year"]));
                let amount = self.pick(&[1, -1, 13]);
                Self::call(
                    "date_add",
                    vec![self.expression(Date, depth), amount.into(), unit.into()],
                )
            }
            At | AtUsec => {
                let unit = Value::atom(self.pick(UNITS));
                let amount = self.pick(&[1, -1, 25]);
                let datetime = self.expression(kind, depth);
                Self::call("datetime_add", vec![datetime, amount.into(), unit.into()])
            }
            Kind::Duration => Expr::op("+", self.expression(kind, depth), self.value(kind)),
            _ => self.field_of(kind),
        }
    }

    /// A sort that ends with the primary key.
    pub fn sort(&mut self) -> Vec<(Atom, SortOrder)> {
        let orders = [
            SortOrder::Asc,
            SortOrder::Desc,
            SortOrder::AscNilsFirst,
            SortOrder::AscNilsLast,
            SortOrder::DescNilsFirst,
            SortOrder::DescNilsLast,
        ];
        let mut sort: Vec<(Atom, SortOrder)> = vec![];
        for _ in 0..self.below(4) {
            let name = ash::Atom::new(self.pick(FIELDS).0);
            if !sort.iter().any(|(other, _)| *other == name) {
                sort.push((name, self.pick(&orders)));
            }
        }
        sort.push((atom!("id"), SortOrder::Asc));
        sort
    }
}
const UNITS: &[&str] = &["second", "minute", "hour", "day", "week", "month", "year"];
