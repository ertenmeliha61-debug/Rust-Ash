//! Creates, updates, upserts and destroys.

use super::generate::Kind;
use super::*;
use crate::needs_database;
use crate::support::{client, create_table, server_version};
use ash::resource::{BulkStrategy, UpsertFields};

/// The records of both data layers in the same order.
fn stored(pair: Pair) -> (Vec<Record>, Vec<Record>) {
    pair.on_both(|resource| ash::read(Query::new(resource).sort("id"), ()).unwrap().into_records())
}
fn sorted(mut records: Vec<Record>) -> Vec<Record> {
    records.sort_by_key(|record| record["id"].clone());
    records
}
/// What was written, or what the errors say, without the name of the resource.
fn outcome(result: BulkResult) -> Result<Vec<Record>, Vec<String>> {
    match result.errors.as_deref() {
        None | Some([]) => Ok(sorted(result.records.unwrap_or_default())),
        Some(errors) => Err(errors.iter().map(message).collect()),
    }
}
fn single(result: ash::Result<Record>) -> Result<Vec<Record>, Vec<String>> {
    result.map(|record| vec![record]).map_err(|error| vec![message(&error)])
}
fn message(error: &AshError) -> String {
    error.descriptions().replace("PostgresWritten", "EtsWritten")
}

/// Attributes, and what atomic updates set them to.
fn atomics(generator: &mut Generator) -> Vec<(&'static str, Expr)> {
    let fields = [
        ("text", Kind::Text),
        ("other", Kind::Ci),
        ("ci", Kind::Ci),
        ("int", Kind::Int),
        ("float", Kind::Float),
        ("float", Kind::Int),
        ("decimal", Kind::Decimal),
        ("decimal", Kind::Int),
        ("flag", Kind::Bool),
        ("status", Kind::Status),
        ("date", Kind::Date),
        ("at", Kind::At),
        ("at", Kind::AtUsec),
        ("at_usec", Kind::AtUsec),
        ("duration", Kind::Duration),
    ];
    let mut atomics: Vec<(&str, Expr)> = vec![];
    for _ in 0..1 + generator.below(3) {
        let (name, kind) = generator.pick(&fields);
        if !atomics.iter().any(|(other, _)| *other == name) {
            let depth = generator.below(3);
            let mut expr = generator.expression(kind, depth);
            if name == "int" {
                // ETS stores integers of any size, and PostgreSQL has 64 bits.
                let fits = |operator, limit: i64| Expr::op(operator, expr.clone(), limit);
                let fits = fits("<=", i64::MAX).and(fits(">=", i64::MIN));
                expr = Expr::call("if", vec![fits, expr, Expr::from(0)]);
            }
            atomics.push((name, expr));
        }
    }
    atomics
}

/// The part of the records that a bulk action is about, and how it is done.
fn some_of(generator: &mut Generator) -> (&'static str, Option<usize>, usize, BulkStrategy) {
    let sort = generator.pick(&["id", "-id"]);
    let limit = generator.chance(60).then(|| 1 + generator.below(5));
    let offset = if generator.chance(30) { 1 + generator.below(3) } else { 0 };
    let strategies = [BulkStrategy::Atomic, BulkStrategy::Atomic, BulkStrategy::Stream];
    (sort, limit, offset, generator.pick(&strategies))
}

#[test]
fn generated_writes() {
    needs_database!();
    create_table(PostgresWritten);
    let pair = Pair::new(EtsWritten, PostgresWritten);
    let mut generator = Generator::new(seed());
    pair.fill(&mut generator, 30);
    let returned = || opts! { return_records: true, return_errors: true };

    let mut next = 30;
    let mut failed = 0;
    for step in 0..400 {
        let (ets, postgres) = stored(pair);
        // Keeps the number of records about the same.
        for _ in ets.len()..25 {
            let input = generator.record(next);
            next += 1;
            pair.on_both(|resource| ash::create_input(resource, input.clone(), ()).unwrap());
        }
        let position = generator.below(ets.len().max(1));
        let record = |resource: Resource| {
            let records = if resource == pair.ets { &ets } else { &postgres };
            records[position].clone()
        };
        let input = generator.input(20);
        let atomics = atomics(&mut generator);
        let depth = generator.below(3);
        let filter = generator.condition(depth);
        let (what, (ets, postgres)): (String, _) = match generator.below(9) {
            0 => (
                format!("update {input:?}"),
                pair.on_both(|r| single(ash::update_input(&record(r), input.clone(), ()))),
            ),
            1 => (
                format!("update {input:?} where {filter:?}"),
                pair.on_both(|r| {
                    let changeset = Changeset::for_update(record(r), "force", input.clone(), ())
                        .filter(filter.clone());
                    single(ash::update(changeset, ()))
                }),
            ),
            2 | 3 => {
                let action = generator.pick(&["update", "force"]);
                let run = |resource: Resource| {
                    let mut changeset =
                        Changeset::for_update(record(resource), action, input.clone(), ());
                    for (name, expr) in &atomics {
                        changeset = changeset.atomic_update(*name, expr.clone());
                    }
                    single(ash::update(changeset, ()))
                };
                (format!("{action} {input:?} {atomics:?}"), pair.on_both(run))
            }
            4 => {
                let (sort, limit, offset, strategy) = some_of(&mut generator);
                let run = |resource: Resource| {
                    let query = Query::new(resource).filter(filter.clone());
                    let query = query.sort(sort).limit(limit).offset(offset);
                    let mut opts = returned().strategy(&[strategy]);
                    opts.atomic_update =
                        Some(atomics.iter().map(|(n, e)| (ash::Atom::new(n), e.clone())).collect());
                    outcome(ash::bulk_update(query, "update", input.clone(), opts))
                };
                (
                    format!(
                        "bulk {input:?} {atomics:?} where {filter:?} {sort} {limit:?} {offset} \
                         {strategy:?}"
                    ),
                    pair.on_both(run),
                )
            }
            5 => {
                let run = |resource: Resource| {
                    let changeset = Changeset::for_destroy(record(resource), "destroy", (), ())
                        .filter(filter.clone());
                    ash::destroy(changeset, ()).map(|_| vec![]).map_err(|e| vec![message(&e)])
                };
                (format!("destroy where {filter:?}"), pair.on_both(run))
            }
            6 => {
                let (sort, limit, offset, strategy) = some_of(&mut generator);
                // There have to be some records left for the other writes.
                let limit = limit.unwrap_or(2);
                let run = |resource: Resource| {
                    let query = Query::new(resource).filter(filter.clone());
                    let query = query.sort(sort).limit(limit).offset(offset);
                    let opts = returned().strategy(&[strategy]);
                    outcome(ash::bulk_destroy(query, "destroy", (), opts))
                };
                let what = format!(
                    "destroy where {filter:?} {sort} limit {limit} offset {offset} {strategy:?}"
                );
                (what, pair.on_both(run))
            }
            7 => {
                // Some of the values of the identity exist already.
                let mut upserted = generator.record(next);
                upserted.put("big", next + generator.below(3) - 2);
                next += 1;
                let condition = generator.chance(50).then(|| filter.clone());
                let fields = generator.pick(&[
                    UpsertFields::ReplaceAll,
                    UpsertFields::Replace(vec![atom!("text"), atom!("int")]),
                    UpsertFields::ReplaceAllExcept(vec![atom!("id"), atom!("ci")]),
                ]);
                let with_atomic = generator.chance(50);
                let run = |resource: Resource| {
                    let mut opts = Opts::new().upsert(true).upsert_identity("unique_big");
                    opts.upsert_fields = Some(fields.clone());
                    opts.upsert_condition = condition.clone();
                    opts.return_skipped_upsert = Some(true);
                    let mut changeset =
                        Changeset::for_create(resource, "create", upserted.clone(), opts);
                    if with_atomic {
                        changeset = changeset.atomic_update("float", expr!(int + 1));
                    }
                    single(ash::create(changeset, ()))
                };
                let what = format!("upsert {upserted:?} {fields:?} {with_atomic} if {condition:?}");
                (what, pair.on_both(run))
            }
            _ => {
                let inputs: Vec<Map> = (0..3)
                    .map(|_| {
                        next += 1;
                        let big = next - generator.below(2);
                        generator.record(big)
                    })
                    .collect();
                // The last one can have been used.
                next += 1;
                let upsert = generator.chance(50);
                let run = |resource: Resource| {
                    let mut opts = returned();
                    if upsert {
                        opts = opts.upsert(true).upsert_identity("unique_big");
                        opts.upsert_fields = Some(UpsertFields::Replace(vec![atom!("text")]));
                    }
                    // Without this, some records stay when others can not be created.
                    let opts = opts.transaction(ash::opts::BulkTransaction::All);
                    outcome(ash::bulk_create(inputs.clone(), resource, "create", opts))
                };
                (format!("create {inputs:?} {upsert}"), pair.on_both(run))
            }
        };
        match (ets, postgres) {
            (Ok(ets), Ok(postgres)) => {
                let is_same = same_records(&ets, &postgres);
                assert!(is_same, "{step}: {what}\n\n{}", difference(&ets, &postgres));
            }
            (Err(ets), Err(postgres)) => {
                failed += 1;
                assert_eq!(ets, postgres, "{step}: {what}");
            }
            (ets, postgres) => {
                panic!("{step}: {what}\n\nETS: {ets:?}\n\nPostgreSQL: {postgres:?}");
            }
        }
        let (ets, postgres) = stored(pair);
        let is_same = same_records(&ets, &postgres);
        assert!(is_same, "{step}: after {what}\n\n{}", difference(&ets, &postgres));
    }
    assert!(failed < 200, "{failed} writes failed");
}

/// Upserts are a single statement, unless an expression has no translation. ETS can not tell which
/// of the ways is right, since it does not ask whether an identity is about the new record.
macro_rules! upserted {
    ($name:ident, $table:literal, $($identity:tt)*) => {
        resource! {
            pub $name, domain: Shop, data_layer: Postgres;
            resource { base_filter expr(hidden == false) }
            postgres { table $table }
            attributes {
                attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
                attribute :name, :string, public?: true
                attribute :group, :integer, public?: true
                attribute :active, :boolean, public?: true, default: true
                attribute :hidden, :boolean, public?: true, allow_nil?: false, default: false
                attribute :count, :integer, public?: true
                attribute :label, :string, allow_nil?: false, default: "x"
                attribute :touched, :integer, allow_nil?: false, default: 0
                attribute :changed, :integer, update_default: 7
            }
            identities { $($identity)* }
            actions { defaults [:read, create: :*] }
        }
    };
}
upserted!(Statement, "parity_upserts", identity :key, [:name] { where expr(active == true) });
upserted!(InMemory, "parity_upserts_m", identity :key, [:name] { where expr(active == true) });
upserted!(StatementNils, "parity_nils", identity :key, [:name, :group], nils_distinct?: false);
upserted!(InMemoryNils, "parity_nils_m", identity :key, [:name, :group], nils_distinct?: false);

/// What happened to a record, and its values.
fn written(record: &Record) -> ([Option<Value>; 2], Vec<Value>) {
    let metadata = ["upsert_action", "upsert_skipped"];
    let names = record.resource.attributes().iter().map(|attribute| attribute.name);
    let values = names.map(|name| record.value(name)).collect();
    (metadata.map(|name| record.get_metadata(name).cloned()), values)
}

#[test]
fn both_ways_to_upsert_agree() {
    needs_database!();
    let by_condition = (Statement::resource(), InMemory::resource());
    let with_nils = (StatementNils::resource(), InMemoryNils::resource());
    // `NULLS NOT DISTINCT` is new in PostgreSQL 15.
    let pairs =
        if server_version() < 15 { vec![by_condition] } else { vec![by_condition, with_nils] };
    for (statement, in_memory) in pairs {
        create_table(statement);
        create_table(in_memory);
        let mut generator = Generator::new(seed());
        let mut outcomes = std::collections::BTreeMap::<String, usize>::new();
        for step in 0..250 {
            if step % 25 == 0 {
                // Otherwise there would soon be a record for every key.
                let tables = [statement, in_memory].map(|r| Postgres::table(r).unwrap()).join(", ");
                client().batch_execute(&format!("TRUNCATE {tables}")).unwrap();
            }
            let by_key = generator.chance(75);
            let mut next = 100 + step * 3;
            let mut input = |generator: &mut Generator| {
                next += 1;
                map! {
                    id: if by_key && generator.chance(85) { next } else { generator.below(6) },
                    name: generator.pick(&[Value::Nil, "a".into(), "b".into(), "c".into()]),
                    group: generator.pick(&[Value::Nil, 1.into()]),
                    active: generator.pick(&[Value::Nil, true.into(), true.into(), false.into()]),
                    hidden: generator.chance(10),
                    count: generator.below(5),
                }
            };
            let inputs: Vec<Map> = (0..3).map(|_| input(&mut generator)).collect();
            let fields = generator.pick(&[
                UpsertFields::Fields(vec![]),
                UpsertFields::Replace(vec![atom!("count")]),
                UpsertFields::Replace(vec![atom!("active"), atom!("count")]),
                UpsertFields::ReplaceAll,
            ]);
            let condition = generator.pick(&[
                None,
                Some(expr!(count < upsert_conflict(:count))),
                Some(expr!(is_nil(group) or count > 1)),
            ]);
            let returns_skipped = generator.chance(50);
            let is_bulk = generator.chance(25);
            let run = |resource: Resource| {
                let is_in_memory = resource == in_memory;
                let mut opts = Opts::new().upsert(true);
                if by_key {
                    opts = opts.upsert_identity("key");
                }
                opts.upsert_fields = Some(fields.clone());
                opts.return_skipped_upsert = Some(returns_skipped);
                if is_bulk {
                    // There is no translation for the second one.
                    let always = match is_in_memory {
                        false => expr!(label == "x"),
                        true => expr!(string_position(label, label) == 0),
                    };
                    let condition = condition.clone().into_iter().fold(always, Expr::and);
                    opts.upsert_condition = Some(condition);
                    let opts = opts.return_records(true).return_errors(true);
                    let opts = opts.transaction(ash::opts::BulkTransaction::All);
                    let created = ash::bulk_create(inputs.clone(), resource, "create", opts);
                    return match created.errors.unwrap_or_default().first() {
                        Some(error) => Err(error.clone()),
                        None => Ok(created.records.unwrap_or_default()),
                    };
                }
                opts.upsert_condition = condition.clone();
                let touched = match is_in_memory {
                    false => expr!(touched + 1),
                    true => expr!(touched + 1 + string_position(label, label)),
                };
                let changeset = Changeset::for_create(resource, "create", inputs[0].clone(), opts);
                let changeset = changeset.atomic_update("touched", touched);
                ash::create(changeset, ()).map(|record| vec![record])
            };
            // Without the resource and the condition, which differ.
            let comparable = |result: ash::Result<Vec<Record>>| match result {
                Ok(records) => Ok(records.iter().map(written).collect::<Vec<_>>()),
                Err(error) => Err(error
                    .leaves()
                    .iter()
                    .map(|error| format!("{:?} {:?}", error.kind(), error.get("fields")))
                    .collect::<Vec<_>>()),
            };
            let (one, other) = (comparable(run(statement)), comparable(run(in_memory)));
            let what = format!(
                "{step}: {inputs:?} {fields:?} {by_key} {condition:?} {returns_skipped} {is_bulk}"
            );
            assert_eq!(one, other, "{what}");
            let kind = match &one {
                Ok(records) => format!("{:?}", records.first().map(|(metadata, _)| metadata)),
                Err(errors) => errors.concat(),
            };
            *outcomes.entry(kind).or_default() += 1;
            let stored = |resource: Resource| {
                let records = ash::read(Query::new(resource).sort("id"), ()).unwrap();
                comparable(Ok(records.into_records()))
            };
            assert_eq!(stored(statement), stored(in_memory), "after {what}");
        }
        // Creates, updates, skipped ones, and errors of the key and of a condition.
        assert!(outcomes.len() >= 5, "{outcomes:?}");
    }
}
