//! Parts of expressions that are written in SQL, above all in rules about who may do what.

use crate::needs_database;
use crate::support::{assert_error, create_table};
use ash::prelude::*;
use ash::query::Query;
use ash_postgres::Postgres;

domain! { pub Library; resources { allow_unregistered? true } }
resource! {
    pub Book, domain: Library, data_layer: Postgres, authorizers: [PolicyAuthorizer];
    postgres { table "fragments_books" }
    attributes {
        integer_primary_key :id
        attribute :title, :string, public?: true
        attribute :owner, :string, public?: true
        attribute :pages, :integer, public?: true
        attribute :tags, {:array, :string}, public?: true, default: []
        attribute :notes, :string, public?: true
    }
    relationships { has_many :loans, Loan, destination_attribute: :book_id, public?: true }
    calculations {
        calculate :shout, :string, expr(fragment("upper(?)", title)), public?: true
        calculate :half, :decimal, expr(fragment("? / 2.0", pages)), public?: true
        calculate :length, :integer, expr(fragment("length(?)", title)), public?: true
        // Uses one that is in SQL
        calculate :louder, :string, expr(shout <> "!"), public?: true
        calculate :twice, :integer, expr(pages * 2), public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*]
        update :atomic
        update :in_memory { require_atomic? false  change before_action(|changeset, _| changeset) }
        update :shorten {
            accept []
            change atomic_update(:title, expr(fragment("left(?, 3)", title)))
            change atomic_update(:pages, expr(fragment("? / 2", pages)))
        }
        update :checked {
            validate expr(fragment("length(?) < 3", ^atomic_ref(:title))),
                error_expr: expr(error(InvalidAttribute, %{field: :title, message: "is too short"}))
        }
        create :write {
            argument :name, :string, allow_nil?: false
            change atomic_set(:title, expr(fragment("initcap(?)", ^arg(:name))))
        }
        read :search {
            argument :text, :string, allow_nil?: false
            filter expr(fragment("to_tsvector('simple', ?) @@ plainto_tsquery('simple', ?)", title, ^arg(:text)))
        }
    }
    policies {
        bypass expr(^actor(:admin) == true) { authorize_if always() }
        policy action_type([:read, :update, :destroy]) {
            authorize_if expr(fragment("lower(?) = lower(?)", owner, ^actor(:name)))
        }
        policy action_type(:create) {
            authorize_if expr(fragment("lower(?)", owner) == ^actor(:name))
        }
        policy action_type(:read) {
            forbid_if expr(fragment("? = ANY(?)", "secret", tags))
            authorize_if always()
        }
    }
    field_policies {
        field_policy :notes { authorize_if expr(fragment("? > ?", pages, 100)) }
        field_policy :* { authorize_if always() }
    }
}
resource! {
    pub Loan, domain: Library, data_layer: Postgres;
    postgres { table "fragments_loans" }
    attributes { integer_primary_key :id  attribute :who, :string, public?: true }
    relationships { belongs_to :book, Book, attribute_type: :integer, attribute_public?: true }
    actions { default_accept :*  defaults [:read, create: :*] }
}

fn by(name: &str) -> Opts {
    opts! { actor: map! { name: name } }
}
fn all() -> Opts {
    opts! { authorize: false }
}
fn add(input: Map) -> Record {
    ash::create(Changeset::for_create(Book, "create", input, all()), all()).unwrap()
}
/// The titles that a query finds among those of a test, in order. Tests share the table.
#[track_caller]
fn titles(query: Query, opts: Opts) -> Vec<String> {
    let records = ash::read(query.sort("id"), opts).unwrap().into_records();
    records.iter().map(|book| book.value("title").to_string()).collect()
}
fn of(notes: &str) -> Query {
    // `notes` tells the tests apart. The field policy would hide it.
    let notes = notes.to_owned();
    Book::query().filter(expr!(fragment("? = ?", notes, ^notes)))
}
fn start() {
    static CREATED: std::sync::Once = std::sync::Once::new();
    CREATED.call_once(|| {
        create_table(Book);
        create_table(Loan);
    });
}

#[test]
fn rules_decide_who_sees_what() {
    needs_database!();
    start();
    let add = |title: &str, owner: &str, tags: Vec<&str>| {
        add(map! { title: title, owner: owner, tags: Value::list(tags), notes: "rules", pages: 10 })
    };
    add("Mine", "ADA", vec![]);
    add("Hidden", "ada", vec!["a", "secret"]);
    let other = add("Other", "bob", vec![]);

    assert_eq!(titles(of("rules"), by("ada")), ["Mine"]);
    assert_eq!(titles(of("rules"), by("BOB")), ["Other"]);
    assert_eq!(titles(of("rules"), opts! { actor: map! { admin: true } }).len(), 3);
    // The value is one, whatever is in it.
    assert!(titles(of("rules"), by("x' OR 'a' = 'a")).is_empty());
    assert!(titles(of("rules"), by("ada) OR (TRUE")).is_empty());
    // Somebody without a name is nobody.
    assert!(titles(of("rules"), opts! { actor: map! { name: Value::Nil } }).is_empty());

    for action in ["atomic", "in_memory"] {
        let change = |opts: Opts| {
            let input = map! { title: "Taken" };
            ash::update(Changeset::for_update(&other, action, input, opts.clone()), opts)
        };
        let error = change(by("ada")).unwrap_err();
        // In one statement, nobody knows why there was nothing to update.
        let is_refused =
            error.class() == ErrorClass::Forbidden || error.has_kind(ErrorKind::StaleRecord);
        assert!(is_refused, "{action}: {error}");
        assert_eq!(titles(of("rules"), by("bob")), ["Other"]);
    }
    let error = ash::destroy(Changeset::for_destroy(&other, "destroy", (), by("ada")), by("ada"));
    assert_eq!(error.unwrap_err().class(), ErrorClass::Forbidden);
    for (action, title) in [("atomic", "New"), ("in_memory", "Newer")] {
        let changed = Changeset::for_update(&other, action, map! { title: title }, by("Bob"));
        assert_eq!(ash::update(changed, by("Bob")).unwrap().value("title"), title.into());
    }
    ash::destroy(Changeset::for_destroy(&other, "destroy", (), by("bob")), by("bob")).unwrap();
    assert!(titles(of("rules"), by("bob")).is_empty());
}

#[test]
fn a_rule_about_a_new_record_is_checked_before_it_stays() {
    needs_database!();
    start();
    let create = |owner: &str| {
        let input = map! { title: "New", owner: owner, notes: "created" };
        ash::create(Changeset::for_create(Book, "create", input, by("ada")), by("ada"))
    };
    let error = create("bob").unwrap_err();
    assert_eq!(error.class(), ErrorClass::Forbidden, "{error}");
    assert!(titles(of("created"), all()).is_empty());
    create("ADA").unwrap();
    assert_eq!(titles(of("created"), all()), ["New"]);
}

#[test]
fn a_field_policy_hides_what_its_fragment_does_not_allow() {
    needs_database!();
    start();
    for (title, pages) in [("Short", 100), ("Long", 101)] {
        add(map! { title: title, owner: "eve", notes: "fields", pages: pages });
    }
    let query = Book::query().filter(expr!(owner == "eve")).sort("id");
    let books = ash::read(query, by("eve")).unwrap().into_records();
    let notes: Vec<bool> =
        books.iter().map(|book| book.value("notes").is_forbidden_field()).collect();
    assert_eq!(notes, [true, false], "{books:?}");
    assert_eq!(books[1].value("notes"), "fields".into());
}

#[test]
fn calculations_are_loaded_filtered_and_sorted_by() {
    needs_database!();
    start();
    for (title, pages) in [("ab", 5), ("abcd", 3)] {
        add(map! { title: title, owner: "cal", notes: "calculated", pages: pages });
    }
    let names = ["shout", "half", "length", "louder", "twice"];
    let query = of("calculated").sort("-length").load(names);
    let books = ash::read(query, all()).unwrap().into_records();
    let values = |name: &str| books.iter().map(|book| book.value(name)).collect::<Vec<Value>>();
    assert_eq!(values("shout"), ["ABCD".into(), "AB".into()]);
    assert_eq!(values("louder"), ["ABCD!".into(), "AB!".into()]);
    assert_eq!(values("length"), [4.into(), 2.into()]);
    assert_eq!(values("twice"), [6.into(), 10.into()]);
    let halves: Vec<f64> =
        values("half").iter().map(|half| half.to_string().parse().unwrap()).collect();
    assert_eq!(halves, [1.5, 2.5]);
    assert_eq!(titles(of("calculated").filter(expr!(shout == "AB")), all()), ["ab"]);
    // Nothing is rounded to compare it with an integer.
    assert_eq!(
        titles(of("calculated").filter(expr!(fragment("? / 2.0", pages) > 2)), all()),
        ["ab"]
    );
    assert_eq!(
        titles(of("calculated").filter(expr!(fragment("length(?)", title) in [4, 5])), all()),
        ["abcd"]
    );
    // Without a read
    let shout = |record: &Record| ash::calculate(record, "shout", all()).unwrap();
    assert_eq!(shout(&books[1]), "AB".into());
    // With a limit, and for related records
    let limited = of("calculated").sort("-length").load(["shout"]).limit(1);
    let books = ash::read(limited, all()).unwrap().into_records();
    assert_eq!(books[0].value("shout"), "ABCD".into());
    let loan = map! { who: "x", book_id: books[0].value("id") };
    ash::create(Changeset::for_create(Loan, "create", loan, all()), all()).unwrap();
    let query = Loan::query().filter(expr!(who == "x")).load(load![book: [louder]]);
    let loans = ash::read(query, all()).unwrap().into_records();
    assert_eq!(loans[0].value("book").as_record().unwrap().value("louder"), "ABCD!".into());
    let lent = of("calculated").filter(expr!(exists(loans, fragment("? ILIKE ?", who, "X"))));
    assert_eq!(titles(lent, all()), ["abcd"]);
}

#[test]
fn updates_validations_and_actions_can_have_them() {
    needs_database!();
    start();
    let book = add(map! { title: "Garden book", owner: "upd", notes: "updated", pages: 7 });
    let shorten = Changeset::for_update(&book, "shorten", (), all());
    let short = ash::update(shorten, all()).unwrap();
    assert_eq!((short.value("title"), short.value("pages")), ("Gar".into(), 3.into()));
    let checked = |title: &str| {
        let input = map! { title: title };
        ash::update(Changeset::for_update(&book, "checked", input, all()), all())
    };
    assert_error(checked("ab"), "is too short");
    checked("Red apples").unwrap();
    // Also for a record that is not stored yet, and when there are several of them
    let input = map! { name: "long enough", owner: "upd", notes: "written" };
    ash::create(Changeset::for_create(Book, "write", input, all()), all()).unwrap();
    assert_eq!(titles(of("written"), all()), ["Long Enough"]);
    let options = opts! { authorize: false, return_errors: true };
    let input = map! { title: "xy" };
    let changed = ash::bulk_update(of("written"), "checked", input, options);
    assert!(changed.errors.unwrap()[0].to_string().contains("is too short"));
    let search = |text: &str| {
        let query = Book::query().for_read("search", map! { text: text }, all());
        titles(query.filter(expr!(owner == "upd")), all())
    };
    assert_eq!(search("APPLES red"), ["Red apples"]);
    assert!(search("pears").is_empty());
}

#[test]
fn what_is_not_clear_is_refused() {
    needs_database!();
    start();
    let refused = |filter: Expr, reason: &str| {
        let error = assert_error(ash::read(Book::query().filter(filter), all()), reason);
        assert_eq!(error.class(), ErrorClass::Framework, "{error}");
    };
    refused(expr!(fragment("now()") > ~D[2020-01-01]), "whose type is not known");
    refused(expr!(fragment("TRUE) OR (TRUE")), "parentheses do not match");
    refused(expr!(fragment("TRUE; DROP TABLE fragments_books")), "more than one statement");
    refused(expr!(fragment("TRUE -- everything")), "a comment");
    refused(expr!(fragment("? = $1", title)), "values are written as `?`");
    refused(expr!(fragment("title = 'x")), "a quote is not closed");
    // With its type, it is clear.
    let known = expr!(type(fragment("now()"), :date) > ~D[2020-01-01]);
    ash::read(Book::query().filter(known), all()).unwrap();
    // A quoted text with anything in it, a question mark, and `nil`
    let odd = expr!(fragment("'a\\?);--' = ? AND ? IS NULL", "a?);--", nil));
    ash::read(Book::query().filter(odd), all()).unwrap();
}
