//! Reads that are sorted by primary key and limited only look at a part of a table in memory. They
//! have to find the same records as reads of the whole table.

use crate::support::stored;
use ash::data_layer::ets::Ets;
use ash::data_layer::mnesia::Mnesia;
use ash::prelude::*;
use rand::Rng;

domain! {
    pub Shop;
    resources { allow_unregistered? true }
}
macro_rules! line {
    ($name:ident, $data_layer:ident, { $($section:tt)* }) => {
        resource! {
            pub $name, domain: Shop, data_layer: $data_layer;
            $($section)*
            actions {
                default_accept :*
                defaults [:read, :destroy, create: :*, update: :*]
            }
            attributes {
                // In the other order than their names.
                attribute :order, :integer, primary_key?: true, allow_nil?: false, public?: true
                attribute :item, :string, primary_key?: true, allow_nil?: false, public?: true
                attribute :amount, :integer, public?: true
            }
        }
    };
}
line!(EtsLine, Ets, { ets { private? true  transaction_group :ordered_reads } });
line!(MnesiaLine, Mnesia, { mnesia { table: ordered_reads_lines } });

fn conditions() -> Vec<Expr> {
    vec![
        expr!(true),
        expr!(order > 3),
        expr!(order >= 3 and amount > 2),
        expr!(order < 4 or (order == 4 and item < "c")),
        expr!(order > 4 or (order == 4 and item > "c")),
        expr!(order == 2 and item >= "b"),
        expr!(order == 2 and item <= "b"),
        expr!(order > 2 and order < 5 and item != "a"),
        expr!(order > 6 or item == "b"),
        expr!(not(order > 3)),
        expr!(amount == 4 or amount == 1),
        expr!(order in [1, 4] and item > "b"),
        expr!(order > 100),
        expr!(item > "c"),
        expr!(3 < order),
    ]
}
fn check(resource: Resource) {
    let keys = |records: Vec<Record>| -> Vec<(Value, Value)> {
        records.iter().map(|r| (r["order"].clone(), r["item"].clone())).collect()
    };
    for condition in conditions() {
        for sort in ["order,item", "-order,-item", "order,-item"] {
            let query = || Query::new(resource).filter(condition.clone()).sort_input(sort);
            let read = |query: Query| keys(ash::read(query, ()).unwrap().into_records());
            let all = read(query());
            for (offset, limit) in [(0, 1), (0, 3), (2, 4), (0, 1000), (1000, 1)] {
                let expected: Vec<_> = all.iter().skip(offset).take(limit).cloned().collect();
                let found = read(query().offset(offset).limit(limit));
                assert_eq!(found, expected, "{condition:?} {sort} {offset} {limit}");
            }
            let streamed = ash::stream(query(), Opts::new().batch_size(3)).unwrap();
            assert_eq!(keys(streamed.collect::<ash::Result<_>>().unwrap()), all, "{condition:?}");
        }
    }
}
fn fill(resource: Resource) {
    let mut rng = rand::rng();
    for order in 0..8 {
        for item in ["a", "b", "c", "d"] {
            if rng.random_bool(0.8) {
                let input = map! { order: order, item: item, amount: rng.random_range(0..6) };
                ash::create_input(resource, input, ()).unwrap();
            }
        }
    }
}
/// What a transaction wrote is part of what it reads.
fn check_in_transaction(resource: Resource) {
    let before = stored(resource).len();
    let result = ash::transact(&[resource], || -> ash::Result<()> {
        for record in stored(resource).into_iter().step_by(3) {
            ash::destroy(record, ())?;
        }
        for record in stored(resource).into_iter().step_by(4) {
            ash::update_input(&record, map! { amount: 4 }, ())?;
        }
        for order in [-1, 9] {
            ash::create_input(resource, map! { order: order, item: "b", amount: 4 }, ())?;
        }
        check(resource);
        Err("undone".into())
    });
    assert!(result.is_err());
    assert_eq!(stored(resource).len(), before);
}

#[test]
fn ets_tables() {
    check(EtsLine::resource());
    fill(EtsLine::resource());
    check(EtsLine::resource());
    check_in_transaction(EtsLine::resource());
}
#[test]
fn mnesia_tables() {
    let _guard = crate::mnesia_data_layer::STORE.read();
    Mnesia::start(None, &[MnesiaLine::resource()]).unwrap();
    check(MnesiaLine::resource());
    fill(MnesiaLine::resource());
    check(MnesiaLine::resource());
    check_in_transaction(MnesiaLine::resource());
}

resource! {
    pub Tag, domain: Shop, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes { attribute :name, :ci_string, primary_key?: true, allow_nil?: false, public?: true }
}
#[test]
fn keys_that_are_compared_in_another_way() {
    for name in ["b", "A", "C", "d"] {
        ash::create_input(Tag, map! { name: name }, ()).unwrap();
    }
    let names = |query: Query| -> Vec<String> {
        ash::read(query, ()).unwrap().into_iter().map(|tag| tag["name"].to_string()).collect()
    };
    let sorted = || Query::new(Tag).sort("name");
    let all = names(sorted());
    assert_eq!(names(sorted().limit(2)), all[..2]);
    assert_eq!(names(sorted().filter(expr!(name > "a")).limit(2)), all[1..3]);
}
