//! Tests for reads: single records, filters, hooks, validations, streams and manual reads.

mod concurrency;
mod data_layer_queries;
mod hooks;
mod manual;
mod streams;
mod validations;

use crate::support::assert_error;
use ash::prelude::*;
use ash::sort::SortOrder;

resource! {
    pub ReadAuthor, domain: ReadBlog, data_layer: Ets, name: "Read.Author";
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
    relationships {
        has_many :posts, ReadPost { destination_attribute :author_id }
    }
}

resource! {
    pub ReadPost, domain: ReadBlog, data_layer: Ets, name: "Read.Post";
    ets { private? true }
    identities { identity :backup_id, [:uuid], pre_check_with: ReadBlog }
    attributes {
        uuid_primary_key :id
        attribute :uuid, :uuid, public?: true, default: ash::uuid::generate
        attribute :title, :string, public?: true
        attribute :contents, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        read :titled {
            argument :title, :string, allow_nil?: false
            filter expr(title == ^arg(:title))
        }
        read :one { get? true }
        read :not_paginatable
        read :with_author { prepare build(load: [:author]) }
        read :with_author_before_action {
            prepare |query, _| query.before_action(|query| query.load("author"))
        }
        read :with_unknown_inputs { skip_unknown_inputs :* }
        read :marked {
            prepare after_action(|_, posts: Vec<Record>, _| {
                let mark = |post: Record| post.with_metadata(map! { "marked?": true });
                Ok(posts.into_iter().map(mark).collect::<Vec<_>>())
            })
        }
        read :by_id { get_by :id }
        read :fred_by_id { get_by :id  filter expr(title == "fred") }
        read :by_id_and_uuid { get_by [:id, :uuid] }
    }
    calculations {
        calculate :first_word, :string, expr(at(string_split(title, " ", trim?: true), 0))
        calculate :second_word, :string, expr(at(string_split(title, " ", trim?: true), 1))
        calculate :is_awake?, :boolean, expr(^context(:awake?))
    }
    relationships {
        belongs_to :author, ReadAuthor, public?: true, attribute_public?: true
        belongs_to :editor, ReadAuthor, public?: true, attribute_public?: true
    }
}

domain! {
    pub ReadBlog, name: "Read.Blog";
    resources {
        resource ReadAuthor
        resource ReadPost
    }
}

fn post(title: &str, contents: &str) -> Record {
    ash::create_input(ReadPost::resource(), map! { title: title, contents: contents }, ()).unwrap()
}
fn titles(records: &[Record]) -> Vec<String> {
    records.iter().map(|r| r["title"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn get_finds_by_primary_key_and_identity() {
    let post = post("test", "yeet");
    let id = post["id"].clone();
    let found = ash::get(ReadPost::resource(), id.clone(), ()).unwrap();
    assert_eq!(found["title"], Value::str("test"));
    let by_map = ash::get(ReadPost::resource(), map! { id: id.clone() }, ()).unwrap();
    assert_eq!(by_map, found);
    let by_identity =
        ash::get(ReadPost::resource(), map! { uuid: post["uuid"].clone() }, ()).unwrap();
    assert_eq!(by_identity, found);

    let missing = ash::uuid::generate();
    let error = ash::get(ReadPost::resource(), missing.clone(), ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::NotFound), "{error}");
    assert!(ash::get_optional(ReadPost::resource(), missing, ()).unwrap().is_none());
    let error = ash::get(ReadPost::resource(), "not good", ());
    assert_error(error, "invalid primary key \"not good\"");
}

#[test]
fn read_filters_sorts_and_limits() {
    assert_eq!(ash::read(ReadPost::query(), ()).unwrap().len(), 0);
    for title in ["b", "a", "c"] {
        post(title, "x");
    }
    let all = ash::read(ReadPost::query().sort("title"), ()).unwrap();
    assert_eq!(titles(&all), ["a", "b", "c"]);
    let limited =
        ash::read(ReadPost::query().sort([("title", SortOrder::Desc)]).limit(2).offset(1), ())
            .unwrap();
    assert_eq!(titles(&limited), ["b", "a"]);
    let filtered =
        ash::read(ReadPost::query().filter(expr!(title in ["a", "c"])).sort("title"), ());
    assert_eq!(titles(&filtered.unwrap()), ["a", "c"]);
    let nothing = ReadPost::query().filter(expr!(contents == "y"));
    assert_eq!(ash::read(nothing, ()).unwrap().len(), 0);

    post("b", "0");
    let sort = [("title", SortOrder::Desc), ("contents", SortOrder::Asc)];
    let sorted = ash::read(ReadPost::query().sort(sort), ()).unwrap();
    let contents: Value = sorted.iter().map(|post| post.value("contents")).collect();
    assert_eq!((titles(&sorted).concat().as_str(), contents), ("cbba", list!["x", "0", "x", "x"]));
}

#[test]
fn after_action_hooks_change_the_records() {
    post("a", "x");
    post("b", "x");
    let posts = ash::read(ReadPost::query(), opts! { action: "marked" }).unwrap();
    assert_eq!(posts.len(), 2);
    assert!(posts.iter().all(|post| post.get_metadata("marked?") == Some(&true.into())));
}

#[test]
fn read_one_and_first() {
    assert!(ash::read_one(ReadPost::query(), ()).unwrap().is_none());
    let error = ash::read_one(ReadPost::query(), opts! { not_found_error: true }).unwrap_err();
    assert!(error.has_kind(ErrorKind::NotFound), "{error}");
    post("a", "x");
    assert_eq!(ash::read_one(ReadPost::query(), ()).unwrap().unwrap()["title"], Value::str("a"));
    post("b", "x");
    let error = ash::read_one(ReadPost::query(), ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::MultipleResults), "{error}");
    assert!(ash::read_one(ReadPost::query().limit(1), ()).unwrap().is_some());
    let first = ash::read_first(ReadPost::query().sort("title"), ()).unwrap().unwrap();
    assert_eq!(first["title"], Value::str("a"));
}

#[test]
fn action_arguments_and_get_actions() {
    post("a", "x");
    post("b", "x");
    let found =
        ash::read(ReadPost::query().for_read("titled", map! { title: "b" }, ()), ()).unwrap();
    assert_eq!(titles(&found), ["b"]);
    let missing = ash::read(ReadPost::query().for_read("titled", map! {}, ()), ());
    assert_error(missing, "argument title is required");
    let error = ash::read(ReadPost::query(), opts! { action: "one" }).unwrap_err();
    assert!(error.has_kind(ErrorKind::MultipleResults), "{error}");
}

#[test]
fn reload_reads_again() {
    let post = post("a", "x");
    ash::update_input(&post, map! { title: "b" }, ()).unwrap();
    assert_eq!(post["title"], Value::str("a"));
    assert_eq!(ash::reload(&post, ()).unwrap()["title"], Value::str("b"));
}

#[test]
fn loads_relationships() {
    let author = ash::create_input(ReadAuthor::resource(), map! { name: "bruh" }, ()).unwrap();
    for title in ["a", "b"] {
        let input = map! { title: title, author_id: author["id"].clone() };
        ash::create_input(ReadPost::resource(), input, ()).unwrap();
    }
    post("c", "x");
    let posts =
        ash::read(ReadPost::query().sort("title").load(["author"]), ()).unwrap().into_records();
    let names: Vec<Value> = posts
        .iter()
        .map(|p| p.related("author").map_or(Value::Nil, |a| a["name"].clone()))
        .collect();
    assert_eq!(names, [Value::str("bruh"), Value::str("bruh"), Value::Nil]);

    let author = ash::load(author, [("posts", ["author"])], ()).unwrap();
    let mut posts = author.related_list("posts");
    posts.sort_by_key(|p| p["title"].clone());
    assert_eq!(titles(&posts), ["a", "b"]);
    assert_eq!(posts[0].related("author").unwrap()["name"], Value::str("bruh"));
}

#[test]
fn get_uses_actions() {
    let author = ash::create_input(ReadAuthor::resource(), map! { name: "bruh" }, ()).unwrap();
    let input = map! { title: "a", author_id: author["id"].clone() };
    let post = ash::create_input(ReadPost::resource(), input, ()).unwrap();
    let get = |action: &str| {
        let opts = opts! { action: action };
        ash::get(ReadPost::resource(), post["id"].clone(), opts).unwrap()
    };
    assert_eq!(get("with_author")["author"].field("name"), "bruh".into());
    assert!(get("read")["author"].is_not_loaded());
    // It is too late to load anything then.
    assert!(get("with_author_before_action")["author"].is_not_loaded());
}

#[test]
fn get_by_actions() {
    let posts = ["a", "fred"].map(|title| post(title, "x"));
    let read = |action: &str, args: Map| {
        ash::read_one(ReadPost::query().for_read(action, args, ()), ()).unwrap()
    };
    let by_id = |post: &Record| map! { id: post["id"].clone() };
    assert_eq!(read("by_id", by_id(&posts[0])).unwrap()["title"], "a".into());
    assert_eq!(read("fred_by_id", by_id(&posts[0])), None);
    assert_eq!(read("fred_by_id", by_id(&posts[1])).unwrap()["title"], "fred".into());
    assert_eq!(read("by_id", map! { id: ash::uuid::generate() }), None);
    let both = |uuid: Value| map! { id: posts[0]["id"].clone(), uuid: uuid };
    assert!(read("by_id_and_uuid", both(posts[0]["uuid"].clone())).is_some());
    assert!(read("by_id_and_uuid", both(posts[1]["uuid"].clone())).is_none());
}

#[test]
fn unknown_inputs() {
    let read = |opts: Opts| {
        let args = map! { unknown: "input" };
        ash::read(ReadPost::query().for_read("with_unknown_inputs", args, opts), ())
    };
    assert_eq!(read(opts! {}).unwrap().len(), 0);
    assert_eq!(read(opts! { skip_unknown_inputs: ["unknown"] }).unwrap().len(), 0);
    let none: [&str; 0] = [];
    let error = read(opts! { skip_unknown_inputs: none }).unwrap_err();
    assert!(error.has_kind(ErrorKind::NoSuchInput), "{error}");
}

#[test]
fn unsupported_options() {
    let page = ash::page::PageOpts::new().limit(10);
    let error = ash::read(ReadPost::query(), opts! { action: "not_paginatable", page: page });
    assert!(error.unwrap_err().has_kind(ErrorKind::ActionRequiresPagination));
    for result in [
        ash::read_one(ReadPost::query(), opts! { lock: "for_update" }),
        ash::read_first(ReadPost::query(), opts! { lock: "for_update" }),
    ] {
        assert!(result.unwrap_err().has_kind(ErrorKind::LockNotSupported));
    }
}

#[test]
fn selections() {
    post("a", "x");
    let first = |query: Query| ash::read_one(query, ()).unwrap().unwrap();
    let deselected = first(ReadPost::query().deselect(&["title"]));
    assert!(deselected["title"].is_not_loaded());
    assert_eq!(deselected["contents"], "x".into());
    let selected = first(ReadPost::query().select(&["title"]));
    assert_eq!(selected["title"], "a".into());
    assert!(selected["contents"].is_not_loaded() && !selected["id"].is_nil());
}

#[test]
fn related_values_in_filters() {
    let authors = ["a", "b"]
        .map(|name| ash::create_input(ReadAuthor::resource(), map! { name: name }, ()).unwrap());
    let ids = [&authors[0], &authors[1]].map(|author| author["id"].clone());
    let input = map! { title: "a", author_id: ids[0].clone(), editor_id: ids[1].clone() };
    ash::create_input(ReadPost::resource(), input, ()).unwrap();
    let count =
        |filter: ash::Keyword| ash::read(ReadPost::query().filter(filter), ()).unwrap().len();
    assert_eq!(count(kw! { author: ids[0].clone() }), 1);
    assert_eq!(count(kw! { author: ids[1].clone() }), 0);
    assert_eq!(count(kw! { author: ids[0].clone(), editor: ids[1].clone() }), 1);
    assert_eq!(count(kw! { author: ids[0].clone(), editor: ids[0].clone() }), 0);
}

#[test]
fn sorts_on_expressions() {
    for (title, contents) in [("b", "a"), ("a", "z"), ("b", "0")] {
        post(title, contents);
    }
    let query = ReadPost::query().sort([(expr!(title <> contents), SortOrder::Asc)]);
    let posts = ash::read(query, ()).unwrap();
    let contents: Value = posts.iter().map(|post| post.value("contents")).collect();
    assert_eq!(contents, list!["z", "0", "a"]);
}

#[test]
fn distinct_records() {
    for title in ["fred armisen", "fred armisen", "fred weasley"] {
        post(title, "x");
    }
    let read = |query: Query| titles(&ash::read(query, ()).unwrap());
    assert_eq!(read(ReadPost::query().distinct("title")).len(), 2);
    let by_word = ReadPost::query().distinct("first_word");
    assert_eq!(read(by_word.clone()).len(), 1);
    for (order, title) in [(SortOrder::Asc, "fred armisen"), (SortOrder::Desc, "fred weasley")] {
        let query = by_word.clone().distinct_sort([("second_word", order)]);
        assert_eq!(read(query), [title]);
    }
}

#[test]
fn actions_that_do_not_exist() {
    let opts = || opts! { action: "missing" };
    let id = ash::uuid::generate();
    assert_error(ash::get(ReadPost::resource(), id, opts()), "No such action");
    assert_error(ash::read(ReadPost::query(), opts()), "No such action");
    assert_error(ash::read(ReadPost::query(), opts! { action: "create" }), "create");
}

#[test]
fn calculating_with_a_context() {
    let post = post("a", "x");
    let calculate = |opts: Opts| {
        ash::calculate(ReadPost::resource(), "is_awake?", opts.record(post.clone())).unwrap()
    };
    assert_eq!(calculate(opts! {}), Value::Nil);
    let shared = map! { shared: map! { "awake?": true }, "awake?": true };
    assert_eq!(calculate(opts! { context: shared }), true.into());
}

#[test]
fn the_query_that_ran() {
    post("a", "x");
    let (posts, query) = ash::read_returning_query(ReadPost::query().limit(1), ()).unwrap();
    assert_eq!((posts.len(), query.limit), (1, Some(1)));
    assert_eq!(query.action.unwrap().name, "read");
}
