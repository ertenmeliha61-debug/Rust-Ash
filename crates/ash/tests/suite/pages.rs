//! Paginated reads: offset and keyset pages, counts, and the pages around a page.

use crate::support::{assert_error, id, see, seen};
use ash::page::{Page, PageOpts, PageRequest, PageType, Results};
use ash::prelude::*;
use ash::sort::SortOrder;

domain! { pub PagesDomain; resources { allow_unregistered? true } }

resource! {
    pub PagesPost, domain: PagesDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [create: :*]
        read :read {
            primary? true
            pagination offset?: true, required?: true, default_limit: 25
        }
    }
    attributes { uuid_primary_key :id  attribute :body, :string, public?: true }
    relationships { belongs_to :user, PagesUser, public?: true }
}
resource! {
    pub PagesUser, domain: PagesDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [create: :*, update: :*]
        read :offset { pagination offset?: true, countable: true, required?: true }
        read :optional_offset { pagination offset?: true, countable: true, required?: false }
        read :paginate_by_default {
            pagination offset?: true, countable: true, required?: false, paginate_by_default?: true,
                default_limit: 3
        }
        read :offset_countable_by_default {
            pagination offset?: true, countable: :by_default, required?: false
        }
        read :offset_with_default {
            pagination offset?: true, countable: true, required?: false, default_limit: 25
        }
        read :keyset { pagination keyset?: true, countable: true }
        read :keyset_before_action {
            prepare |query, _| query.before_action(|query| {
                query.filter(expr!(name in ["0", "1", "2"]))
            })
            pagination keyset?: true, countable: true
        }
        read :optional_keyset { pagination keyset?: true, countable: true, required?: false }
        read :keyset_countable_by_default {
            pagination keyset?: true, countable: :by_default, required?: false
        }
        read :both_required {
            primary? true
            pagination keyset?: true, offset?: true, countable: true
        }
        read :both_optional {
            pagination keyset?: true, offset?: true, countable: true, default_limit: 25
        }
        read :small_max_page_size {
            pagination keyset?: true, offset?: true, countable: true, max_page_size: 3
        }
        read :hooked {
            prepare |query, _| query.after_action(|_, users: Vec<Record>| {
                see(users.len().to_string());
                Ok(users)
            })
            pagination keyset?: true, offset?: true, countable: true, default_limit: 3,
                max_page_size: 5
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :subname, :string, public?: true
        attribute :secret_name, :string, public?: true, sensitive?: true
        attribute :data, :term, public?: true
    }
    aggregates { count :count_of_posts, :posts { public? true } }
    calculations {
        calculate :name_with_arg, :string, expr(name) {
            public? true
            argument :does_nothing, :boolean, allow_nil?: false
        }
    }
    relationships { has_many :posts, PagesPost, destination_attribute: :user_id, public?: true }
}

/// Users with the names 0 to 9.
fn users() -> Vec<Record> {
    (0..10).map(|i| user(map! { name: i.to_string() })).collect()
}
/// The users also have as many posts as their name says.
fn users_with_posts() {
    for (count, user) in users().iter().enumerate() {
        for _ in 0..count {
            let input = map! { user_id: id(user) };
            ash::create_input(PagesPost::resource(), input, ()).unwrap();
        }
    }
}
fn user(input: Map) -> Record {
    ash::create_input(PagesUser::resource(), input, ()).unwrap()
}
fn query() -> Query {
    PagesUser::query()
}
fn by_name(order: SortOrder) -> Query {
    query().sort([("name", order)])
}
fn limit(limit: usize) -> PageOpts {
    PageOpts::new().limit(limit)
}
fn read(query: Query, action: &str, page: PageOpts) -> Page {
    let results = ash::read(query, opts! { action: action, page: page }).unwrap();
    results.into_page().expect("a page")
}
fn names(records: &[Record]) -> String {
    records.iter().map(|record| record["name"].to_string()).collect::<Vec<_>>().join(" ")
}
fn keyset(record: &Record) -> String {
    record.get_metadata("keyset").and_then(Value::as_str).expect("a keyset").to_string()
}
/// The names on the page relative to a page.
fn around(page: &Page, request: PageRequest) -> String {
    names(&ash::page(page, request).unwrap())
}

#[test]
fn pagination_can_be_required() {
    assert_error(ash::read(query(), opts! { page: false }), "Pagination is required");
    let page = PageOpts::new().offset(1);
    assert_error(ash::read(query(), opts! { page: page }), "Limit is required");
    let results = ash::read(query(), opts! { action: "offset_with_default" }).unwrap();
    assert!(results.page().is_none() || results.page().unwrap().limit == Some(25));
}

#[test]
fn unpaginated_reads_ignore_pages() {
    users();
    let read = |query: Query, action: &str| {
        ash::unpaginated_read(query, opts! { action: action }).unwrap().len()
    };
    assert_eq!(read(query(), "offset"), 10);
    assert_eq!(read(query(), "paginate_by_default"), 10);
    assert_eq!(read(query().page(limit(2)), "offset"), 10);
    assert_eq!(read(query().limit(4), "offset"), 4);
    let opts = opts! { action: "offset", page: limit(2) };
    assert_error(ash::unpaginated_read(query(), opts), "unknown options [:page]");
}

#[test]
fn invalid_pages() {
    users();
    for page in [PageOpts::new().after("x").offset(1), limit(0)] {
        let opts = opts! { action: "both_optional", page: page };
        let error = ash::read(query(), opts.clone()).unwrap_err();
        assert_eq!(error.errors()[0].kind(), ErrorKind::InvalidPage);
        let error = ash::read_one(query(), opts).unwrap_err();
        assert_eq!(error.errors()[0].kind(), ErrorKind::InvalidPage);
    }
}

#[test]
fn page_options_of_the_query() {
    users();
    for action in ["optional_offset", "optional_keyset"] {
        let read = |query: Query| ash::read(query, opts! { action: action }).unwrap();
        let everything = read(query().page(false));
        assert!(matches!(everything, Results::List(_)));
        assert_eq!(everything.len(), 10);
        assert_eq!(read(query().page(limit(5))).into_page().unwrap().len(), 5);
        assert_eq!(super::pages::read(query().page(limit(5)), action, limit(3)).len(), 3);
    }
    let query = by_name(SortOrder::Desc).filter(expr!(name < "5")).page(limit(1));
    let page = ash::read(query, ()).unwrap().into_page().unwrap();
    assert_eq!(names(&page), "4");
    assert_eq!(around(&page, PageRequest::Next), "3");
}

#[test]
fn relationships_are_not_paginated() {
    users_with_posts();
    let user =
        ash::read_first(query().filter(expr!(name == "9")), opts! { action: "optional_offset" });
    let user = ash::load(user.unwrap().unwrap(), ("posts", "user"), ()).unwrap();
    assert_eq!(user.related_list("posts").len(), 9);
}

/// Counts only include what the actor can see.
mod authorized_counts {
    use super::*;

    resource! {
        pub PagesOwned, domain: PagesDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        actions {
            default_accept :*
            defaults [create: :*]
            read :read { primary? true  pagination offset?: true, default_limit: 5 }
            read :non_countable { pagination offset?: true, default_limit: 5, countable: false }
        }
        attributes { uuid_primary_key :id  attribute :owner_id, :string, public?: true }
        policies { policy always() { authorize_if expr(owner_id == ^actor(:id)) } }
    }

    #[test]
    fn of_actors() {
        for owner in ["foo", "bar", "foo"] {
            let input = map! { owner_id: owner };
            let opts = opts! { authorize: false };
            ash::create_input(PagesOwned::resource(), input, opts).unwrap();
        }
        let count = |opts: Opts| {
            let page = PageOpts::new().count(true);
            Ok(ash::read(PagesOwned::query(), opts.page(page))?.into_page().unwrap().count)
        };
        let foo = || opts! { actor: map! { id: "foo" } };
        assert_eq!(count(opts! { authorize: false }).unwrap(), Some(3));
        assert_eq!(count(foo()).unwrap(), Some(2));
        let error: Result<_> = count(foo().action("non_countable"));
        assert_error(error, "cannot be counted while paginating");
    }
}

mod offsets {
    use super::*;

    fn offset(limit: usize, offset: usize) -> PageOpts {
        super::limit(limit).offset(offset)
    }

    #[test]
    fn limits_offsets_and_counts() {
        users();
        let read = |action, page| super::read(by_name(SortOrder::Asc), action, page);
        assert_eq!(names(&read("optional_offset", limit(5))), "0 1 2 3 4");
        assert_eq!(names(&read("optional_offset", offset(5, 5))), "5 6 7 8 9");
        assert_eq!(
            names(&super::read(by_name(SortOrder::Desc), "offset", offset(5, 5))),
            "4 3 2 1 0"
        );
        assert_eq!(read("optional_offset", limit(1)).count, None);
        assert_eq!(read("optional_offset", limit(1).count(true)).count, Some(10));
        assert_eq!(read("optional_offset", offset(1, 5).count(true)).count, Some(10));
        assert_eq!(read("offset_countable_by_default", limit(1)).count, Some(10));
        assert_eq!(read("offset_countable_by_default", limit(1).count(false)).count, None);
        let page = ash::read(query(), opts! { action: "paginate_by_default" }).unwrap();
        assert_eq!(page.into_page().unwrap().len(), 3);
    }

    #[test]
    fn pages_around_a_page() {
        users();
        let page = |offset_: usize| {
            let query = by_name(SortOrder::Desc).filter(expr!(name in ["4", "3", "2", "1", "0"]));
            super::read(query, "offset", offset(1, offset_).count(true))
        };
        assert_eq!(names(&page(1)), "3");
        assert_eq!(around(&page(1), PageRequest::Next), "2");
        assert_eq!(around(&page(1), PageRequest::Prev), "4");
        assert_eq!(around(&page(2), PageRequest::First), "4");
        assert_eq!(around(&page(1), PageRequest::Last), "0");
        assert_eq!(around(&page(1), PageRequest::Current), "3");
        assert_eq!(around(&page(1), PageRequest::Number(5)), "0");
    }
}

mod keysets {
    use super::*;
    use SortOrder::*;

    fn after(limit: usize, record: &Record) -> PageOpts {
        super::limit(limit).after(keyset(record))
    }
    fn before(limit: usize, record: &Record) -> PageOpts {
        super::limit(limit).before(keyset(record))
    }

    #[test]
    fn nils_are_paged_through() {
        for i in 0..10 {
            let subname = (i % 2 == 0).then(|| i.to_string());
            user(map! { name: i.to_string(), subname: subname });
        }
        for (order, first, second) in [
            (Asc, "0 2 4 6 8", "1 3 5 7 9"),
            (AscNilsFirst, "1 3 5 7 9", "0 2 4 6 8"),
            (DescNilsFirst, "9 7 5 3 1", "8 6 4 2 0"),
        ] {
            let query = query().sort([("subname", order), ("name", order)]).select(&["name"]);
            let page = read(query.clone(), "keyset", limit(5));
            assert_eq!(names(&page), first, "{order:?}");
            let next = read(query.clone(), "keyset", after(5, &page[4]));
            assert_eq!(names(&next), second, "{order:?}");

            // The last record of the page is the first one of the other half.
            let page = read(query.clone(), "keyset", limit(6));
            assert_eq!(names(&page), format!("{first} {}", &second[..1]), "{order:?}");
            let next = read(query, "keyset", after(6, &page[5]));
            assert_eq!(names(&next), &second[2..], "{order:?}");
        }
    }

    #[test]
    fn limits_and_counts() {
        users();
        let read = |action, page| super::read(by_name(Asc), action, page);
        let everything = ash::read(query(), opts! { action: "optional_keyset", page: false });
        assert_eq!(everything.unwrap().len(), 10);
        assert_eq!(read("optional_keyset", limit(5)).len(), 5);
        assert_eq!(read("optional_keyset", limit(1)).count, None);
        assert_eq!(read("keyset_countable_by_default", limit(1)).count, Some(10));
        assert_eq!(read("keyset_countable_by_default", limit(1).count(false)).count, None);

        let page = read("keyset", limit(1).count(true));
        assert_eq!(page.count, Some(10));
        assert_eq!(read("keyset", after(1, &page[0]).count(true)).count, Some(10));
        let last = &read("keyset", limit(100)).results[9];
        let page = read("keyset", before(2, last).count(true));
        assert_eq!((names(&page).as_str(), page.count), ("7 8", Some(10)));
    }

    #[test]
    fn counts_after_before_action_hooks() {
        users();
        let page = read(query(), "keyset_before_action", limit(1).count(true));
        assert_eq!(page.count, Some(3));
        let next = read(query(), "keyset_before_action", after(1, &page[0]).count(true));
        assert_eq!(next.count, Some(3));
    }

    #[test]
    fn invalid_keysets() {
        users();
        let error = |query: Query, keyset: &str| {
            let opts = opts! { action: "keyset", page: limit(1).after(keyset) };
            assert_error(ash::read(query, opts), "Invalid value provided as a keyset").to_string()
        };
        error(query(), "~");
        // A keyset for another sort does not fit.
        let page = read(query(), "keyset", limit(1));
        assert!(error(by_name(Asc), &keyset(&page[0])).contains(&keyset(&page[0])));
    }

    #[test]
    fn keysets_have_the_values_of_the_sort() {
        use base64::Engine;
        users();
        let page = read(by_name(Asc), "keyset", limit(1));
        let decoded = base64::engine::general_purpose::STANDARD.decode(keyset(&page[0])).unwrap();
        let expected = format!(r#"["0","{}"]"#, page[0]["id"]);
        assert_eq!(String::from_utf8(decoded).unwrap(), expected);
    }

    #[test]
    fn after_and_before() {
        users();
        let at = |name: &str, order| {
            let filter = expr!(name == ^name);
            read(by_name(order).filter(filter), "both_required", limit(1)).results.remove(0)
        };
        let (four, five) = (at("4", Asc), at("5", Desc));
        let read = |query, page| names(&super::read(query, "both_required", page));
        assert_eq!(read(by_name(Asc), after(5, &four)), "5 6 7 8 9");
        assert_eq!(read(by_name(Desc), after(5, &five)), "4 3 2 1 0");
        let query = by_name(Desc).filter(expr!(name != "4"));
        assert_eq!(read(query, after(5, &five)), "3 2 1 0");
        assert_eq!(read(by_name(Asc), before(2, &four)), "2 3");
        assert_eq!(read(by_name(Asc), before(5, &four)), "0 1 2 3");
    }

    #[test]
    fn the_primary_key_is_the_default_sort() {
        users();
        let mut ids: Vec<Value> =
            ash::unpaginated_read(query(), ()).unwrap().iter().map(id).collect();
        ids.sort();
        let first = read(query(), "keyset", limit(1));
        let second = read(query(), "keyset", after(1, &first[0]));
        let again = read(query(), "keyset", before(1, &second[0]));
        assert_eq!([id(&first[0]), id(&second[0])], ids[..2]);
        assert_eq!(id(&again[0]), ids[0]);
    }

    #[test]
    fn sorted_by_aggregates() {
        users_with_posts();
        let at = |count: i64| {
            let query = query().filter(expr!(count_of_posts == ^count)).sort("count_of_posts");
            read(query, "both_required", limit(1)).results.remove(0)
        };
        let read = |order, page| {
            let page =
                super::read(query().sort([("count_of_posts", order)]), "both_required", page);
            (names(&page), page.more)
        };
        assert_eq!(read(Asc, after(4, &at(4))), ("5 6 7 8".into(), true));
        assert_eq!(read(Asc, after(4, &at(5))), ("6 7 8 9".into(), false));
        assert_eq!(read(Asc, before(3, &at(4))), ("1 2 3".into(), true));
        assert_eq!(read(Asc, before(4, &at(4))), ("0 1 2 3".into(), false));
        assert_eq!(read(Desc, after(5, &at(4))), ("3 2 1 0".into(), false));
    }

    #[test]
    fn sorted_by_calculations_with_arguments() {
        users();
        let args = || map! { does_nothing: true };
        let filter = expr!(name_with_arg(does_nothing: true) == "4");
        for (order, expected) in [(Asc, "5 6 7 8 9"), (Desc, "3 2 1 0")] {
            let query = query().sort([("name_with_arg", args(), order)]);
            let page = read(query.clone().filter(filter.clone()), "both_required", limit(1));
            let next = read(query, "both_required", after(5, &page[0]));
            assert_eq!(names(&next), expected);
        }
        let query = query()
            .sort([("name_with_arg", args(), Asc)])
            .load(LoadStatement::from([("name_with_arg", args())]));
        let page = read(query, "both_required", limit(1).offset(4));
        let next = ash::page(&page, PageRequest::Next).unwrap();
        assert_eq!(next[0]["name_with_arg"], "5".into());
    }

    #[test]
    fn sorted_by_expressions() {
        users();
        let page = read(query().sort([(expr!(name), Asc)]), "keyset", limit(3));
        assert_eq!(names(&page), "0 1 2");
        assert_eq!(around(&page, PageRequest::Next), "3 4 5");
    }

    #[test]
    fn pages_around_a_page() {
        users();
        let query = by_name(Desc).filter(expr!(name in ["4", "3", "2", "1", "0"]));
        let page = read(query, "optional_keyset", limit(1));
        assert_eq!(names(&page), "4");
        assert_eq!(around(&page, PageRequest::Prev), "4");
        let next = ash::page(&page, PageRequest::Next).unwrap();
        assert_eq!(names(&next), "3");
        assert_eq!(around(&next, PageRequest::Prev), "4");
        assert_eq!(around(&next, PageRequest::First), "4");
        assert_eq!(around(&next, PageRequest::Current), "3");
    }

    #[test]
    fn values_without_a_keyset() {
        let data = |i: i64| Value::from((atom!("a"), i));
        for i in 0..3 {
            user(map! { name: "term", data: data(i) });
        }
        let query = || query().sort("data");
        let error = ash::read(query(), opts! { action: "keyset", page: limit(1) });
        let text = error.unwrap_err().to_string();
        assert!(
            text.contains("sorted by :data") && text.contains("keyset_signing_secret"),
            "{text}"
        );
        let everything = ash::read(query(), opts! { action: "optional_keyset" }).unwrap();
        let without = |user: &Record| user.get_metadata("keyset").is_none_or(Value::is_nil);
        assert!(everything.iter().all(without));

        // The batches of a stream continue from a keyset, unless everything is in the first one.
        let stream = |batch_size: usize| {
            let opts = opts! { action: "both_required", batch_size: batch_size };
            ash::stream(query(), opts)?
                .map(|user| Ok(user?.value("data")))
                .collect::<Result<Vec<_>>>()
        };
        let text = stream(2).unwrap_err().to_string();
        assert!(
            text.contains("sorted by :data") && text.contains("keyset_signing_secret"),
            "{text}"
        );
        assert_eq!(stream(3).unwrap(), [data(0), data(1), data(2)]);
    }
}

mod both {
    use super::*;

    #[test]
    fn records_of_offset_pages_have_keysets() {
        users();
        let page = read(query(), "both_optional", limit(10));
        assert_eq!(page.type_, PageType::Offset);
        assert!(page.iter().all(|user| !keyset(user).is_empty()));
    }

    #[test]
    fn the_size_of_pages_is_capped() {
        let users = users();
        let page = |page| read(by_name(SortOrder::Asc), "small_max_page_size", page);
        let first = page(limit(100).offset(0));
        assert_eq!((first.type_, first.limit, first.more), (PageType::Offset, Some(3), true));
        assert_eq!(names(&first), "0 1 2");
        assert_eq!(around(&first, PageRequest::Next), "3 4 5");
        let last = page(limit(100).offset(9));
        assert_eq!((last.limit, last.more, last.len()), (Some(3), false, 1));
        assert_eq!(names(&last), users[9]["name"].to_string());

        let after = page(limit(100).after(keyset(&first[2])));
        assert_eq!((after.type_, after.limit, after.more), (PageType::Keyset, Some(3), true));
        assert_eq!(names(&after), "3 4 5");
        assert_eq!(around(&after, PageRequest::Next), "6 7 8");
    }

    #[test]
    fn every_record_is_on_a_page_even_after_the_end() {
        users();
        for (action, page, type_) in [
            ("both_required", limit(4).offset(0), PageType::Offset),
            ("both_required", limit(4), PageType::Offset),
            ("keyset", limit(4), PageType::Keyset),
        ] {
            let mut page = read(by_name(SortOrder::Asc), action, page);
            assert_eq!(page.type_, type_);
            let mut pages = vec![];
            for _ in 0..5 {
                pages.push((names(&page), page.more));
                page = ash::page(&page, PageRequest::Next).unwrap();
            }
            let expected =
                [("0 1 2 3", true), ("4 5 6 7", true), ("8 9", false), ("", false), ("", false)];
            assert_eq!(pages, expected.map(|(names, more)| (names.to_string(), more)));
        }
    }
}

/// The limit and the offset of a query say which records there are to page through.
#[test]
fn limited_queries() {
    users();
    let query = || by_name(SortOrder::Asc).offset(2).limit(5);
    assert_eq!(names(&ash::unpaginated_read(query(), ()).unwrap()), "2 3 4 5 6");
    for (page, expected) in [
        (limit(2).offset(0), vec![("2 3", true), ("4 5", true), ("6", false), ("", false)]),
        (limit(5).offset(0), vec![("2 3 4 5 6", false)]),
        (limit(7).offset(0), vec![("2 3 4 5 6", false)]),
        (limit(7).offset(3), vec![("5 6", false)]),
        (limit(7), vec![("2 3 4 5 6", false)]),
    ] {
        let mut page = read(query(), "both_required", page.count(true));
        assert_eq!(page.count, Some(5));
        let mut pages = vec![];
        for _ in 0..expected.len() {
            pages.push((names(&page), page.more));
            page = ash::page(&page, PageRequest::Next).unwrap();
        }
        let expected: Vec<_> =
            expected.into_iter().map(|(names, more)| (names.to_string(), more)).collect();
        assert_eq!(pages, expected);
    }
    // What the query skips is not skipped again on the pages that follow.
    let mut page = read(by_name(SortOrder::Asc).offset(3), "keyset", limit(3));
    let mut pages = vec![names(&page)];
    while page.more {
        page = ash::page(&page, PageRequest::Next).unwrap();
        pages.push(names(&page));
    }
    assert_eq!(pages, ["3 4 5", "6 7 8", "9"]);
}

/// The record that tells whether there are more is not shown to hooks.
mod hooks {
    use super::*;

    fn read(page: PageOpts) -> Page {
        super::read(by_name(SortOrder::Asc), "hooked", page)
    }

    #[test]
    fn see_the_records_of_the_page() {
        users();
        seen();
        for (page, expected, more) in [
            (limit(3).offset(0), "0 1 2", true),
            (limit(3).offset(9), "9", false),
            (limit(5).offset(5), "5 6 7 8 9", false),
        ] {
            let page = read(page);
            assert_eq!((names(&page).as_str(), page.more), (expected, more));
            assert_eq!(seen(), [page.len().to_string()]);
        }
        let first = read(limit(3));
        let after = read(limit(3).after(keyset(&first[2])));
        let third = ash::page(&after, PageRequest::Next).unwrap();
        assert_eq!(names(&third), "6 7 8");
        let previous = ash::page(&third, PageRequest::Prev).unwrap();
        assert_eq!((names(&previous).as_str(), previous.more), ("3 4 5", true));
        assert_eq!(seen(), ["3", "3", "3", "3"]);
    }

    #[test]
    fn see_everything_when_a_single_record_is_read() {
        users();
        seen();
        assert!(ash::read_one(query(), opts! { action: "hooked" }).is_err());
        assert_eq!(seen(), ["10"]);
    }
}

mod data_layer_queries {
    use super::*;
    use ash::actions::read::DataLayerRead;

    fn prepare(page: PageOpts) -> DataLayerRead {
        let query = by_name(SortOrder::Asc).for_read("hooked", (), ()).page(page);
        ash::data_layer_query(query, ()).unwrap()
    }
    fn run(read: &DataLayerRead) -> Page {
        read.run(read.query.clone()).unwrap().into_page().unwrap()
    }

    #[test]
    fn run_returns_pages() {
        users();
        seen();
        for (page, expected, more) in [
            (limit(3).offset(0), "0 1 2", true),
            (limit(5).offset(5), "5 6 7 8 9", false),
            (limit(3).offset(9), "9", false),
            (limit(100).offset(0), "0 1 2 3 4", true),
        ] {
            let read = prepare(page);
            assert_eq!(seen(), Vec::<String>::new());
            let page = run(&read);
            assert_eq!((names(&page).as_str(), page.more, page.count), (expected, more, None));
            assert!(page.limit.unwrap() <= 5);
            assert_eq!(seen(), [page.len().to_string()]);
        }
        let page = run(&prepare(limit(3)));
        assert_eq!((names(&page).as_str(), page.more), ("0 1 2", true));
        let page = run(&prepare(limit(3).after(keyset(&page[2]))));
        assert_eq!((page.type_, names(&page).as_str()), (PageType::Keyset, "3 4 5"));
        assert!(page.iter().all(|user| !keyset(user).is_empty()));
        assert_eq!(around(&page, PageRequest::Next), "6 7 8");
        seen();

        let read = prepare(limit(3).offset(0).count(true));
        assert_eq!(read.count().unwrap(), Some(10));
        let page = run(&read);
        assert_eq!(page.count, Some(10));
        assert_eq!(around(&page, PageRequest::Next), "3 4 5");
    }

    #[test]
    fn load_takes_pages_and_raw_records() {
        users();
        let query = by_name(SortOrder::Asc)
            .for_read("hooked", (), ())
            .page(limit(3).offset(0).count(true))
            .load(LoadStatement::from([("name_with_arg", map! { does_nothing: true })]))
            .load("posts");
        let read = ash::data_layer_query(query, ()).unwrap();
        let page = read.run(read.query.clone()).unwrap();
        assert!(page[0]["posts"].is_not_loaded());
        let raw = ash::data_layer::run_query(read.query.clone(), PagesUser::resource());
        let raw = raw.map_err(|error| error.error).unwrap();
        assert_eq!(raw.len(), 4);
        for results in [page, Results::List(raw)] {
            let page = read.load(results).unwrap().into_page().unwrap();
            assert_eq!((names(&page).as_str(), page.more), ("0 1 2", true));
            assert_eq!(page.count, Some(10));
            assert_eq!(page[0]["posts"], list![]);
            assert_eq!(page[1]["name_with_arg"], "1".into());
        }

        let read = prepare(limit(100).offset(0));
        let raw = ash::data_layer::run_query(read.query.clone(), PagesUser::resource());
        let raw = raw.map_err(|error| error.error).unwrap();
        assert_eq!(raw.len(), 6);
        let page = read.load(Results::List(raw)).unwrap().into_page().unwrap();
        assert_eq!((names(&page).as_str(), page.limit, page.more), ("0 1 2 3 4", Some(5), true));
    }

    #[test]
    fn without_pages() {
        let query = by_name(SortOrder::Asc).limit(2);
        let read = ash::data_layer_query(query, opts! { action: "optional_offset" }).unwrap();
        assert_eq!(read.run(read.query.clone()).unwrap().len(), 0);
        users();
        let records = read.run(read.query.clone()).unwrap();
        assert!(records.page().is_none());
        assert_eq!(names(&read.load(records).unwrap()), "0 1");
    }
}

/// Keysets must not reveal values of fields that are private, or hidden by field policies.
mod secrets {
    use super::*;
    use base64::Engine;

    resource! {
        pub PagesEmployee, domain: PagesDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true, allow_nil?: false
            attribute :salary, :integer, public?: true, allow_nil?: false
            attribute :rank, :integer, allow_nil?: false
        }
        calculations {
            calculate :salary_for_actor, :integer, expr(salary + ^actor(:bonus)), public?: true
        }
        actions {
            defaults [:destroy, create: [:name, :salary, :rank]]
            read :read { primary? true  pagination keyset?: true, required?: false }
        }
        policies { policy always() { authorize_if always() } }
        field_policies {
            field_policy [:salary, :salary_for_actor] { authorize_if expr(name == ^actor(:name)) }
            field_policy :* { authorize_if always() }
        }
    }

    fn employees() {
        for (name, salary, rank) in [("a", 50_000, 3), ("b", 123_456, 1), ("c", 99_999, 2)] {
            let input = map! { name: name, salary: salary, rank: rank };
            let opts = opts! { authorize: false };
            ash::create_input(PagesEmployee::resource(), input, opts).unwrap();
        }
    }
    fn read(query: Query, page: PageOpts) -> Page {
        let opts = opts! { actor: map! { name: "a", bonus: 7 }, authorize: true, page: page };
        ash::read(query, opts).unwrap().into_page().unwrap()
    }
    fn sorted(field: &str, order: SortOrder) -> Query {
        PagesEmployee::query().sort([(field, order)])
    }
    /// The names when pages of one record are read after each other.
    fn names_by_page(query: Query) -> String {
        let mut page = read(query.clone(), limit(1));
        let mut found = vec![names(&page)];
        while page.more {
            page = read(query.clone(), limit(1).after(keyset(&page[0])));
            found.push(names(&page));
        }
        found.join(" ")
    }
    fn decoded(record: &Record) -> String {
        let keyset = base64::engine::general_purpose::STANDARD.decode(keyset(record)).unwrap();
        String::from_utf8(keyset).unwrap()
    }

    #[test]
    fn hidden_values_are_not_in_keysets() {
        employees();
        let record = &read(sorted("name", SortOrder::Asc), limit(1)).results[0];
        assert_eq!(decoded(record), format!(r#"["a","{}"]"#, record["id"]));
        let reference = |record: &Record| format!(r#"{{"ref":["{}"]}}"#, record["id"]);
        for record in &read(sorted("salary", SortOrder::Desc), limit(3)).results {
            if record["name"] == "a".into() {
                assert_eq!(decoded(record), format!(r#"[50000,"{}"]"#, record["id"]));
            } else {
                assert!(record["salary"].is_forbidden_field());
                assert_eq!(decoded(record), reference(record));
            }
        }
        let expression = PagesEmployee::query().sort([(expr!(rank * -1), SortOrder::Asc)]);
        for query in [sorted("rank", SortOrder::Asc), expression] {
            for record in &read(query, limit(3)).results {
                assert_eq!(decoded(record), reference(record));
            }
        }
    }

    #[test]
    fn pages_follow_each_other() {
        employees();
        assert_eq!(names_by_page(sorted("salary", SortOrder::Desc)), "b c a");
        assert_eq!(names_by_page(sorted("salary", SortOrder::Asc)), "a c b");
        assert_eq!(names_by_page(sorted("rank", SortOrder::Asc)), "b c a");
        assert_eq!(names_by_page(sorted("salary_for_actor", SortOrder::Desc)), "b c a");
        let query = PagesEmployee::query().sort([(expr!(rank * -1), SortOrder::Asc)]);
        assert_eq!(names_by_page(query), "a c b");
    }

    #[test]
    fn references_to_deleted_records() {
        employees();
        let query = sorted("rank", SortOrder::Asc);
        let record = read(query.clone(), limit(1)).results.remove(0);
        ash::destroy(&record, opts! { authorize: false }).unwrap();
        let opts = opts! { authorize: false, page: limit(1).after(keyset(&record)) };
        assert_error(ash::read(query, opts), "Invalid value provided as a keyset");
    }
}
