//! What creates, updates and destroys return: relationships that are loaded on the result, whole or
//! in pages, and the context that they are loaded with.

use crate::support::{id, see};
use ash::changeset::{ManageOpts, ManageType};
use ash::page::{Page, PageOpts, PageType};
use ash::prelude::*;
use ash::resource::BulkStrategy;

domain! {
    pub TestDomain, name: "WriteResultsTest.Domain", validate_config_inclusion?: false;
    resources { allow_unregistered? true }
}
resource! {
    pub Author, name: "WriteResultsTest.Author", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
    relationships { has_many :posts, Post, public?: true }
}
resource! {
    pub PostLink, name: "WriteResultsTest.PostLink", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    relationships {
        belongs_to :source_post, Post, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :destination_post, Post, primary_key?: true, allow_nil?: false, public?: true
    }
}
resource! {
    pub Post, name: "WriteResultsTest.Post", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        update :update_not_atomic { require_atomic? false  change |changeset, _context| changeset }
    }
    identities { identity :unique_title, [:title], pre_check_with: TestDomain }
    preparations {
        prepare |query, _context| {
            if query.private.extra.get_name("marked?").is_some_and(Value::is_truthy) {
                see("marked");
            }
            query
        }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
    calculations {
        calculate :reload_context, :term, |records, context| {
            Ok(vec![Value::from(context.source_context.clone()); records.len()])
        }
    }
    relationships {
        belongs_to :author, Author, public?: true
        many_to_many :related_posts, Post {
            through PostLink
            source_attribute_on_join_resource :source_post_id
            destination_attribute_on_join_resource :destination_post_id
            public? true
        }
    }
}

resource! {
    pub TagLink, name: "WriteResultsTest.TagLink", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org_id }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes { attribute :org_id, :string, primary_key?: true, allow_nil?: false }
    relationships {
        belongs_to :source_tag, Tag, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :destination_tag, Tag, primary_key?: true, allow_nil?: false, public?: true
    }
}
resource! {
    pub Tag, name: "WriteResultsTest.Tag", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org_id }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :create_with_related_tags {
            argument :related_tags, {:array, :string} {
                allow_nil? false
                constraints [min_length: 1, items: [min_length: 1]]
            }
            change manage_relationship(:related_tags,
                on_lookup: :relate, on_no_match: :create, value_is_key: :name, use_identities: [:name])
        }
        update :add_related_tags {
            require_atomic? false
            argument :related_tags, {:array, :string} {
                allow_nil? false
                constraints [min_length: 1, items: [min_length: 1]]
            }
            change manage_relationship(:related_tags,
                on_lookup: :relate, on_no_match: :create, value_is_key: :name, use_identities: [:name])
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :org_id, :string, allow_nil?: false
        attribute :name, :string, allow_nil?: false, public?: true
        timestamps()
    }
    relationships {
        many_to_many :related_tags, Tag {
            through TagLink
            source_attribute_on_join_resource :source_tag_id
            destination_attribute_on_join_resource :destination_tag_id
            public? true
        }
    }
    identities { identity :name, [:name], pre_check_with: TestDomain }
}

fn append_and_remove() -> ManageOpts {
    ManageOpts::of_type(ManageType::AppendAndRemove)
}
fn post(title: &str) -> Record {
    ash::create_input(Post, map! { title: title }, ()).unwrap()
}
fn names(records: &[Record], field: &str) -> Vec<String> {
    records.iter().map(|record| record[field].to_string()).collect()
}
fn page_of(record: &Record, relationship: &str) -> Page {
    let Value::Opaque(page) = &record[relationship] else {
        panic!("{relationship} is not a page: {:?}", record[relationship])
    };
    page.downcast_ref::<Page>().unwrap().clone()
}
/// The first page has one of two records, and the second one, which starts after a keyset, the other.
fn assert_pages(first: &Page, second: &Page, field: &str, expected: [&str; 2]) {
    assert_eq!(
        (first.type_, names(&first.results, field)),
        (PageType::Offset, vec![expected[0].into()])
    );
    assert_eq!((first.limit, first.count, first.more), (Some(1), Some(2), true));
    assert_eq!(
        (second.type_, names(&second.results, field)),
        (PageType::Keyset, vec![expected[1].into()])
    );
    assert_eq!((second.limit, second.count, second.more), (Some(1), Some(2), false));
    assert_eq!((&second.before, &second.after), (&None, &Some(keyset(first))));
}
fn keyset(page: &Page) -> String {
    page.results[0].get_metadata("keyset").unwrap().to_string()
}

/// How the action is run, and where the load statement is given.
#[derive(Clone, Copy, Debug)]
struct Run {
    type_: &'static str,
    on_changeset: bool,
}
const RUNS: [Run; 6] = [
    Run { type_: "create", on_changeset: true },
    Run { type_: "create", on_changeset: false },
    Run { type_: "update", on_changeset: true },
    Run { type_: "update", on_changeset: false },
    Run { type_: "destroy", on_changeset: true },
    Run { type_: "destroy", on_changeset: false },
];
impl Run {
    /// Runs the action for a record that has two related posts, and loads them.
    fn related(self, resource: Resource, relationship: &str, page: Option<PageOpts>) -> Record {
        let related = list![post_named("Related 2"), post_named("Related 1")];
        let mut query = Query::new(Post).sort("title").select(&["title"]);
        query.page = page;
        let load = (relationship, query);
        let related = Changeset::new(resource).manage_relationship(
            relationship,
            related,
            append_and_remove(),
        );
        let on_changeset = self.on_changeset;
        let with_load = |changeset: Changeset| {
            if on_changeset { changeset.load(load.clone()) } else { changeset }
        };
        let opts = || if on_changeset { Opts::new() } else { Opts::new().load(load.clone()) };
        let title = map! { title: format!("{self:?} {:?}", ash::uuid::generate()) };
        let changeset = Changeset::for_create(related, "create", title, ());
        if self.type_ == "create" {
            return ash::create(with_load(changeset), opts()).unwrap();
        }
        let record = ash::create(changeset, ()).unwrap();
        if self.type_ == "update" {
            let title = map! { title: "Updated" };
            let changeset = Changeset::for_update(&record, "update", title, ());
            let updated = ash::update(with_load(changeset), opts()).unwrap();
            assert_eq!(updated["title"], Value::from("Updated"));
            // Leaves no title that the next one could conflict with.
            ash::destroy(&updated, ()).unwrap();
            return updated;
        }
        let changeset = Changeset::for_destroy(&record, "destroy", (), ());
        ash::destroy(with_load(changeset), opts().return_destroyed(true)).unwrap().unwrap()
    }
}
fn post_named(title: &str) -> Record {
    let query = Query::new(Post).filter(expr!(title == ^title));
    ash::read_one(query, ()).unwrap().unwrap_or_else(|| post(title))
}

#[test]
fn relationships_can_be_loaded() {
    for run in RUNS {
        for (resource, name) in [(Author::resource(), "posts"), (Post::resource(), "related_posts")]
        {
            let record = run.related(resource, name, None);
            let related = record.related_list(name);
            assert_eq!(names(&related, "title"), ["Related 1", "Related 2"], "{run:?} {name}");
        }
    }
}

#[test]
fn relationships_can_be_loaded_in_pages() {
    let page = || PageOpts::new().limit(1).count(true);
    for run in RUNS {
        for (resource, name) in [(Author::resource(), "posts"), (Post::resource(), "related_posts")]
        {
            let first = page_of(&run.related(resource, name, Some(page())), name);
            let after = page().after(keyset(&first));
            let second = page_of(&run.related(resource, name, Some(after)), name);
            assert_pages(&first, &second, "title", ["Related 1", "Related 2"]);
        }
    }
}

#[test]
fn a_page_that_is_loaded_already_is_replaced() {
    let author = Changeset::new(Author).manage_relationship(
        "posts",
        list![post("Post 2"), post("Post 1")],
        append_and_remove(),
    );
    let author = ash::create(author, ()).unwrap();
    let load = |page: PageOpts| {
        let mut query = Query::new(Post).sort("title").select(&["title"]);
        query.page = Some(page.limit(1).count(true));
        Opts::new().load(("posts", query))
    };
    let author = ash::update_input(&author, map! { title: "1" }, load(PageOpts::new())).unwrap();
    let first = page_of(&author, "posts");
    let after = PageOpts::new().after(keyset(&first));
    let author = ash::update_input(&author, map! { title: "2" }, load(after)).unwrap();
    assert_pages(&first, &page_of(&author, "posts"), "title", ["Post 1", "Post 2"]);
}

#[test]
fn upserts_can_load_pages() {
    let related = list![post("Related 2"), post("Related 1")];
    let run = |page: PageOpts| {
        let mut query = Query::new(Post).sort("title").select(&["title"]);
        query.page = Some(page.limit(1).count(true));
        let changeset = Changeset::for_create(Post, "create", map! { title: "Post" }, ())
            .manage_relationship("related_posts", related.clone(), append_and_remove());
        let opts = opts! {
            upsert: true,
            upsert_fields: ash::resource::UpsertFields::Fields(vec![atom!("title")]),
            upsert_identity: "unique_title",
        };
        ash::create(changeset, opts.load(("related_posts", query))).unwrap()
    };
    let created = run(PageOpts::new());
    let first = page_of(&created, "related_posts");
    let upserted = run(PageOpts::new().after(keyset(&first)));
    assert_eq!(id(&upserted), id(&created));
    let second = page_of(&upserted, "related_posts");
    assert_pages(&first, &second, "title", ["Related 1", "Related 2"]);
}

#[test]
fn pages_of_a_tenant() {
    let opts = || opts! { tenant: "org" };
    ash::create_input(Tag, map! { name: "foo" }, opts()).unwrap();
    let load = |page: PageOpts| {
        let mut query = Query::new(Tag).sort("name").select(&["name"]);
        query.page = Some(page.limit(1).count(true));
        ("related_tags", query)
    };
    let create = |name: &str, page: PageOpts| {
        let input = map! { name: name, related_tags: ["foo", "bar"] };
        let mut load = LoadStatement::from(load(page));
        load.push("related_tags_join_assoc");
        let opts = opts().action("create_with_related_tags").load(load);
        let created = ash::create_input(Tag, input, opts).unwrap();
        assert_eq!(created.related_list("related_tags_join_assoc").len(), 2);
        created
    };
    let first = page_of(&create("tag 1", PageOpts::new()), "related_tags");
    let created = create("tag 2", PageOpts::new().after(keyset(&first)));
    assert_pages(&first, &page_of(&created, "related_tags"), "name", ["bar", "foo"]);

    // The tenant of the record is used.
    let tag = ash::create_input(Tag, map! { name: "tag" }, opts()).unwrap();
    let add = |tag: &Record, name: &str, page: PageOpts| {
        let opts = Opts::new().action("add_related_tags").load(load(page));
        ash::update_input(tag, map! { related_tags: [name] }, opts).unwrap()
    };
    let tag = add(&tag, "foo", PageOpts::new());
    let first = page_of(&tag, "related_tags");
    assert_eq!(
        (names(&first.results, "name"), first.count, first.more),
        (vec!["foo".into()], Some(1), false)
    );
    let tag = add(&tag, "new", PageOpts::new().after(keyset(&first)));
    let second = page_of(&tag, "related_tags");
    assert_eq!(
        (names(&second.results, "name"), second.count, second.more),
        (vec!["new".into()], Some(2), false)
    );
    assert_eq!((&second.before, &second.after), (&None, &Some(keyset(&first))));

    let load: LoadStatement = LoadStatement(vec!["related_tags_join_assoc".into()]);
    let tag = ash::load(tag, load, ()).unwrap();
    assert_eq!(tag.related_list("related_tags_join_assoc").len(), 2);
}

#[test]
fn results_are_loaded_with_the_context_of_the_action() {
    let context = map! {
        caller: "value",
        shared: map! { tag: "shared" },
        private: map! { "marked?": true },
    };
    let opts = || Opts::new().context(context.clone());
    let load = || Opts::new().load("reload_context");
    let assert_context = |record: Record| {
        let seen = record["reload_context"].clone();
        assert_eq!(seen.field("caller"), Value::from("value"));
        assert_eq!(seen.field("shared").field("tag"), Value::from("shared"));
        for internal in ["bulk_create", "bulk_update", "bulk_destroy"] {
            assert!(seen.field(internal).is_nil(), "{seen:?}");
        }
        assert!(seen.field("data_layer").field("use_atomic_update_data?").is_nil(), "{seen:?}");
        // The private part belongs to the query.
        assert!(crate::support::seen().contains(&"marked".into()));
    };
    let changeset = Changeset::for_create(Post, "create", map! { title: "a" }, opts());
    let post = ash::create(changeset, load()).unwrap();
    assert_context(post.clone());
    for action in ["update", "update_not_atomic"] {
        let title = map! { title: action };
        let changeset = Changeset::for_update(&post, action, title, opts());
        assert_context(ash::update(changeset, load()).unwrap());
    }
    let changeset = Changeset::for_destroy(&post, "destroy", (), opts());
    assert_context(ash::destroy(changeset, load().return_destroyed(true)).unwrap().unwrap());
}

// ---------------------------------------------------- Attributes that are not selected by default

resource! {
    pub Document, domain: TestDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org }
    actions {
        defaults [:read, create: [:id, :org, :title, :text, :notes]]
        update :update { primary? true  accept [:org, :title, :text]  require_atomic? true }
        update :update_not_atomic { accept [:org, :title, :text]  require_atomic? false  atomic_upgrade? false }
    }
    attributes {
        integer_primary_key :id, writable?: true
        attribute :org, :integer, public?: true
        attribute :title, :string, public?: true
        attribute :text, :string, public?: true, select_by_default?: false
        attribute :notes, :string, select_by_default?: false
    }
}

/// A data layer that can not leave out attributes returns all of them from a statement for several
/// records, also when the record can not be read again because it moved to another tenant.
#[test]
fn statements_for_several_records_return_every_attribute() {
    let of = |tenant: i64| opts! { tenant: tenant, return_records: true, return_errors: true };
    let whole = |record: &Record| {
        let of_field = |name: &str| (!record[name].is_not_loaded()).then(|| record.value(name));
        (of_field("text"), of_field("notes"))
    };
    let both = |text: &str| (Some(Value::from(text)), Some(Value::from("notes")));
    let mut next = 0;
    let mut document = || {
        next += 1;
        let document = map! { id: next, org: 1, text: "long", notes: "notes" };
        ash::seed::seed(Document, document, opts! { tenant: 1 }).unwrap();
        ash::get(Document, next, opts! { tenant: 1 }).unwrap()
    };
    for (input, text) in [
        (map! { title: "new" }, "long"),
        (map! { org: 2 }, "long"),
        (map! { org: 2, text: "new" }, "new"),
    ] {
        let updated = ash::update_input(&document(), input.clone(), opts! { tenant: 1 }).unwrap();
        assert_eq!(whole(&updated), both(text), "{input:?}");
        for strategy in [BulkStrategy::Atomic, BulkStrategy::AtomicBatches, BulkStrategy::Stream] {
            let mut update = |opts: Opts| {
                let opts = opts.strategy(&[strategy]);
                let result = ash::bulk_update(vec![document()], "update", input.clone(), opts);
                whole(&result.records.unwrap()[0])
            };
            assert_eq!(update(of(1)), both(text), "{strategy:?} {input:?}");
            assert_eq!(update(of(1).select(&["org"])), (None, None), "{strategy:?} {input:?}");
        }
        let changes = vec![(Value::from(document()), input.clone())];
        let result = ash::update_many(changes, Document, "update", of(1));
        assert_eq!(whole(&result.records.unwrap()[0]), both(text), "{input:?}");

        let changeset =
            Changeset::for_update(document(), "update_not_atomic", input, opts! { tenant: 1 });
        assert_eq!(whole(&ash::update(changeset, ()).unwrap()), (None, None));
    }
    let created = |id: i64| map! { id: id, org: 1, text: "long", notes: "notes" };
    let result = ash::bulk_create(vec![created(101)], Document, "create", of(1));
    assert_eq!(whole(&result.records.unwrap()[0]), both("long"));
    let single = ash::create_input(Document, created(102), opts! { tenant: 1 }).unwrap();
    assert_eq!(whole(&single), (None, None));
}
