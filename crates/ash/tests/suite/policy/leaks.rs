//! Records that the actor may not read must not have an influence on what the actor gets.

use super::*;
use ash::data_layer::ets::Ets;
use ash::filter::FilterInput;
use ash::load::LoadStatement;
use ash::page::{Page, PageOpts};
use ash::policy::*;
use ash::query::{AggregateOpts, Combination};
use ash::resource::{AggregateKind, BulkStrategy};

domain! { pub Domain; resources { resource Folder  resource Doc  resource Label  resource Labeling } }

/// Only the owner can read the records.
macro_rules! owned {
    ($name:ident { $($rest:tt)* }) => {
        resource! {
            pub $name, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
            ets { private? true  transaction_group :policy_leaks }
            attributes {
                uuid_primary_key :id
                attribute :text, :string, public?: true
                attribute :owner, :string, public?: true
                attribute :position, :integer, public?: true, default: 0
            }
            policies {
                policy action_type([:read, :update, :destroy]) {
                    authorize_if expr(owner == ^actor(:id))
                }
                policy action_type(:create) { authorize_if always() }
            }
            $($rest)*
        }
    };
}
owned!(Folder {
    relationships {
        belongs_to :parent, Folder, public?: true
        has_many :folders, Folder, public?: true, destination_attribute: :parent_id
        has_many :docs, Doc, public?: true, sort: [position: :asc]
        has_one :first_doc, Doc, public?: true, sort: [position: :asc]
        has_many :two_docs, Doc, public?: true, sort: [position: :asc], limit: 2
        has_many :labels, Label, through: [:docs, :labels], public?: true
    }
    aggregates {
        count :doc_count, :docs, public?: true
        count :label_count, [:docs, :labels], public?: true
        list :texts, :docs, :text, public?: true
        first :first_text, :docs, :text, public?: true, sort: [position: :asc]
        max :max_position, :docs, :position, public?: true
        exists :has_docs, :docs, public?: true
    }
    calculations {
        calculate :text_of_parent, :string, expr(parent.text), public?: true
        calculate :counted, :integer, expr(doc_count), public?: true
    }
    actions {
        defaults [:destroy, create: :*, update: :*]
        read :read {
            primary? true
            pagination keyset?: true, offset?: true, required?: false, countable: true
        }
        create :with_docs {
            accept [:text, :owner]
            argument :docs, {:array, :map}
            change manage_relationship(:docs, type: :append_and_remove, on_no_match: :create)
        }
    }
});
owned!(Doc {
    relationships {
        belongs_to :folder, Folder, public?: true
        many_to_many :labels, Label {
            public? true
            through Labeling
            source_attribute_on_join_resource :doc_id
            destination_attribute_on_join_resource :label_id
        }
    }
    actions {
        defaults [:destroy, create: :*, update: :*]
        read :read { primary? true  pagination keyset?: true, required?: false, countable: true }
    }
});
owned!(Label { actions { defaults [:read, create: :*] } });
resource! {
    pub Labeling, domain: Domain, data_layer: Ets;
    ets { private? true  transaction_group :policy_leaks }
    relationships {
        belongs_to :doc, Doc, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :label, Label, primary_key?: true, allow_nil?: false, public?: true
    }
    actions { defaults [:read, :destroy, create: :*] }
}

/// Everything that is owned by the actor, and with `hidden`, records of someone else everywhere in
/// between, which come first.
struct Data {
    folder: Record,
    hidden_doc: Option<Record>,
}
impl Data {
    fn new(hidden: bool) -> Self {
        let owners = |hidden: bool| if hidden { "other" } else { "me" };
        let folder = |text: &str, owner: &str, parent: Value| {
            seed(Folder, map! { text: text, owner: owner, parent_id: parent })
        };
        // A folder in a folder of someone else is there in any case, since its parent is hidden.
        let parent = folder("HIDDEN parent", "other", Value::Nil);
        let folder = folder("mine", "me", parent.value("id"));
        let mut hidden_doc = None;
        for (index, is_hidden) in [true, false, true, false, false].into_iter().enumerate() {
            if is_hidden && !hidden {
                continue;
            }
            let text = format!("{}doc {index}", if is_hidden { "HIDDEN " } else { "" });
            let input = map! {
                text: text, owner: owners(is_hidden), position: index, folder_id: folder.value("id")
            };
            let doc = seed(Doc, input);
            for label_hidden in [true, false] {
                if label_hidden && !hidden {
                    continue;
                }
                let text = format!("{}label", if label_hidden { "HIDDEN " } else { "" });
                let label = seed(Label, map! { text: text, owner: owners(label_hidden) });
                seed(Labeling, map! { doc_id: doc.value("id"), label_id: label.value("id") });
            }
            if is_hidden {
                hidden_doc = Some(doc);
            }
        }
        Data { folder, hidden_doc }
    }
}
fn me() -> Opts {
    opts! { actor: map! { id: "me" } }
}

/// The texts and numbers in a value, without anything that is random.
fn describe(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Record(record) => describe_record(record, out),
        Value::List(items) => items.iter().for_each(|item| describe(item, out)),
        Value::Map(map) => map.values().for_each(|value| describe(value, out)),
        Value::Opaque(page) => {
            let page = page.downcast_ref::<Page>().unwrap();
            out.push(format!("page {:?} {}", page.count, page.more));
            page.results.iter().for_each(|record| describe_record(record, out));
        }
        Value::Str(text) if text.len() == 36 => {}
        Value::NotLoaded(_) => {}
        value => out.push(format!("{value:?}")),
    }
}
fn describe_record(record: &Record, out: &mut Vec<String>) {
    for (name, value) in &record.fields {
        out.push(format!("{name}:"));
        describe(value, out);
    }
    record.calculations.values().chain(record.aggregates.values()).for_each(|v| describe(v, out));
}
fn described(records: impl IntoIterator<Item = Record>) -> String {
    let mut out = vec![];
    records.into_iter().for_each(|record| describe_record(&record, &mut out));
    out.join(" ")
}

/// Runs something with and without hidden records, which must not make a difference.
#[track_caller]
fn assert_same(what: &str, run: impl Fn(&Data) -> String + Sync) {
    // Each run gets a thread, and so tables, of its own.
    let run = |hidden: bool| {
        std::thread::scope(|scope| {
            scope.spawn(|| run(&Data::new(hidden))).join().unwrap_or_else(|_| panic!("{what}"))
        })
    };
    let (with, without) = (run(true), run(false));
    assert!(!with.contains("HIDDEN"), "{what}: {with}");
    assert_eq!(with, without, "{what}");
}

fn queries() -> Vec<(&'static str, Query)> {
    let folders = || Query::from(Folder);
    let docs = || Query::from(Doc);
    let with_docs = |query: Query| folders().load(("docs", query));
    let page = || PageOpts::new().limit(2).count(true);
    let input = |filter: FilterInput| folders().filter_input(filter).load("docs");
    let aggregate = |kind: AggregateKind, path: &[&str], field: Option<&str>| {
        let field = field.map(|name| ash::expr::RefField::Name(name.into()));
        folders().aggregate("n", kind, path, AggregateOpts { field, ..Default::default() })
    };
    let text = |text: &str| map! { text: map! { contains: text } };
    vec![
        ("read", docs().sort("position")),
        ("limit", docs().sort("position").limit(2)),
        ("offset", docs().sort("position").offset(1)),
        ("page", docs().sort("position").page(page())),
        ("distinct", docs().distinct("folder_id").distinct_sort("position")),
        ("distinct texts", docs().distinct("text").sort("position")),
        (
            "combination",
            docs().sort("position").combination_of(vec![
                Combination::base().filter(expr!(position < 3)),
                Combination::union().filter(expr!(position >= 3)),
            ]),
        ),
        ("related", folders().load(["parent", "docs", "labels", "first_doc", "folders"])),
        ("related with a limit", folders().load("two_docs")),
        ("sorted", with_docs(docs().sort("position"))),
        ("limited", with_docs(docs().sort("position").limit(2))),
        ("paged", with_docs(docs().sort("position").page(page()))),
        ("deep", folders().load(("docs", docs().sort("position").load(["labels", "folder"])))),
        ("limited labels", with_docs(docs().load(("labels", Query::from(Label).limit(1))))),
        ("aggregates", folders().load(["doc_count", "label_count", "texts", "first_text"])),
        ("more aggregates", folders().load(["max_position", "has_docs", "counted"])),
        ("count", aggregate(AggregateKind::Count, &["docs"], None)),
        ("sum", aggregate(AggregateKind::Sum, &["docs"], Some("position"))),
        ("list", aggregate(AggregateKind::List, &["docs", "labels"], Some("text"))),
        ("list of folders", aggregate(AggregateKind::List, &["parent"], Some("text"))),
        ("filter on docs", input(map! { docs: text("HIDDEN") }.into())),
        ("filter on labels", input(map! { labels: text("HIDDEN") }.into())),
        ("filter on the parent", input(map! { parent: text("HIDDEN") }.into())),
        ("filter on docs of the parent", input(map! { parent: map! { docs: text("d") } }.into())),
        ("filter on counts", input(map! { doc_count: 3 }.into())),
        ("filter on a calculation", input(map! { counted: 3 }.into())),
        ("filter on a list", input(map! { texts: map! { is_nil: false } }.into())),
        ("exists", input(expr!(exists(docs, contains(text, "HIDDEN"))).into())),
        ("exists on a path", input(expr!(exists(docs.labels, contains(text, "HIDDEN"))).into())),
        ("exists on the way", input(expr!(docs.exists(labels, contains(text, "H"))).into())),
        ("unrelated exists", input(expr!(exists(Doc, contains(text, "HIDDEN"))).into())),
        ("inline count", input(expr!(count(docs) == 3).into())),
        ("inline list", input(expr!(max(docs, field: :position) == 4).into())),
        ("inline count on a path", input(expr!(count(docs.labels) == 3).into())),
        ("inline count of other records", input(expr!(count(Doc) == 3).into())),
        ("count in a filter", folders().filter(expr!(doc_count == 3)).load("docs")),
        ("a sort by the parent", folders().sort_input("parent.text")),
        ("a sort of docs by labels", docs().sort_input("folder.parent.text,position")),
        ("a sort by a count", folders().sort_input("doc_count,first_text,counted")),
    ]
}

#[test]
fn of_reads() {
    for index in 0..queries().len() {
        let (name, _) = queries()[index];
        assert_same(name, |_| {
            let query = || queries().remove(index).1;
            let read = match ash::read(query(), me()) {
                Ok(ash::page::Results::List(records)) => described(records),
                Ok(ash::page::Results::Page(page)) => {
                    format!("{:?} {} {}", page.count, page.more, described(page.results.clone()))
                }
                Err(error) => error.to_string(),
            };
            let count = ash::count(query(), me()).unwrap();
            let stream = ash::stream(query().sort("id"), me().batch_size(1)).unwrap();
            let mut streamed: Vec<String> = stream.map(|r| described([r.unwrap()])).collect();
            streamed.sort();
            format!("{read}\n{count}\n{}", streamed.join(";"))
        });
    }
}

/// Every record on the way to a value has to be readable, also in an `exists` over an unrelated
/// resource.
#[test]
fn of_paths() {
    let folder = seed(Folder, map! { text: "mine", owner: "me" });
    let hidden = map! { text: "HIDDEN", owner: "other" };
    let doc = seed(Doc, hidden.clone().with("folder_id", folder.value("id")));
    let label = seed(Label, map! { text: "label", owner: "me" });
    seed(Labeling, map! { doc_id: doc.value("id"), label_id: label.value("id") });
    let parent = seed(Folder, hidden);
    ash::update(
        Changeset::for_update(folder, "update", map! { parent_id: parent.value("id") }, ()),
        opts! { authorize: false },
    )
    .unwrap();

    let found = |resource: Resource, input: Expr| {
        let trusted =
            ash::read(Query::from(resource).filter(input.clone()), opts! { authorize: false });
        assert!(!trusted.unwrap().into_records().is_empty(), "{input:?} matches nothing");
        ash::read(Query::from(resource).filter_input(input), me()).unwrap().into_records().len()
    };
    let label = Label::resource();
    assert_eq!(found(label, expr!(exists(Labeling, label.text == "label"))), 1);
    assert_eq!(found(label, expr!(exists(Labeling, doc.folder.text == "mine"))), 0);
    assert_eq!(found(label, expr!(exists(Labeling, exists(doc.folder, text == "mine")))), 0);
    assert_eq!(found(label, expr!(exists(Labeling, count(doc.folder) == 1))), 0);
    let folder = Folder::resource();
    assert_eq!(found(folder, expr!(exists(Label, parent(text) == "mine"))), 1);
    assert_eq!(found(folder, expr!(exists(Label, parent(parent.text) == "HIDDEN"))), 0);
}

#[test]
fn of_loads() {
    let loads: Vec<LoadStatement> = vec![
        ["parent", "docs", "labels", "first_doc", "two_docs"].into(),
        ["doc_count", "label_count", "texts", "first_text", "max_position", "has_docs"].into(),
        ("docs", ["labels", "folder"]).into(),
        ("docs", Query::from(Doc).limit(1).sort("position")).into(),
        ("docs", Query::from(Doc).page(PageOpts::new().limit(1).count(true))).into(),
        ("folders", ["docs"]).into(),
        "counted".into(),
    ];
    for load in loads {
        for reuse in [false, true] {
            assert_same(&format!("{load:?}"), |data| {
                let opts = me().reuse_values(reuse);
                described([ash::load(data.folder.clone(), load.clone(), opts).unwrap()])
            });
        }
    }
}

#[test]
fn of_aggregates_and_lookups() {
    assert_same("list", |_| {
        format!("{:?}", ash::list(Query::from(Doc).sort("position"), "text", me()))
    });
    assert_same("first", |_| {
        format!("{:?}", ash::first(Query::from(Doc).sort("position"), "text", me()))
    });
    assert_same("max", |_| format!("{:?}", ash::max(Doc, "position", me())));
    assert_same("max of a count", |_| format!("{:?}", ash::max(Folder, "doc_count", me())));
    assert_same("exists", |_| {
        let query = Query::from(Doc).filter(expr!(contains(text, "HIDDEN")));
        format!("{:?}", ash::exists(query, me()))
    });
    // A record that is hidden looks like one that does not exist.
    assert_same("get", |data| {
        let id = data
            .hidden_doc
            .as_ref()
            .map_or_else(|| ash::uuid::generate().into(), |d| d.value("id"));
        let error = ash::get(Doc, id.clone(), me()).unwrap_err();
        assert!(ash::get_optional(Doc, id.clone(), me()).unwrap().is_none());
        error.to_string().replace(id.as_str().unwrap(), "ID")
    });
}

#[test]
fn of_writes() {
    let counts = |result: ash::BulkResult| {
        let count = result.records.as_ref().map(Vec::len);
        format!("{:?} {count:?} {:?}", result.status, result.errors)
    };
    for strategy in [BulkStrategy::Atomic, BulkStrategy::AtomicBatches, BulkStrategy::Stream] {
        let opts = || me().strategy(&[strategy]).return_records(true).return_errors(true);
        assert_same("bulk update", |_| {
            counts(ash::bulk_update(Query::from(Doc), "update", map! { text: "new" }, opts()))
        });
        assert_same("bulk destroy", |_| {
            counts(ash::bulk_destroy(Query::from(Doc), "destroy", map! {}, opts()))
        });
        assert_same("bulk update by input", |_| {
            let hidden = expr!(folder.parent.text == "HIDDEN parent");
            let query = Query::from(Doc).filter_input(hidden);
            counts(ash::bulk_update(query, "update", map! { text: "new" }, opts()))
        });
    }
    // Records of others can not be taken over by relating them.
    assert_same("manage a relationship", |data| {
        let id = data.hidden_doc.as_ref().map(|doc| doc.value("id"));
        let id = id.unwrap_or_else(|| ash::uuid::generate().into());
        let input = map! { text: "new", owner: "me", docs: list![map! { id: id.clone() }] };
        match ash::create_input(Folder, input, me().action("with_docs").load("docs")) {
            Ok(folder) => described([folder]),
            Err(error) => error.to_string().replace(id.as_str().unwrap(), "ID"),
        }
    });
}
