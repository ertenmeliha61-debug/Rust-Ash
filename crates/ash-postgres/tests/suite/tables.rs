//! Tables that were made by others, names, and the helper that creates tables.

use crate::needs_database;
use crate::support::*;
use ash::prelude::*;
use ash_postgres::{CreateTable, Postgres};

domain! { pub Shapes; resources { allow_unregistered? true } }

#[test]
fn columns_can_have_other_types() {
    needs_database!();
    enum_type! { pub Mood { :happy, :sad } }
    resource! {
        pub Legacy, domain: Shapes, data_layer: Postgres;
        postgres { table "tables_legacy" }
        attributes {
            integer_primary_key :id
            attribute :small, :integer, public?: true
            attribute :name, :string, public?: true
            attribute :code, :string, public?: true
            attribute :mood, Mood, public?: true
            attribute :ratio, :float, public?: true
            attribute :data, :map, public?: true
            attribute :at, :utc_datetime_usec, public?: true
            attribute :amount, :decimal, public?: true
            attribute :mail, :ci_string, public?: true
            attribute :created, :utc_datetime, generated?: true
        }
        actions { defaults [:read, :destroy, create: :*, update: :*] }
    }
    client()
        .batch_execute(
            r#"CREATE TABLE tables_legacy (
                 id serial PRIMARY KEY, small smallint, name varchar(10), code char(3), mood text,
                 ratio real, data json, at timestamptz, amount numeric(10, 2), mail text,
                 created timestamptz DEFAULT now()
               )"#,
        )
        .unwrap();
    let at = "2024-06-01T12:00:00.123456Z".parse::<ash::UtcDateTime>().unwrap();
    let input = map! {
        small: 7, name: "Ada", code: "abc", mood: "happy", ratio: 0.5, data: map! { ("a"): 1 },
        at: at, amount: "1.5", mail: "Ada@Example.com",
    };
    let created = ash::create_input(Legacy, input, ()).unwrap();
    assert_eq!((&created["small"], &created["at"]), (&7.into(), &at.into()));
    assert_eq!((&created["mood"], &created["data"].field("a")), (&Value::atom("happy"), &1.into()));
    assert!(!created["created"].is_nil());

    let filter = expr!(
        small == 7 and name == "Ada" and code == "abc" and mood == :happy and ratio < 1 and at == ^at
            and amount == 1.5 and at > ^(at - jiff::SignedDuration::from_hours(1)) and small + 40_000 > 40_000
    );
    let found = |filter: Expr| {
        ash::read(Query::new(Legacy).filter(filter), ()).unwrap().into_records().len()
    };
    assert_eq!(found(filter), 1);
    assert_eq!(found(expr!(at < ^at or at != ^at)), 0);
    // A plain text is still compared without case.
    assert_eq!(found(expr!(mail == "ADA@example.COM")), 1);
    let later =
        ash::update_input(&created, map! { at: at + jiff::SignedDuration::from_hours(24) }, ())
            .unwrap();
    assert_eq!(later["at"], (at + jiff::SignedDuration::from_hours(24)).into());
    let stored: String = client()
        .query_one("SELECT to_char(at AT TIME ZONE 'UTC', 'DD HH24:MI') FROM tables_legacy", &[])
        .unwrap()
        .get(0);
    assert_eq!(stored, "02 12:00");
    assert_eq!(ash::sum(Legacy, "small", ()).unwrap(), 7.into());
    assert_eq!(ash::max(Legacy, "small", ()).unwrap(), 7.into());
    assert_eq!(ash::max(Legacy, "name", ()).unwrap(), "Ada".into());
    // What does not fit into the column is an error of PostgreSQL.
    assert_error(
        ash::create_input(Legacy, map! { small: 100_000 }, ()),
        "a number is out of range",
    );
}

/// Everything that could end a name or a text.
const EVIL: &str = r#"x"; DROP TABLE tables_victims; -- ' \ $1 "#;

#[test]
fn names_and_values_can_not_inject_anything() {
    needs_database!();
    resource! {
        pub Evil, domain: Shapes, data_layer: Postgres;
        postgres { table "tables\"; DROP TABLE tables_victims; --" }
        attributes {
            uuid_primary_key :id
            attribute :text, :string, public?: true, source: :"text\" = '' OR 1 = 1; --", constraints: [trim?: false]
            attribute :ci, :ci_string, public?: true
            attribute :kind, :atom, public?: true
            attribute :meta, :map, public?: true
            attribute :tags, {:array, :string}, public?: true, constraints: [items: [trim?: false]]
            attribute :count, :integer, public?: true, default: 0
        }
        identities { identity :"by\"text", [:text] }
        actions { defaults [:read, :destroy, create: :*, update: :*] }
    }
    let mut client = client();
    client.batch_execute("CREATE TABLE tables_victims (id integer)").unwrap();
    create_table(Evil);
    let input = map! {
        text: EVIL, ci: EVIL, kind: Value::atom(EVIL), meta: map! { (EVIL): EVIL }, tags: [EVIL],
    };
    let created = ash::create_input(Evil, input.clone(), ()).unwrap();
    assert_eq!((&created["text"], &created["tags"]), (&EVIL.into(), &list![EVIL]));
    assert_eq!(created["meta"].field(EVIL), EVIL.into());
    assert_error(ash::create_input(Evil, input, ()), "text: has already been taken");

    let count = |filter: Expr| ash::count(Query::new(Evil).filter(filter), ()).unwrap();
    let evil = Value::from(EVIL);
    for filter in [
        expr!(text == ^evil),
        expr!(text in [^evil, "b"]),
        expr!(contains(text, ^evil)),
        expr!(string_ends_with(text, ^evil)),
        expr!(string_starts_with(ci, ^(EVIL.trim().to_uppercase()))),
        expr!(kind == ^evil),
        expr!(text <> ^evil == ^format!("{EVIL}{EVIL}")),
        expr!(has(tags, ^evil)),
        Expr::call("get_path", vec![Expr::field("meta"), evil.clone().into()]).eq(EVIL),
        expr!(if text == ^evil { ^evil } else { "b" } == ^evil),
    ] {
        assert_eq!(count(filter.clone()), 1, "{filter:?}");
        assert_eq!(count(filter.clone().not()), 0, "{filter:?}");
    }
    // Wildcards mean nothing.
    for text in ["%", "_", "\\", "' OR ''='"] {
        assert_eq!(count(expr!(text == ^text)), 0);
        assert_eq!(count(expr!(string_starts_with(text, ^text))), 0);
    }
    // Input that comes as a map, and sorts by names.
    let input = map! { ("text"): map! { ("eq"): EVIL } };
    let filtered = Query::new(Evil).filter_input(input);
    assert_eq!(ash::read(filtered, ()).unwrap().into_records().len(), 1);
    assert!(ash::read(Query::new(Evil).filter_input(map! { (EVIL): 1 }), ()).is_err());
    assert!(ash::read(Query::new(Evil).sort_input(EVIL), ()).is_err());
    let locked = Query::new(Evil).lock(ash::data_layer::LockType::from(EVIL));
    assert!(ash::read(locked, ()).is_err());

    let changeset = Changeset::for_update(&created, "update", (), ())
        .atomic_update("text", expr!(^evil <> text))
        .filter(expr!(text == ^evil));
    assert_eq!(ash::update(changeset, ()).unwrap()["text"], format!("{EVIL}{EVIL}").into());
    assert!(client.batch_execute("SELECT * FROM tables_victims").is_ok());
}

#[test]
fn a_table_with_everything() {
    needs_database!();
    // It has an identity with `nils_distinct? false`.
    if server_version() < 15 {
        return;
    }
    resource! {
        pub Full, domain: Shapes, data_layer: Postgres;
        resource { base_filter expr(state != :"it's gone") }
        postgres {
            table "full"
            schema "ash tables"
            identity_index_names [by_code: "the code"]
        }
        attributes {
            uuid_primary_key :id
            attribute :code, :string, public?: true
            attribute :mail, :ci_string, public?: true
            attribute :state, :atom, public?: true, default: :new
            attribute :number, :integer, public?: true
        }
        identities {
            identity :by_code, [:code]
            identity :by_mail, [:mail] { where expr(number > 5 and code != "$1") }
            identity :by_number, [:number], nils_distinct?: false
        }
        actions { defaults [:read, create: :*] }
    }
    client().batch_execute(r#"DROP SCHEMA IF EXISTS "ash tables" CASCADE"#).unwrap();
    let helper = CreateTable::new(Full);
    let statements = helper.statements().unwrap();
    let expected = [
        r#"CREATE SCHEMA IF NOT EXISTS "ash tables""#,
        "CREATE EXTENSION IF NOT EXISTS citext",
        "CREATE TABLE \"ash tables\".\"full\" (\n  \"id\" uuid NOT NULL,\n  \"code\" text,\n  \
         \"mail\" citext,\n  \"state\" text,\n  \"number\" bigint,\n  \
         CONSTRAINT \"full_pkey\" PRIMARY KEY (\"id\")\n)",
        r#"CREATE UNIQUE INDEX "the code" ON "ash tables"."full" ("code") WHERE ("state" <> 'it''s gone'::text)"#,
        r#"CREATE UNIQUE INDEX "full_by_mail_index" ON "ash tables"."full" ("mail") WHERE (("number" > '5'::bigint) AND ("code" <> '$1'::text) AND ("state" <> 'it''s gone'::text))"#,
        r#"CREATE UNIQUE INDEX "full_by_number_index" ON "ash tables"."full" ("number") NULLS NOT DISTINCT WHERE ("state" <> 'it''s gone'::text)"#,
    ];
    assert_eq!(statements, expected);
    helper.run().unwrap();
    assert_error(helper.run(), "already exists");

    let create = |input: Map, opts: Opts| ash::create_input(Full, input, opts);
    create(map! { code: "a", mail: "A@b", number: 10 }, Opts::new()).unwrap();
    for (input, field) in [
        (map! { code: "a", number: 11 }, "code"),
        (map! { mail: "a@B", number: 11, code: "b" }, "mail"),
        (map! { number: 10 }, "number"),
    ] {
        let error = create(input, Opts::new()).unwrap_err().to_string();
        assert!(error.contains(&format!("{field}: has already been taken")), "{error}");
    }
    create(map! { mail: "a@b", number: 1 }, Opts::new()).unwrap();
    // The conditions of the identity find its index.
    let mut opts = Opts::new().upsert(true).upsert_identity("by_mail");
    opts.upsert_fields = Some(ash::resource::UpsertFields::Replace(vec![atom!("code")]));
    let upserted = create(map! { mail: "a@b", number: 12, code: "c" }, opts).unwrap();
    assert_eq!((&upserted["number"], &upserted["code"]), (&10.into(), &"c".into()));
    // Here `nil` is a value like any other.
    let mut opts = Opts::new().upsert(true).upsert_identity("by_number");
    opts.upsert_fields = Some(ash::resource::UpsertFields::Replace(vec![atom!("code")]));
    let first = create(map! { code: "d" }, opts.clone()).unwrap();
    let second = create(map! { code: "e" }, opts.clone()).unwrap();
    assert_eq!((&second["id"], &second["code"]), (&first["id"], &"e".into()));
    // The same when the record is changed in memory.
    let changeset = Changeset::for_create(Full, "create", map! { code: "f" }, opts.clone())
        .atomic_update("mail", expr!(string_split(code, "x") == [] || "split"));
    let third = ash::create(changeset, ()).unwrap();
    assert_eq!((&third["id"], &third["code"]), (&first["id"], &"f".into()));

    client().batch_execute(r#"DROP INDEX "ash tables".full_by_number_index"#).unwrap();
    assert_error(create(map! {}, opts), "is upserted by need a unique index");

    Postgres::drop_table(Full).unwrap();
    assert_error(ash::read(Full, ()), "does not exist");
    client().batch_execute(r#"DROP SCHEMA "ash tables""#).unwrap();
}

#[test]
fn long_names_are_cut_off_like_postgresql_does() {
    needs_database!();
    resource! {
        pub Long, domain: Shapes, data_layer: Postgres;
        postgres { table "tables_with_a_name_that_is_too_long_for_the_names_of_an_index" }
        attributes { uuid_primary_key :id, writable?: true  attribute :name, :string, public?: true }
        identities { identity :unique_name, [:name] }
        actions { defaults [:read, create: :*] }
    }
    create_table(Long);
    let id = "6b2f5a0e-93c3-4a6f-8a52-000000000001";
    let create = |name: &str| ash::create_input(Long, map! { id: id, name: name }, ());
    create("a").unwrap();
    assert_error(create("b"), "id: has already been taken");
    assert_error(ash::create_input(Long, map! { name: "a" }, ()), "name: has already been taken");
}

#[test]
fn definitions_that_do_not_work_are_reported() {
    let problem = |resource: Resource| resource.verify().unwrap_err().to_string();
    resource! {
        pub NoTable, domain: Shapes, data_layer: Postgres;
        attributes { uuid_primary_key :id }
        actions { defaults [:read] }
    }
    assert!(problem(NoTable.into()).contains("Must configure a table"));
    resource! {
        pub Nested, domain: Shapes, data_layer: Postgres;
        postgres { table "x" }
        attributes { uuid_primary_key :id  attribute :lists, {:array, {:array, :string}} }
        actions { defaults [:read] }
    }
    let message = problem(Nested.into());
    assert!(message.contains("can not store values of the type {:array, {:array"), "{message}");
    resource! {
        pub Tenants, domain: Shapes, data_layer: Postgres;
        postgres { table "x" }
        multitenancy { strategy :context }
        attributes { uuid_primary_key :id }
        actions { defaults [:read] }
    }
    assert!(problem(Tenants.into()).contains("does not support multitenancy"));
    resource! {
        pub Untranslated, domain: Shapes, data_layer: Postgres;
        resource { base_filter expr(string_position(name, "a") == 1) }
        postgres { table "x" }
        attributes { uuid_primary_key :id  attribute :name, :string }
        actions { defaults [:read] }
    }
    assert!(problem(Untranslated.into()).contains("string_position"));
}
