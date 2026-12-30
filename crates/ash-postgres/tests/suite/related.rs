//! Related records in filters, sorts, calculations and writes. That the filters mean the same as in
//! memory is covered by the tests in `parity`.

use crate::support::*;
use ash::prelude::*;
use ash::sort::SortOrder;
use ash_postgres::Postgres;
use std::time::Duration;

domain! { pub Library; resources { allow_unregistered? true } }

resource! {
    pub Author, domain: Library, data_layer: Postgres;
    postgres { table "related_authors" }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :rank, :integer, public?: true
        attribute :retired, :boolean, public?: true, default: false
    }
    relationships {
        has_many :books, Book, public?: true
        has_many :long_books, Book {
            public? true  read_action :long  read_action_arguments %{pages: 500}
        }
        has_one :best_book, Book { public? true  sort [pages: :desc] }
        has_many :own_books, Book { public? true  filter expr(title == ^actor(:title)) }
        has_many :notes, Note { public? true }
    }
    calculations { calculate :label, :string, expr(name <> "!") { public? true } }
    actions {
        defaults [create: :*, update: :*]
        read :read { primary? true  filter expr(not retired) }
        create :rank_up {
            upsert? true  upsert_identity :name  accept [:name, :rank]
            upsert_condition expr(exists(books, pages > 100))
        }
    }
    identities { identity :name, [:name] }
}
resource! {
    pub Book, domain: Library, data_layer: Postgres;
    postgres { table "related_books" }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :pages, :integer, public?: true
    }
    relationships {
        belongs_to :author, Author, public?: true, attribute_public?: true
        belongs_to :shelf, Shelf, public?: true, attribute_public?: true
        belongs_to :archive, Archive, public?: true, attribute_public?: true
    }
    calculations {
        calculate :author_name, :string, expr(author.name) { public? true }
        calculate :author_label, :string, expr(author.label || "?") { public? true }
        calculate :some_book_of_author, :string, expr(author.books.title) { public? true }
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        read :long { argument :pages, :integer  filter expr(pages >= ^arg(:pages)) }
        read :pages { pagination keyset?: true, required?: false }
        update :grow { accept []  change atomic_update(:pages, expr(pages + author.rank)) }
    }
}
resource! {
    pub Note, domain: Library, data_layer: Postgres;
    postgres { table "related_notes" }
    multitenancy { strategy :attribute  attribute :org }
    attributes {
        uuid_primary_key :id
        attribute :org, :string
        attribute :text, :string, public?: true
    }
    relationships { belongs_to :author, Author, public?: true, attribute_public?: true }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub Shelf, domain: Library, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :floor, :integer, public?: true }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub Archive, domain: Library, data_layer: Postgres;
    postgres { table "related_archives"  repo :related_archive }
    attributes { uuid_primary_key :id  attribute :year, :integer, public?: true }
    actions { defaults [:read, create: :*] }
}

/// The tables are made once, and every test has authors and books with names of its own.
fn start() -> bool {
    static STARTED: std::sync::Once = std::sync::Once::new();
    if !crate::support::start() {
        return false;
    }
    STARTED.call_once(|| {
        create_table(Author);
        create_table(Book);
        create_table(Note);
        start_repo("related_archive", "", 2, Duration::from_secs(10));
        create_table(Archive);
    });
    true
}
fn create(resource: impl Into<Resource>, input: Map) -> Record {
    ash::create_input(resource, input, ()).unwrap()
}
fn titles(query: Query, opts: impl Into<Opts>) -> Vec<String> {
    let records = ash::read(query, opts).unwrap().into_records();
    let mut titles: Vec<String> =
        records.iter().map(|record| record.value("title").to_string()).collect();
    titles.sort();
    titles
}
/// An author with books, which have the given titles and pages.
fn author(name: &str, rank: i32, books: &[(&str, i32)]) -> Record {
    let author = create(Author, map! { name: name, rank: rank });
    for (title, pages) in books {
        create(Book, map! { title: *title, pages: *pages, author_id: author["id"].clone() });
    }
    author
}

#[test]
fn records_are_sorted_by_values_of_related_records() {
    if !start() {
        return;
    }
    author("sort b", 1, &[("sort 1", 1), ("sort 2", 2)]);
    author("sort a", 2, &[("sort 3", 3)]);
    create(Book, map! { title: "sort 4" });
    let sorted = |sort: Vec<(&str, SortOrder)>| {
        let sort: Vec<(Atom, SortOrder)> =
            sort.into_iter().map(|(name, order)| (Atom::new(name), order)).collect();
        Query::new(Book).filter(expr!(string_starts_with(title, "sort"))).sort(sort)
    };
    let read = |query: Query| -> Vec<String> {
        let records = ash::read(query, ()).unwrap().into_records();
        records.iter().map(|record| record.value("title").to_string()).collect()
    };
    let by_author =
        || sorted(vec![("author_name", SortOrder::AscNilsFirst), ("title", SortOrder::Desc)]);
    assert_eq!(read(by_author()), ["sort 4", "sort 3", "sort 2", "sort 1"]);
    assert_eq!(read(by_author().limit(2).offset(1)), ["sort 3", "sort 2"]);
    let by_label = sorted(vec![("author_label", SortOrder::Desc), ("title", SortOrder::Asc)]);
    assert_eq!(read(by_label), ["sort 1", "sort 2", "sort 3", "sort 4"]);
    // The calculations themselves are computed in memory.
    let loaded = ash::read(by_author().load(["author_name", "author_label"]), ()).unwrap();
    let labels: Vec<Value> =
        loaded.into_records().iter().map(|book| book.value("author_label")).collect();
    assert_eq!(labels, ["?", "sort a!", "sort b!", "sort b!"].map(Value::from));

    // Pages continue after the value of a related record.
    let mut after: Option<String> = None;
    let mut found = vec![];
    loop {
        let page = ash::page::PageOpts::new().limit(1);
        let page = after.take().map_or(page.clone(), |after| page.after(after));
        let query = by_author().for_read("pages", (), ());
        let records = ash::read(query, opts! { page: page }).unwrap().into_records();
        let Some(last) = records.last() else { break };
        found.push(last.value("title").to_string());
        after = ash::page::Page::keyset_of(last).map(str::to_owned);
    }
    assert_eq!(found, ["sort 4", "sort 3", "sort 2", "sort 1"]);

    let many = sorted(vec![("some_book_of_author", SortOrder::Asc)]);
    assert_error(ash::read(many, ()), "a value of `books`, which can be many records");
}

#[test]
fn only_records_that_the_relationship_leads_to_are_related() {
    if !start() {
        return;
    }
    let ada = author("only ada", 1, &[("only 1", 100), ("only 2", 600)]);
    let bob = author("only bob", 1, &[("only 3", 700)]);
    let authors = |filter: Expr, opts: Opts| {
        let query =
            Query::new(Author).filter(expr!(string_starts_with(name, "only"))).filter(filter);
        let mut names = ash::list(query, "name", opts).unwrap();
        names.sort();
        names
    };
    let books = |filter: Expr| {
        titles(Query::new(Book).filter(expr!(string_starts_with(title, "only"))).filter(filter), ())
    };
    // The arguments of the action that reads them.
    assert_eq!(
        authors(expr!(exists(long_books, title == "only 1")), Opts::new()),
        Vec::<Value>::new()
    );
    assert_eq!(authors(expr!(long_books.title == "only 2"), Opts::new()), ["only ada".into()]);
    // The actor.
    let reader = |title: &str| opts! { actor: map! { title: title } };
    assert_eq!(authors(expr!(exists(own_books, true)), reader("only 3")), ["only bob".into()]);
    assert_eq!(authors(expr!(is_nil(own_books.pages)), reader("only 3")), ["only ada".into()]);
    assert_eq!(authors(expr!(exists(own_books, true)), Opts::new()), Vec::<Value>::new());
    // The filter of the primary read action.
    assert_eq!(books(expr!(exists(author, rank == 1))), ["only 1", "only 2", "only 3"]);
    ash::update_input(&bob, map! { retired: true }, ()).unwrap();
    assert_eq!(books(expr!(exists(author, rank == 1))), ["only 1", "only 2"]);
    assert_eq!(books(expr!(is_nil(author.rank))), ["only 3"]);
    // The tenant.
    for org in ["one", "two"] {
        let input = map! { text: org, author_id: ada["id"].clone() };
        ash::create_input(Note, input, opts! { tenant: org }).unwrap();
    }
    let has_note = expr!(exists(notes, text == "one"));
    assert_eq!(authors(has_note.clone(), opts! { tenant: "one" }), ["only ada".into()]);
    assert!(authors(has_note.clone(), opts! { tenant: "two" }).is_empty());
    let without_tenant = ash::read(Query::new(Author).filter(has_note), ());
    assert_error(without_tenant, "require a tenant");
    // One of many, which would have to be found first.
    let best = ash::read(Query::new(Author).filter(expr!(best_book.pages > 100)), ());
    assert_error(best, "best_book is not filterable");
    let best = ash::read(Query::new(Author).filter(expr!(exists(best_book, pages > 100))), ());
    assert_error(best, "only has some of the records");
}

/// In memory, only the first of them counts there.
#[test]
fn any_of_many_records_can_match_inside_of_exists() {
    if !start() {
        return;
    }
    author("any", 1, &[("any 1", 1), ("any 2", 2), ("any 3", 3)]);
    for (title, pages, expected) in
        [("any 1", 1, 3), ("any 2", 2, 3), ("any 3", 3, 3), ("any 1", 2, 0)]
    {
        let filter = expr!(exists(author, books.title == ^title and books.pages == ^pages));
        assert_eq!(ash::count(Query::new(Book).filter(filter), ()).unwrap(), expected);
    }
}

#[test]
fn writes_can_use_related_records() {
    if !start() {
        return;
    }
    let ada = author("write ada", 10, &[("write 1", 100), ("write 2", 200)]);
    author("write bob", 1, &[("write 3", 300)]);
    create(Book, map! { title: "write 4", pages: 400 });
    let books = || {
        let query =
            Query::new(Book).filter(expr!(string_starts_with(title, "write"))).sort("title");
        ash::read(query, ()).unwrap().into_records()
    };
    let pages = || -> Vec<Value> { books().iter().map(|book| book.value("pages")).collect() };
    // The new value comes from a related record. There is none for the last book.
    let mine = || Query::new(Book).filter(expr!(string_starts_with(title, "write")));
    let options = || Opts::new().return_records(true).return_errors(true);
    let result =
        ash::bulk_update(mine().filter(expr!(author.rank > 0)), "grow", map! {}, options());
    assert_eq!(result.records.map(|records| records.len()), Some(3), "{:?}", result.errors);
    assert_eq!(pages(), [110.into(), 210.into(), 301.into(), 400.into()]);
    let first = Changeset::for_update(&books()[0], "grow", (), ());
    assert_eq!(ash::update(first, ()).unwrap()["pages"], 120.into());

    // A limit, which needs the records to be found first.
    let query = mine().filter(expr!(author.rank == 10)).sort("title").limit(1);
    let result = ash::bulk_update(query, "update", map! { pages: 5 }, options());
    assert_eq!(result.records.map(|records| records.len()), Some(1), "{:?}", result.errors);
    assert_eq!(pages(), [5.into(), 210.into(), 301.into(), 400.into()]);

    // An upsert whose condition is about related records.
    let upsert = |name: &str, rank: i32| {
        ash::create(
            Changeset::for_create(Author, "rank_up", map! { name: name, rank: rank }, ()),
            (),
        )
    };
    assert_eq!(upsert("write ada", 11).unwrap()["id"], ada["id"]);
    author("write eve", 1, &[("write 5", 5)]);
    assert_eq!(upsert("write eve", 2).unwrap_err().class(), ErrorClass::Invalid);
    let rank = |name: &str| {
        let query = Query::new(Author).filter(expr!(name == ^name));
        ash::read_one(query, ()).unwrap().unwrap().value("rank")
    };
    assert_eq!((rank("write ada"), rank("write eve")), (11.into(), 1.into()));

    // Locks are only for the records themselves.
    transact(Book, || {
        let query = mine().filter(expr!(author.name == "write ada")).lock("for_update");
        let locked = ash::read(query, ())?.into_records();
        assert_eq!(locked.len(), 2);
        let mut other = client();
        let mut lock = |table: &str| {
            other.query(&format!("SELECT 1 FROM {table} FOR UPDATE NOWAIT"), &[]).is_ok()
        };
        assert!(lock("related_authors") && !lock("related_books"));
        Ok(())
    })
    .unwrap();

    let query = mine().filter(expr!(is_nil(author.name)));
    let result = ash::bulk_destroy(query, "destroy", (), options());
    assert_eq!(result.records.map(|records| records.len()), Some(1), "{:?}", result.errors);
    assert_eq!(books().len(), 4);
}

/// They are read first, and the filter uses their keys.
#[test]
fn records_in_other_data_layers_and_databases_can_not_be_joined() {
    if !start() {
        return;
    }
    let shelf = create(Shelf, map! { floor: 1 });
    let archive = create(Archive, map! { year: 1999 });
    let ada = author("other", 1, &[]);
    let input = map! {
        title: "other", author_id: ada["id"].clone(), shelf_id: shelf["id"].clone(),
        archive_id: archive["id"].clone(),
    };
    create(Book, input);
    let found = |filter: Expr| titles(Query::new(Book).filter(filter), ());
    assert_eq!(found(expr!(shelf.floor == 1)), ["other"]);
    assert_eq!(found(expr!(exists(archive, year == 1999) and author.name == "other")), ["other"]);
    assert!(found(expr!(archive.year == 2000)).is_empty());
    let options = Opts::new().return_records(true).return_errors(true);
    let query = Query::new(Book).filter(expr!(shelf.floor == 1));
    let result = ash::bulk_update(query, "update", map! { pages: 1 }, options);
    assert_eq!(result.records.map(|records| records.len()), Some(1), "{:?}", result.errors);
    let authors = |filter: Expr| ash::count(Query::new(Author).filter(filter), ());
    assert_eq!(authors(expr!(exists(books, exists(shelf, floor == 1)))).unwrap(), 1);
    // What depends on the record can not be read first.
    let depends = expr!(exists(books, exists(shelf, floor == parent(pages))));
    assert_error(authors(depends), "is not in the same database");
    let pages = ash::read(Query::new(Book).filter(expr!(archive.year > pages)), ());
    assert!(pages.is_err());
}

enum_type! { pub KeyStatus { :open, :closed } }
macro_rules! keyed {
    ($name:ident, $links:ident, $data_layer:ident, [$($section:tt)*], [$($links_section:tt)*]) => {
        resource! {
            pub $name, domain: Library, data_layer: $data_layer;
            $($section)*
            attributes {
                uuid_primary_key :id
                attribute :label, :string, public?: true
                attribute :text, :string, public?: true
                attribute :ci, :ci_string, public?: true
                attribute :int, :integer, public?: true
                attribute :float, :float, public?: true
                attribute :decimal, :decimal, public?: true
                attribute :atom, :atom, public?: true
                attribute :status, KeyStatus, public?: true
                attribute :uid, :uuid, public?: true
                attribute :duration, :duration, public?: true
                attribute :meta, :map, public?: true
            }
            relationships {
                has_many :same_text, $name, public?: true, source_attribute: :text, destination_attribute: :text
                has_many :same_ci, $name, public?: true, source_attribute: :ci, destination_attribute: :ci
                has_many :same_decimal, $name, public?: true, source_attribute: :decimal, destination_attribute: :decimal
                has_many :same_duration, $name, public?: true, source_attribute: :duration, destination_attribute: :duration
                has_many :same_meta, $name, public?: true, source_attribute: :meta, destination_attribute: :meta
                has_many :atom_status, $name {
                    public? true  source_attribute :atom  destination_attribute :status
                    validate_destination_attribute? false
                }
                has_many :uid_text, $name {
                    public? true  source_attribute :uid  destination_attribute :text
                    validate_destination_attribute? false
                }
                has_many :text_ci, $name {
                    public? true  source_attribute :text  destination_attribute :ci
                    validate_destination_attribute? false
                }
                has_many :ci_text, $name {
                    public? true  source_attribute :ci  destination_attribute :text
                    validate_destination_attribute? false
                }
                has_many :int_float, $name {
                    public? true  source_attribute :int  destination_attribute :float
                    validate_destination_attribute? false
                }
                has_many :int_decimal, $name {
                    public? true  source_attribute :int  destination_attribute :decimal
                    validate_destination_attribute? false
                }
                has_many :text_atom, $name {
                    public? true  source_attribute :text  destination_attribute :atom
                    validate_destination_attribute? false
                }
                has_many :status_text, $name {
                    public? true  source_attribute :status  destination_attribute :text
                    validate_destination_attribute? false
                }
                // A filter that can use the parent compares durations like `==` does.
                has_many :filtered_duration, $name {
                    public? true  source_attribute :duration  destination_attribute :duration
                    filter expr(label != parent(label))
                }
                has_many :links, $links, public?: true, source_attribute: :text, destination_attribute: :from_text
                many_to_many :linked, $name {
                    public? true  through $links  join_relationship :links
                    source_attribute :text  source_attribute_on_join_resource :from_text
                    destination_attribute_on_join_resource :to_text  destination_attribute :ci
                }
                has_many :ci_links, $links {
                    public? true  source_attribute :text  destination_attribute :from_ci
                    validate_destination_attribute? false
                }
                many_to_many :ci_linked, $name {
                    public? true  through $links  join_relationship :ci_links
                    source_attribute :text  source_attribute_on_join_resource :from_ci
                    destination_attribute_on_join_resource :to_text  destination_attribute :text
                }
                has_many :through_ci, $name, through: [:links, :by_ci], public?: true
            }
            actions { defaults [:read, create: :*] }
        }
        resource! {
            pub $links, domain: Library, data_layer: $data_layer;
            $($links_section)*
            attributes {
                uuid_primary_key :id
                attribute :from_text, :string, public?: true
                attribute :from_ci, :ci_string, public?: true
                attribute :to_text, :string, public?: true
            }
            relationships {
                has_many :by_ci, $name {
                    public? true  source_attribute :to_text  destination_attribute :ci
                    validate_destination_attribute? false
                }
            }
            actions { defaults [:read, create: :*] }
        }
    };
}
keyed!(EtsKeyed, EtsKeyedLink, Ets, [ets { private? true }], [ets { private? true }]);
keyed!(PostgresKeyed, PostgresKeyedLink, Postgres, [postgres { table "related_keyed" }],
    [postgres { table "related_keyed_links" }]);

/// SQL has fewer differences between values: 1 is equal to 1.0 there, and a month to 30 days.
#[test]
fn keys_are_equal_when_loading_the_relationship_finds_them_equal() {
    if !start() {
        return;
    }
    create_table(PostgresKeyed);
    create_table(PostgresKeyedLink);
    let uid = "6b2f5a0e-93c3-4a6f-8a52-00000000000a";
    let records = [
        map! {
            label: "one", text: "ada", ci: "ADA", int: 1, float: 2.0, decimal: "1", atom: "open",
            status: "closed", uid: uid, duration: "P1M", meta: map! { ("a"): 1 },
        },
        map! {
            label: "two", text: uid, ci: "Ada", int: 2, float: 1.0, decimal: "1.0", atom: Value::atom("ada"),
            status: "open", duration: "P30D", meta: map! { ("a"): 1.0 },
        },
        map! { label: "three", text: "open", ci: "x", duration: "P30D", meta: map! { ("a"): 1.0 } },
    ];
    let link = map! { from_text: "ada", from_ci: "ADA", to_text: "aDA" };
    for (keyed, links) in [
        (Resource::from(EtsKeyed), Resource::from(EtsKeyedLink)),
        (PostgresKeyed.into(), PostgresKeyedLink.into()),
    ] {
        records.iter().for_each(|input| drop(create(keyed, input.clone())));
        create(links, link.clone());
    }
    // The records that are related to each one.
    let found = |keyed: Resource, name: &str| -> Result<Vec<String>> {
        let mut found = vec![];
        for from in ["one", "two", "three"] {
            for to in ["one", "two", "three"] {
                let is_related = Expr::exists(&[name], expr!(label == ^to));
                let query = Query::new(keyed).filter(expr!(label == ^from)).filter(is_related);
                if ash::exists(query, ())? {
                    found.push(format!("{from} {to}"));
                }
            }
        }
        Ok(found)
    };
    let loaded = |keyed: Resource, name: &str| -> Vec<String> {
        let mut loaded = vec![];
        for from in ["one", "two", "three"] {
            // On its own, since the values of all records are converted to the other type at once.
            let query = Query::new(keyed).filter(expr!(label == ^from)).load(Atom::new(name));
            let Ok(record) = ash::read_one(query, ()) else { continue };
            for related in record.unwrap().related_list(Atom::new(name)) {
                loaded.push(format!("{from} {}", related.value("label")));
            }
        }
        loaded.sort_by_key(|pair| {
            let rank = |label: &str| ["one", "two", "three"].iter().position(|one| *one == label);
            pair.split(' ').map(rank).collect::<Vec<_>>()
        });
        loaded
    };
    let itself = ["one one", "two two", "three three"];
    for (name, expected) in [
        ("same_text", itself.as_slice()),
        ("same_ci", &["one one", "one two", "two one", "two two", "three three"]),
        ("same_decimal", &["one one", "one two", "two one", "two two"]),
        ("same_duration", &["one one", "two two", "two three", "three two", "three three"]),
        ("same_meta", &["one one", "two two", "two three", "three two", "three three"]),
        ("atom_status", &["one two"]),
        ("uid_text", &["one two"]),
        ("linked", &["one one", "one two"]),
    ] {
        assert_eq!(found(PostgresKeyed.into(), name).unwrap(), expected, "{name}");
        assert_eq!(loaded(PostgresKeyed.into(), name), expected, "loading {name}");
        assert_eq!(loaded(EtsKeyed.into(), name), expected, "loading {name} in ETS");
    }
    for name in [
        "text_ci",
        "ci_text",
        "int_float",
        "int_decimal",
        "text_atom",
        "status_text",
        "filtered_duration",
        "ci_linked",
        "through_ci",
    ] {
        assert_error(found(PostgresKeyed.into(), name), "a relationship from");
    }
}

/// Ash looks for the name in the resource that the path starts at.
#[test]
fn parents_at_the_end_of_a_path_have_attributes_of_their_own() {
    if !start() {
        return;
    }
    let filter = expr!(author.exists(books, pages > parent(pages)));
    let books = ash::read(Query::new(Book).filter(filter), ());
    assert_error(books, "`pages`, which is not an attribute of");
}
