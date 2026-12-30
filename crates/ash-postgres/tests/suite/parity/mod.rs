//! The same resource on ETS and on PostgreSQL has to give the same results, for many generated
//! filters, sorts, pages, aggregates and writes. ETS evaluates everything in memory, with the
//! semantics of Ash.
//!
//! What is left out, because the results can not be the same:
//!
//! * The table has the collation `pg_c_utf8`, with the order of texts that Ash has.
//! * Errors of arithmetic: PostgreSQL evaluates conditions in any order, and Ash only the ones that
//!   it needs. The generator divides by constants that are not zero.
//! * In memory, `nil` compares like an empty text, so that `is_distinct_from("", nil)` is `false`, and
//!   `"" in ["a", nil]` is `true`. SQL does not take one for the other.
//! * Decimals are so short that no result has more than 34 digits, where Ash starts to round.
//! * Records are always sorted by their id in the end, since tables have no order.

mod aggregates;
mod blog;
mod generate;
mod loads;
mod queries;
mod related;
mod writes;

use ash::prelude::*;
use ash_postgres::Postgres;
use generate::Generator;

domain! { pub Shop; resources { allow_unregistered? true } }

enum_type! { pub Status { :draft, :open, :closed } }

resource! {
    pub Address, embedded: true, name: "Parity.Address";
    attributes {
        attribute :street, :string, public?: true
        attribute :number, :integer, public?: true
        attribute :since, :date, public?: true
        attribute :size, :decimal, public?: true
    }
}

/// A resource with an attribute of every kind that both data layers can store.
macro_rules! item {
    ($name:ident, $data_layer:ident, $($section:tt)*) => {
        resource! {
            pub $name, domain: Shop, data_layer: $data_layer;
            $($section)*
            attributes {
                uuid_primary_key :id, writable?: true
                attribute :text, :string, public?: true, constraints: [trim?: false, allow_empty?: true]
                attribute :other, :string, public?: true, source: :"other text"
                attribute :ci, :ci_string, public?: true
                attribute :int, :integer, public?: true
                attribute :big, :integer, public?: true
                attribute :float, :float, public?: true
                attribute :decimal, :decimal, public?: true
                attribute :flag, :boolean, public?: true
                attribute :active, :boolean, public?: true, allow_nil?: false, default: true
                attribute :status, Status, public?: true
                attribute :kind, :atom, public?: true, constraints: [one_of: [:a, :b, :c]]
                attribute :date, :date, public?: true
                attribute :time, :time, public?: true
                attribute :at, :utc_datetime, public?: true
                attribute :at_usec, :utc_datetime_usec, public?: true
                attribute :naive, :naive_datetime, public?: true
                attribute :duration, :duration, public?: true
                attribute :binary, :binary, public?: true
                attribute :reference, :uuid, public?: true
                attribute :tags, {:array, :string}, public?: true, constraints: [
                    items: [trim?: false, allow_empty?: true],
                ]
                attribute :numbers, {:array, :integer}, public?: true
                attribute :meta, :map, public?: true
                attribute :info, :map, public?: true, constraints: [fields: [
                    name: [type: :string],
                    count: [type: :integer],
                    price: [type: :decimal],
                    day: [type: :date],
                ]]
                attribute :address, Address, public?: true
                attribute :addresses, {:array, Address}, public?: true
            }
            calculations {
                calculate :double, :integer, expr(int * 2)
                calculate :label, :string, expr(text <> "-" <> other)
            }
            identities { identity :unique_big, [:big] }
            actions {
                default_accept :*
                defaults [:read, :destroy, create: :*, update: :*]
                update :force { require_atomic? false }
            }
        }
    };
}
item!(EtsItem, Ets, ets { private? true  transaction_group :parity });
item!(PostgresItem, Postgres, postgres { table "parity items" });
item!(EtsWritten, Ets, ets { private? true  transaction_group :parity });
item!(PostgresWritten, Postgres, postgres { table "parity\"writes" });

// Only with a `transaction_group`, ETS has transactions, and enforces identities.
/// The same resource on both data layers.
#[derive(Clone, Copy)]
struct Pair {
    ets: Resource,
    postgres: Resource,
}
impl Pair {
    fn new(ets: impl Into<Resource>, postgres: impl Into<Resource>) -> Self {
        Pair { ets: ets.into(), postgres: postgres.into() }
    }
    /// Runs something on both resources.
    fn on_both<T>(&self, mut f: impl FnMut(Resource) -> T) -> (T, T) {
        (f(self.ets), f(self.postgres))
    }
    /// Creates the same records in both data layers.
    fn fill(&self, generator: &mut Generator, count: usize) {
        for index in 0..count {
            let input = generator.record(index);
            let (ets, postgres) =
                self.on_both(|resource| ash::create_input(resource, input.clone(), ()).unwrap());
            assert!(same_record(&ets, &postgres), "{input:?}\n{ets:?}\n{postgres:?}");
        }
    }
}
/// The seed is always the same, unless another one is asked for to look for more differences.
fn seed() -> u64 {
    let given = std::env::var("ASH_POSTGRES_SEED").ok();
    given.and_then(|seed| seed.parse().ok()).unwrap_or(20_240_229)
}
/// Whether records have the same values. Durations can be stored in other units.
fn same_records(ets: &[Record], postgres: &[Record]) -> bool {
    ets.len() == postgres.len() && ets.iter().zip(postgres).all(|(a, b)| same_record(a, b))
}
/// The records that only one of the results has, or the first ones that differ.
fn difference(ets: &[Record], postgres: &[Record]) -> String {
    let missing = |from: &[Record], others: &[Record]| -> Vec<Record> {
        let is_missing = |r: &&Record| !others.iter().any(|other| other["id"] == r["id"]);
        from.iter().filter(is_missing).take(3).cloned().collect()
    };
    let only = (missing(ets, postgres), missing(postgres, ets));
    if !only.0.is_empty() || !only.1.is_empty() {
        return format!("only ETS: {:#?}\n\nonly PostgreSQL: {:#?}", only.0, only.1);
    }
    let differs = |(a, b): &(&Record, &Record)| !same_record(a, b);
    format!("{:#?}", ets.iter().zip(postgres).find(differs))
}
fn same_record(ets: &Record, postgres: &Record) -> bool {
    let names = ets.resource.attributes().iter().map(|attribute| attribute.name);
    names.into_iter().all(|name| same_value(&ets.value(name), &postgres.value(name)))
}
fn same_value(ets: &Value, postgres: &Value) -> bool {
    match (ets, postgres) {
        (Value::NotLoaded(_), Value::NotLoaded(_)) => true,
        (Value::Duration(ets), Value::Duration(postgres)) => ets.compare(postgres).is_eq(),
        (Value::CiString(ets), Value::CiString(postgres)) => ets.as_str() == postgres.as_str(),
        (ets, postgres) => ets == postgres,
    }
}
