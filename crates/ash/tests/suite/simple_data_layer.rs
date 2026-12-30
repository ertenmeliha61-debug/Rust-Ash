//! Tests of resources without a data layer.

use ash::data_layer::simple::set_data;
use ash::prelude::*;

domain! {
    pub SimpleDomain;

    resources { allow_unregistered? true }
}
resource! {
    pub Person, domain: SimpleDomain;

    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :age, :integer, public?: true
    }
    actions {
        default_accept :*
        defaults [:destroy, create: :*, update: :*]
        read :read {
            primary? true
            prepare |query, _context| query.before_action(|query| set_data(query, people()))
        }
        read :paginated {
            pagination offset?: true
            prepare |query, _context| query.before_action(|query| {
                let (offset, limit) = (query.offset, query.limit.unwrap_or(usize::MAX));
                let page = people().into_iter().skip(offset).take(limit).collect();
                set_data(query, page)
            })
        }
        read :without_data
    }
    calculations {
        calculate :loud_name, :string, |records, _context| {
            Ok(records.iter().map(|r| r.value("name").to_string().to_uppercase().into()).collect())
        } { load [:name] }
    }
}

fn people() -> Vec<Record> {
    let person = |(name, age): (&str, i64)| {
        // Pages are sorted by primary key
        let id = format!("00000000-0000-0000-0000-0000000000{age}");
        Record::build(Person::resource(), map! { id: id, name: name, age: age })
    };
    [("Fred", 30), ("Wilma", 32), ("Barney", 31)].map(person).to_vec()
}
fn names(records: &[Record]) -> Vec<Value> {
    records.iter().map(|record| record.value("name")).collect()
}

#[test]
fn reads_run_over_the_data_that_was_set() {
    assert_eq!(
        names(&ash::read(Person, ()).unwrap()),
        ["Fred", "Wilma", "Barney"].map(Value::from)
    );
    let query = Query::new(Person::resource()).filter(expr!(age <= 31)).sort("-age");
    assert_eq!(names(&ash::read(query.clone(), ()).unwrap()), ["Barney", "Fred"].map(Value::from));
    let query = query.limit(1).offset(1);
    assert_eq!(names(&ash::read(query, ()).unwrap()), ["Fred"].map(Value::from));
}

#[test]
fn reads_without_data_fail() {
    let error = ash::read(Person, opts! { action: "without_data" }).unwrap_err();
    let error = error.find(ErrorKind::NoDataProvided).expect("no data was provided");
    assert!(error.get_message().unwrap().starts_with("No data provided to resource suite::"));
}

#[test]
fn data_can_be_paginated() {
    let page = ash::page::PageOpts::new().limit(1);
    let results = ash::read(Person, opts! { action: "paginated", page: page }).unwrap();
    assert_eq!(names(&results.into_page().unwrap()), ["Fred"].map(Value::from));
}

#[test]
fn writes_return_the_record() {
    let opts = || opts! { select: &["id"], load: "loud_name" };
    let input = map! { name: "Bob", age: 1 };
    // The calculation needs an attribute that was not selected
    let changeset = Changeset::for_create(Person, "create", input, ()).select(&["id"]);
    let bob = ash::create(changeset.load("loud_name"), ()).unwrap();
    assert_eq!(bob["loud_name"], "BOB".into());
    assert!(bob["name"].is_not_loaded());

    let bob = Record::build(Person::resource(), map! { id: 1, name: "Bob" });
    let rob = ash::update_input(&bob, map! { name: "Rob" }, opts()).unwrap();
    assert_eq!(rob["loud_name"], "ROB".into());
    ash::destroy(Changeset::for_destroy(&bob, "destroy", (), ()), ()).unwrap();
    let inputs = [map! { name: "a" }, map! { name: "b" }];
    let result =
        ash::bulk_create(inputs, Person, "create", opts! { return_records: true, sorted: true });
    assert_eq!(names(&result.records.unwrap()), ["a", "b"].map(Value::from));
}
