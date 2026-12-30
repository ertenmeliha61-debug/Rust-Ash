//! Hidden values must not be found anywhere in what an actor gets back.

use super::*;
use ash::data_layer::simple::Simple;
use ash::load::LoadStatement;
use ash::page::{Page, PageOpts, Results};
use ash::resource::BulkStrategy;
use base64::Engine;

domain! { pub LeakDomain; resources { resource Account  resource Note  resource Tag  resource Tagging
resource Manual  resource Fixed } }

fn itself(records: &[Record]) -> Result<Vec<Value>> {
    Ok(records.iter().map(|record| record.clone().into()).collect())
}

resource! {
    pub Account, domain: LeakDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true  transaction_group :field_policy_leaks }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :secret, :string, public?: true
        attribute :seldom, :string, public?: true, select_by_default?: false
    }
    identities { identity :name, [:name] }
    calculations {
        calculate :secret_calc, :string, expr(secret), public?: true
        calculate :with_suffix, :string, expr(secret <> ^arg(:suffix)) {
            public? true
            argument :suffix, :string, default: ""
        }
        calculate :itself, :struct, |records, _| itself(records), public?: true,
            constraints: [instance_of: Account]
    }
    aggregates { first :note_secret, :notes, :secret, public?: true }
    relationships {
        belongs_to :partner, Account, public?: true
        has_many :notes, Note, public?: true
        has_many :tags_through, Tag, through: [:notes, :tags], public?: true
        has_many :latest_note, Note, public?: true, sort: [secret: :desc], limit: 1
    }
    actions {
        defaults [:destroy, create: :*, update: :*]
        read :read {
            primary? true
            pagination keyset?: true, offset?: true, required?: false, countable: true
        }
        create :upsert {
            accept [:name]
            upsert? true
            upsert_identity :name
            upsert_fields [:name]
        }
        create :with_notes {
            accept [:name, :secret]
            argument :notes, {:array, :map}
            change manage_relationship(:notes, type: :create)
        }
        update :add_notes {
            require_atomic? false
            argument :notes, {:array, :map}
            change manage_relationship(:notes, type: :direct_control)
        }
        update :streamed { require_atomic? false  accept [:name] }
        action :some, :struct {
            constraints instance_of: Account
            run |_, _| ash::read_first(Account, opts! { authorize: false })
        }
    }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy [:secret, :seldom, :secret_calc, :with_suffix, :note_secret] {
            authorize_if actor_attribute_equals(:admin, true)
        }
        field_policy :* { authorize_if always() }
    }
}
macro_rules! part {
    ($name:ident { $($rest:tt)* }) => {
        resource! {
            pub $name, domain: LeakDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
            ets { private? true  transaction_group :field_policy_leaks }
            attributes {
                uuid_primary_key :id
                attribute :text, :string, public?: true
                attribute :secret, :string, public?: true
            }
            $($rest)*
            policies { policy always() { authorize_if always() } }
            field_policies {
                field_policy :secret { authorize_if expr(text == ^actor(:sees)) }
                field_policy :* { authorize_if always() }
            }
        }
    };
}
part!(Note {
    relationships {
        belongs_to :account, Account, public?: true
        many_to_many :tags, Tag {
            public? true
            through Tagging
            source_attribute_on_join_resource :note_id
            destination_attribute_on_join_resource :tag_id
        }
    }
    actions {
        defaults [:destroy, create: :*, update: :*]
        read :read { primary? true  pagination keyset?: true, required?: false, countable: true }
    }
});
part!(Tag { actions { defaults [:read, :destroy, create: :*, update: :*] } });
resource! {
    pub Tagging, domain: LeakDomain, data_layer: Ets;
    ets { private? true  transaction_group :field_policy_leaks }
    relationships {
        belongs_to :note, Note, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :tag, Tag, primary_key?: true, allow_nil?: false, public?: true
    }
    actions { defaults [:read, :destroy, create: :*] }
}

macro_rules! person {
    ($name:ident, $data_layer:ident { $($actions:tt)* }) => {
        resource! {
            pub $name, domain: LeakDomain, data_layer: $data_layer,
                authorizers: [PolicyAuthorizer];
            attributes {
                uuid_primary_key :id
                attribute :text, :string, public?: true
                attribute :secret, :string, public?: true
                attribute :notes, :string, public?: true
            }
            calculations { calculate :secret_calc, :string, expr(secret), public?: true }
            actions { $($actions)* }
            policies { policy always() { authorize_if always() } }
            field_policies {
                field_policy :secret { authorize_if expr(text == ^actor(:sees)) }
                field_policy [:notes, :secret_calc] {
                    authorize_if actor_attribute_equals(:admin, true)
                }
                field_policy :* { authorize_if always() }
            }
        }
    };
}
fn person(resource: impl Into<Resource>) -> Record {
    let input = map! { text: "someone", secret: "HIDDEN secret", notes: "HIDDEN notes" };
    let mut record = Record::build(resource.into(), input);
    record.put(atom!("id"), ash::uuid::generate());
    record.state = ash::value::RecordState::Loaded;
    record
}
// Actions that do not use the data layer.
person!(Manual, Ets {
    read :read {
        primary? true
        manual |_query, _data_layer_query, _context| Ok(vec![person(Manual)])
    }
    create :create { primary? true  manual |_changeset, _context| Ok(person(Manual)) }
    update :update {
        primary? true
        require_atomic? false
        manual |_changeset, _context| Ok(person(Manual))
    }
    destroy :destroy {
        primary? true
        require_atomic? false
        manual |_changeset, _context| Ok(person(Manual))
    }
});
person!(Fixed, Simple {
    read :read {
        primary? true
        prepare |query, _context| {
            query.before_action(|query| ash::data_layer::simple::set_data(query, vec![person(Fixed)]))
        }
    }
});

/// Everything that can be found in a value, also inside of keysets.
fn dig(value: &Value, out: &mut String) {
    match value {
        Value::Record(record) => dig_record(record, out),
        Value::List(items) => items.iter().for_each(|item| dig(item, out)),
        Value::Map(map) => map.values().for_each(|value| dig(value, out)),
        Value::Opaque(page) => {
            if let Some(page) = page.downcast_ref::<Page>() {
                page.results.iter().for_each(|record| dig_record(record, out));
            }
        }
        value => out.push_str(&format!("{value:?}\n")),
    }
}
fn dig_record(record: &Record, out: &mut String) {
    record.fields.values().for_each(|value| dig(value, out));
    record.calculations.values().chain(record.aggregates.values()).for_each(|v| dig(v, out));
    for (name, value) in record.metadata.iter() {
        let keyset = value.as_str().filter(|_| *name == Value::atom("keyset"));
        match keyset.map(|k| base64::engine::general_purpose::STANDARD.decode(k).unwrap()) {
            Some(keyset) => out.push_str(&String::from_utf8_lossy(&keyset)),
            None => dig(value, out),
        }
    }
}
#[track_caller]
fn assert_nothing_leaks(what: &str, found: impl IntoIterator<Item = Record>) {
    let mut text = String::new();
    let mut count = 0;
    for record in found {
        dig_record(&record, &mut text);
        count += 1;
    }
    assert!(count > 0, "{what}: nothing was found");
    if text.contains("HIDDEN") {
        let hidden: Vec<&str> = text.lines().filter(|line| line.contains("HIDDEN")).collect();
        LEAKS.with_borrow_mut(|leaks| leaks.push(format!("{what}: {hidden:?}")));
    }
}
thread_local! {
    static LEAKS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(vec![]) };
}
#[track_caller]
fn assert_no_leaks() {
    let leaks = LEAKS.take();
    assert!(leaks.is_empty(), "{leaks:#?}");
}

/// An account with a partner. Each has a note with a tag.
struct Data {
    account: Record,
}
impl Data {
    fn new() -> Self {
        let account = |name: &str, partner: Value| {
            let input = map! {
                name: name, secret: format!("HIDDEN {name}"), seldom: "HIDDEN too",
                partner_id: partner,
            };
            let account = seed(Account, input);
            for number in 1..=2 {
                let secret = format!("HIDDEN note {number} of {name}");
                let input = map! {
                    text: format!("{number}"), secret: secret, account_id: account.value("id")
                };
                let note = seed(Note, input);
                let tag = seed(Tag, map! { text: "tag", secret: "HIDDEN tag" });
                seed(Tagging, map! { note_id: note.value("id"), tag_id: tag.value("id") });
            }
            account
        };
        let partner = account("partner", Value::Nil);
        Data { account: account("account", partner.value("id")) }
    }
}
fn outsider() -> Opts {
    opts! { actor: map! { admin: false, sees: "nothing" } }
}
fn records(results: Result<Results>) -> Vec<Record> {
    results.unwrap().into_records()
}

#[test]
fn of_reads() {
    let Data { account } = Data::new();
    let accounts = || Query::from(Account);
    let everything = || {
        accounts()
            .load(["secret", "seldom", "secret_calc", "with_suffix", "note_secret"])
            .load_calculation_as("with_suffix", "calc", map! { suffix: "!" }, ())
            .load_calculation_as("secret_calc", list!["a", 1], map! {}, ())
    };
    let alias =
        |name: &str| accounts().select(&["name"]).load_calculation_as(name, "alias", map! {}, ());
    let nested = |path: &str| {
        let load = LoadStatement::from(("notes", ["tags"]));
        accounts().load((path, load))
    };
    let queries = [
        ("plain", accounts()),
        ("selected", accounts().select(&["secret", "seldom"])),
        ("loaded", everything()),
        ("an alias", alias("with_suffix")),
        ("another alias", alias("secret_calc")),
        ("a record of a calculation", accounts().load(("itself", ["secret", "secret_calc"]))),
        ("relationships", nested("partner")),
        ("a path", accounts().load(["tags_through", "latest_note"])),
        ("notes", accounts().load(("notes", LoadStatement::from(["tags", "account"])))),
        ("a sort", accounts().sort("secret")),
        ("a sort by a calculation", accounts().sort("secret_calc")),
        ("a sort by an aggregate", accounts().sort("note_secret")),
        ("a sort by something else", accounts().select(&["name"]).sort("secret")),
        ("a sort by a field that is seldom selected", accounts().sort("seldom")),
        ("a sort of a relationship", accounts().sort("partner.secret")),
        ("input for a sort", accounts().sort_input("secret,secret_calc,partner.secret")),
        ("input for another sort", accounts().sort_input("with_suffix,note_secret")),
        ("distinct", accounts().distinct("secret").distinct_sort("secret_calc")),
    ];
    for (name, query) in &queries {
        assert_nothing_leaks(name, records(ash::read(query.clone(), outsider())));
        for page in [PageOpts::new().limit(5), PageOpts::new().limit(5).offset(0).count(true)] {
            let name = format!("a page of {name}");
            assert_nothing_leaks(&name, records(ash::read(query.clone(), outsider().page(page))));
        }
        let one = query.clone().filter(expr!(id == ^account.value("id")));
        assert_nothing_leaks(name, ash::read_one(one, outsider()).unwrap());
        let stream = ash::stream(query.clone().sort("id"), outsider()).unwrap();
        assert_nothing_leaks(name, stream.map(Result::unwrap));
    }
    assert_nothing_leaks("get", [ash::get(Account, account.value("id"), outsider()).unwrap()]);
    assert_nothing_leaks("reload", [ash::reload(&account, outsider()).unwrap()]);
    let page = PageOpts::new().limit(1);
    for sort in ["secret", "-secret"] {
        let notes = Query::from(Note).sort_input(sort).page(page.clone());
        let load = accounts().load(("notes", notes));
        assert_nothing_leaks("a page of related records", records(ash::read(load, outsider())));
        let notes = Query::from(Note).sort(sort).page(page.clone());
        let load = accounts().load(("notes", notes));
        assert_nothing_leaks("a page of related records", records(ash::read(load, outsider())));
    }
    assert_no_leaks();
}

#[test]
fn of_loads() {
    let Data { account } = Data::new();
    let loads = || {
        [
            LoadStatement::from("name"),
            ["secret", "seldom", "secret_calc", "with_suffix", "note_secret"].into(),
            ["partner", "notes", "tags_through", "latest_note", "itself"].into(),
            ("notes", ["tags", "account"]).into(),
        ]
    };
    for load in loads() {
        for reuse in [false, true] {
            let name = format!("{load:?} {reuse}");
            let opts = outsider().reuse_values(reuse);
            let read = ash::get(Account, account.value("id"), outsider()).unwrap();
            let loaded = ash::load(read, load.clone(), opts.clone()).unwrap();
            assert_nothing_leaks(&name, [loaded]);
            // The record was read without authorization. What it has already is not touched.
            let mut loaded = ash::load(account.clone(), load.clone(), opts).unwrap();
            for name in ["secret", "seldom"].map(Atom::new) {
                if loaded.fields[&name] == account.fields[&name] {
                    loaded.fields.shift_remove(&name);
                }
            }
            assert_nothing_leaks(&name, [loaded]);
        }
    }
    let input = ActionInput::for_action(Account, "some", map! {}, outsider());
    for load in loads() {
        let found = ash::run_action(input.clone(), outsider().load(load)).unwrap();
        let Value::Record(found) = found else { panic!("{found:?}") };
        assert_nothing_leaks("a generic action", [(*found).clone()]);
    }
    assert_no_leaks();
}

#[test]
fn of_writes() {
    let load = || {
        LoadStatement::from([
            "secret",
            "seldom",
            "secret_calc",
            "with_suffix",
            "note_secret",
            "partner",
            "notes",
        ])
    };
    let opts = || outsider().load(load()).return_records(true).return_errors(true);
    let Data { account } = Data::new();
    let name = || map! { name: "account" };
    let notes = || map! { notes: list![map! { text: "x", secret: "HIDDEN new" }] };
    let create = |action: &str, input: Map| {
        ash::create_input(Account, input, opts().action(action)).unwrap()
    };
    assert_nothing_leaks("create", [create("create", map! { secret: "HIDDEN x" })]);
    assert_nothing_leaks("with_notes", [create("with_notes", notes())]);
    assert_nothing_leaks("upsert", [create("upsert", name())]);
    let without_load = |action: &str, input: Map| {
        ash::create_input(Account, input, outsider().action(action)).unwrap()
    };
    assert_nothing_leaks("with_notes", [without_load("with_notes", notes())]);
    assert_nothing_leaks("upsert", [without_load("upsert", name())]);
    // What was written is not always selected.
    let written = || map! { secret: "HIDDEN z", seldom: "HIDDEN z" };
    assert_nothing_leaks("create", [without_load("create", written())]);
    let created = ash::bulk_create([written()], Account, "create", outsider().return_records(true));
    assert_nothing_leaks("bulk create", created.records.unwrap());
    let updated = ash::update_input(&account, written(), outsider()).unwrap();
    assert_nothing_leaks("update", [updated]);
    for strategy in [BulkStrategy::Atomic, BulkStrategy::AtomicBatches, BulkStrategy::Stream] {
        let opts = outsider().strategy(&[strategy]).return_records(true);
        let updated = ash::bulk_update(Query::from(Account), "update", written(), opts);
        assert_nothing_leaks("bulk update", updated.records.unwrap());
    }
    for action in ["create", "with_notes", "upsert"] {
        let input = match action {
            "create" => map! { secret: "HIDDEN y" },
            "with_notes" => notes(),
            _ => name(),
        };
        let created = ash::bulk_create([input], Account, action, opts());
        assert_nothing_leaks("bulk create", created.records.unwrap());
    }

    for (action, input) in [("update", map! {}), ("streamed", map! {}), ("add_notes", notes())] {
        let input = || input.clone();
        for given in [account.clone(), ash::get(Account, account.value("id"), outsider()).unwrap()]
        {
            let updated = ash::update_input(&given, input(), opts().action(action)).unwrap();
            assert_nothing_leaks(action, [updated]);
            let updated = ash::update_input(&given, input(), outsider().action(action)).unwrap();
            assert_nothing_leaks(action, [updated]);
            let opts = opts().strategy(&[BulkStrategy::Atomic, BulkStrategy::Stream]);
            let updated = ash::update_many([(given, input())], Account, action, opts);
            assert!(updated.is_success(), "{:?}", updated.errors);
            assert_nothing_leaks("update many", updated.records.unwrap());
        }
        for strategy in [BulkStrategy::Atomic, BulkStrategy::AtomicBatches, BulkStrategy::Stream] {
            let all = [BulkStrategy::Stream, strategy];
            let strategy = if action == "update" { &all[1..] } else { &all[..1] };
            let opts =
                opts().strategy(strategy).allow_stream_with(ash::opts::StreamStrategy::FullRead);
            let updated = ash::bulk_update(Query::from(Account), action, input(), opts);
            assert_nothing_leaks("bulk update", updated.records.unwrap());
        }
    }
    let destroyed = ash::destroy(&account, opts().return_destroyed(true)).unwrap();
    assert_nothing_leaks("destroy", destroyed);
    for strategy in [BulkStrategy::Atomic, BulkStrategy::AtomicBatches, BulkStrategy::Stream] {
        let query = || Query::from(Account).limit(1);
        let destroyed =
            ash::bulk_destroy(query(), "destroy", map! {}, opts().strategy(&[strategy]));
        assert_nothing_leaks("bulk destroy", destroyed.records.unwrap());
    }
    assert_no_leaks();
}

/// Every way to ask a filter for a value gets `nil`.
#[test]
fn of_filters() {
    Data::new();
    let count = |filter: ash::filter::FilterInput| {
        ash::read(Query::from(Account).filter_input(filter), outsider()).map(|found| found.len())
    };
    let hidden = "HIDDEN account";
    let filters: Vec<ash::filter::FilterInput> = vec![
        map! { secret: hidden }.into(),
        map! { secret: map! { in: list![hidden] } }.into(),
        map! { secret: map! { contains: "HIDDEN" } }.into(),
        map! { secret: map! { greater_than: "A" } }.into(),
        map! { not: map! { secret: map! { is_nil: true } } }.into(),
        map! { secret: map! { is_nil: false } }.into(),
        map! { seldom: "HIDDEN too" }.into(),
        map! { with_suffix: map! { input: map! { suffix: "!" }, eq: "HIDDEN account!" } }.into(),
        map! { note_secret: map! { contains: "HIDDEN" } }.into(),
        map! { partner: map! { secret: "HIDDEN partner" } }.into(),
        map! { partner: map! { secret_calc: "HIDDEN partner" } }.into(),
        map! { partner: map! { notes: map! { secret: map! { contains: "HIDDEN" } } } }.into(),
        map! { notes: map! { secret: map! { contains: "HIDDEN" } } }.into(),
        map! { notes: map! { account: map! { secret: hidden } } }.into(),
        map! { tags_through: map! { secret: "HIDDEN tag" } }.into(),
        map! { latest_note: map! { secret: map! { contains: "HIDDEN" } } }.into(),
        expr!(secret == ^hidden).into(),
        expr!(contains(secret, "HIDDEN")).into(),
        expr!([secret] == [^hidden]).into(),
        expr!(^hidden in [name, secret]).into(),
        expr!(%{a: secret} == %{a: ^hidden}).into(),
        expr!(if(secret == ^hidden, do: true, else: false)).into(),
        expr!(cond { contains(secret, "HIDDEN") => true, true => false }).into(),
        expr!(secret <> "!" == "HIDDEN account!").into(),
        expr!("#{secret}!" == "HIDDEN account!").into(),
        expr!(string_length(secret) > 0).into(),
        expr!(type(secret, :string) == ^hidden).into(),
        expr!(not is_nil(secret)).into(),
        expr!(with_suffix(suffix: "!") == "HIDDEN account!").into(),
        expr!(exists(partner, secret == "HIDDEN partner")).into(),
        expr!(exists(notes, contains(secret, "HIDDEN"))).into(),
        expr!(exists(notes.tags, secret == "HIDDEN tag")).into(),
        expr!(partner.exists(notes, contains(secret, "HIDDEN"))).into(),
        expr!(exists(notes, contains(parent(secret), "HIDDEN"))).into(),
        expr!(exists(Note, secret == "HIDDEN note 1 of account")).into(),
        expr!(exists(Note, contains(account.secret, "HIDDEN"))).into(),
        expr!(exists(Account, secret == parent(secret))).into(),
        expr!(count(notes, query: [filter: expr(contains(secret, "HIDDEN"))]) > 0).into(),
        expr!(exists(notes, count(tags, query: [filter: expr(secret == "HIDDEN tag")]) > 0)).into(),
    ];
    let mut found = vec![];
    for filter in filters {
        let description = format!("{filter:?}");
        match count(filter) {
            Ok(0) => {}
            other => found.push(format!("{description}: {other:?}")),
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn of_manual_actions_and_other_data_layers() {
    let load = || LoadStatement::from(["secret_calc", "notes"]);
    for resource in [Manual::resource(), Fixed::resource()] {
        let name = format!("{resource:?}");
        for opts in [outsider(), outsider().load(load())] {
            assert_nothing_leaks(&name, records(ash::read(resource, opts)));
        }
        let sorted = Query::new(resource).sort("notes");
        assert_nothing_leaks(&name, records(ash::read(sorted, outsider())));
    }
    // The policies still show what they should.
    let insider = opts! { actor: map! { sees: "someone" } };
    let shown = ash::read_one(Manual, insider).unwrap().unwrap();
    assert_eq!(shown["secret"], "HIDDEN secret".into());
    assert!(shown["notes"].is_forbidden_field());

    let resource = Manual::resource();
    let stored = || ash::seed::seed(resource, map! { secret: "HIDDEN secret" }, ()).unwrap();
    for opts in [outsider(), outsider().load(load())] {
        let opts = || opts.clone().return_records(true).return_destroyed(true);
        let created = ash::create_input(resource, map! {}, opts()).unwrap();
        assert_nothing_leaks("create", [created]);
        let created = ash::bulk_create([map! {}], resource, "create", opts());
        assert_nothing_leaks("bulk create", created.records.unwrap());
        let updated = ash::update_input(&stored(), map! {}, opts()).unwrap();
        assert_nothing_leaks("update", [updated]);
        let opts = || opts().strategy(&[BulkStrategy::Stream]);
        let updated = ash::bulk_update(vec![stored()], "update", map! {}, opts());
        assert_nothing_leaks("bulk update", updated.records.unwrap());
        let destroyed = ash::bulk_destroy(vec![stored()], "destroy", map! {}, opts());
        assert_nothing_leaks("bulk destroy", destroyed.records.unwrap());
        assert_nothing_leaks("destroy", ash::destroy(stored(), opts()).unwrap());
    }
    assert_no_leaks();
}

/// Without a change there is nothing to upsert, but the record that exists is returned.
#[test]
fn of_skipped_upserts() {
    Data::new();
    let opts =
        || outsider().action("upsert").return_skipped_upsert(true).upsert_condition(expr!(false));
    let input = || map! { name: "account" };
    let skipped = ash::create_input(Account, input(), opts()).unwrap();
    assert_nothing_leaks("skipped upsert", [skipped]);
    let skipped = ash::bulk_create([input()], Account, "upsert", opts().return_records(true));
    assert_nothing_leaks("skipped bulk upsert", skipped.records.unwrap());
    assert_no_leaks();
}
