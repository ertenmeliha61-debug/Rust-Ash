//! Managed relationships.

use crate::support::{assert_error, clear, see, seen, stored, stored_values};
use ash::changeset::{ManageOpts, ManageType, OnLookup, OnMatch, OnMissing, OnNoMatch};
use ash::data_layer::ets::Ets;
use ash::notifier::{Notification, Notifier};
use ash::policy::PolicyAuthorizer;
use ash::prelude::*;
use ash::resource::BulkStrategy;

domain! {
    pub Blog;
    resources { allow_unregistered? true }
}

/// Notes the resource and action of what it is notified of.
struct Recorder;
impl Notifier for Recorder {
    fn notify(&self, notification: &Notification) {
        let resource = notification.resource.unwrap().short_name();
        see(format!("{resource}.{}", notification.action_name().unwrap()));
    }
}

resource! {
    pub Parent, domain: Blog, data_layer: Ets, simple_notifiers: [Recorder];
    ets { private? true }
    actions {
        defaults [:read, :destroy]
        create :create {
            primary? true
            accept [:name]
            argument :related, :map
            argument :others, {:array, :map}
            argument :tags, {:array, :map}
            change manage_relationship(:related, type: :create)
            change manage_relationship(:others, type: :direct_control)
            change manage_relationship(:tags, type: :direct_control)
        }
        create :create_ordered {
            accept [:name]
            argument :others, {:array, :map}
            change manage_relationship(:others, type: :direct_control, order_is_key: :order)
        }
        update :update {
            primary? true
            require_atomic? false
            accept [:name]
            argument :related, :map
            argument :others, {:array, :map}
            change manage_relationship(:related, type: :direct_control)
            change manage_relationship(:others, type: :direct_control)
        }
        update :bulk {
            require_atomic? false
            argument :others, {:array, :map}
            change manage_relationship(:others, type: :direct_control, bulk?: true)
        }
        update :tags_soft {
            require_atomic? false
            argument :tags, {:array, :map}
            change manage_relationship(:tags,
                type: :direct_control, on_missing: {:destroy, :archive, :archive})
        }
        update :tags_hard {
            require_atomic? false
            argument :tags, {:array, :map}
            change manage_relationship(:tags,
                type: :direct_control, on_missing: {:destroy, :destroy, :destroy})
        }
        update :add_published {
            require_atomic? false
            argument :others, {:array, :map}
            change manage_relationship(:others,
                type: :append_and_remove,
                on_lookup: {:relate, :update, expr(order == 1)},
                on_no_match: :error)
        }
        update :destroy_tags {
            require_atomic? false
            argument :tags, {:array, :map}
            change manage_relationship(:tags, on_no_match: :error, on_match: :destroy)
        }
        update :destroy_tag_links {
            require_atomic? false
            argument :tags, {:array, :map}
            change manage_relationship(:tags, on_no_match: :error, on_match: {:destroy, :destroy})
        }
        update :destroy_tags_and_links {
            require_atomic? false
            argument :tags, {:array, :map}
            change manage_relationship(:tags,
                on_no_match: :error, on_match: {:destroy, :destroy, :destroy})
        }
        update :allowed_tags {
            require_atomic? false
            argument :tags, {:array, :map}
            change manage_relationship(:tags,
                type: :append_and_remove,
                on_lookup: {:relate, :create, expr(name == "Allowed"), []},
                on_no_match: :error)
        }
        destroy :destroy_and_manage {
            require_atomic? false
            argument :related, :map
            argument :others, {:array, :map}
            change manage_relationship(:related, type: :create)
            change manage_relationship(:others, type: :direct_control)
        }
        destroy :destroy_with_others {
            require_atomic? false
            argument :others, {:array, :map}
            change manage_relationship(:others,
                type: :direct_control, on_missing: {:destroy, :hard_destroy})
        }
        destroy :archive_and_manage {
            soft? true
            require_atomic? false
            argument :related, :map
            argument :others, {:array, :map}
            change set_attribute(:archived_at, Value::now)
            change manage_relationship(:related, type: :create)
            change manage_relationship(:others, type: :direct_control)
        }
    }
    changes {
        change |changeset, _context| {
            if let Some(tag) = changeset.context.get_atom("tag") {
                see(format!("context {tag:?}"));
            }
            changeset
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :archived_at, :utc_datetime_usec, public?: true
    }
    relationships {
        has_one :related, Related, public?: true
        has_many :others, Other, public?: true
        has_many :links, Link
        many_to_many :tags, Tag, join_relationship: :links, public?: true
    }
}
resource! {
    pub Related, domain: Blog, data_layer: Ets, simple_notifiers: [Recorder];
    ets { private? true }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        create :with_parent {
            accept [:text]
            argument :parent, :map, allow_nil?: false
            change manage_relationship(:parent, type: :direct_control)
            change after_action(|changeset, record, _context| {
                assert!(changeset.attributes.contains_key("parent_id"));
                Ok(record)
            })
        }
        create :with_existing_parent {
            accept [:text]
            argument :parent, :map, allow_nil?: false
            change manage_relationship(:parent, on_lookup: :relate_and_update)
        }
        update :with_the_same_parent {
            require_atomic? false
            argument :parent, :map, allow_nil?: false
            change manage_relationship(:parent, on_match: :update)
        }
        update :parent_in_hook {
            require_atomic? false
            change before_transaction(|changeset, _context| {
                let opts = ManageOpts::of_type(ManageType::Create);
                Ok(changeset.manage_relationship("parent", map! { name: "from a hook" }, opts))
            })
        }
    }
    attributes { uuid_primary_key :id  attribute :text, :string, allow_nil?: false, public?: true }
    relationships { belongs_to :parent, Parent }
}
resource! {
    pub Other, domain: Blog, data_layer: Ets, simple_notifiers: [Recorder];
    ets { private? true }
    actions {
        defaults [:read, create: :*, update: :*]
        destroy :archive {
            primary? true
            soft? true
            change set_attribute(:archived_at, Value::now)
        }
        destroy :hard_destroy
    }
    attributes {
        uuid_primary_key :id
        attribute :text, :string, allow_nil?: false, public?: true
        attribute :order, :integer, public?: true
        attribute :archived_at, :utc_datetime_usec
    }
    relationships { belongs_to :parent, Parent }
}
resource! {
    pub Link, domain: Blog, data_layer: Ets, simple_notifiers: [Recorder];
    ets { private? true }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        destroy :archive { soft? true  change set_attribute(:archived_at, Value::now) }
    }
    attributes { uuid_primary_key :id  attribute :archived_at, :utc_datetime_usec }
    relationships { belongs_to :parent, Parent  belongs_to :tag, Tag }
}
resource! {
    pub Tag, domain: Blog, data_layer: Ets, simple_notifiers: [Recorder];
    ets { private? true }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        destroy :archive { soft? true  change set_attribute(:archived_at, Value::now) }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, allow_nil?: false, public?: true
        attribute :archived_at, :utc_datetime_usec
    }
    relationships { has_many :links, Link }
}

fn create(resource: impl Into<Resource>, action: &str, input: Map) -> ash::Result<Record> {
    ash::create(Changeset::for_create(resource.into(), action, input, ()), ())
}
fn update(record: &Record, action: &str, input: Map) -> ash::Result<Record> {
    ash::update(Changeset::for_update(record, action, input, ()), ())
}
fn parent(input: Map) -> Record {
    let parent = create(Parent, "create", input).unwrap();
    seen();
    parent
}
fn texts(record: &Record, relationship: &str, field: &str) -> Vec<Value> {
    record.related_list(relationship).iter().map(|related| related[field].clone()).collect()
}
fn values<const N: usize>(values: [&str; N]) -> Vec<Value> {
    values.map(Value::from).to_vec()
}

// ------------------------------------------------------------------------------------------- Types

#[test]
fn errors_have_the_path_of_their_input() {
    let paths = |result: ash::Result<Record>| {
        let error = result.unwrap_err();
        let of = |error: &AshError| (error.kind(), error.get_field(), error.path().to_vec());
        error.errors().iter().map(of).collect::<Vec<_>>()
    };
    let missing = |field: &str, relationship: &str, index: i64| {
        let path = vec![Value::atom(relationship), Value::from(index)];
        (ErrorKind::Required, Some(Atom::new(field)), path)
    };
    let others = [map! { text: (), order: 0 }, map! { text: (), order: 1 }];
    let result = create(Parent, "create", map! { name: "a", others: others });
    assert_eq!(paths(result), [missing("text", "others", 0), missing("text", "others", 1)]);
    let result = create(Parent, "create", map! { name: "a", related: map! { text: () } });
    assert_eq!(paths(result), [missing("text", "related", 0)]);
    let result = create(Parent, "create", map! { tags: [map! { name: "a" }, map! {}] });
    assert_eq!(paths(result), [missing("name", "tags", 1)]);
}

#[test]
fn belongs_to_relationships_are_managed_first() {
    let input = map! { text: "a", parent: map! { name: "new" } };
    let created = create(Related, "with_parent", input).unwrap();
    assert_eq!(created.related("parent").unwrap()["name"], Value::from("new"));
    assert_eq!(stored_values(Parent::resource(), "id"), [created["parent_id"].clone()]);

    let existing = parent(map! { name: "old" });
    let input = map! { text: "a", parent: map! { id: &existing["id"], name: "newer" } };
    let created = create(Related, "with_existing_parent", input).unwrap();
    assert_eq!(created["parent_id"], existing["id"]);
    assert_eq!(created.related("parent").unwrap()["name"], Value::from("newer"));
    let input = map! { parent: map! { id: &existing["id"], name: "newest" } };
    let updated = update(&created, "with_the_same_parent", input).unwrap();
    assert_eq!(updated.related("parent").unwrap()["name"], Value::from("newest"));
    assert_eq!(stored_values(Parent::resource(), "name"), values(["new", "newest"]));

    let alone = create(Related, "create", map! { text: "b" }).unwrap();
    let updated = update(&alone, "parent_in_hook", map! {}).unwrap();
    let parent = ash::load(updated, "parent", ()).unwrap();
    assert_eq!(parent.related("parent").unwrap()["name"], Value::from("from a hook"));
}

#[test]
fn shared_context_is_passed_on() {
    let existing = parent(map! { name: "old" });
    let input = map! { text: "a", parent: map! { id: &existing["id"], name: "new" } };
    let opts = Opts::new().context(map! { shared: map! { tag: "shared" }, other: 1 });
    let changeset = Changeset::for_create(Related, "with_existing_parent", input, opts);
    ash::create(changeset, ()).unwrap();
    assert!(seen().contains(&"context \"shared\"".to_owned()));
}

#[test]
fn has_one_relationships_are_created_and_updated() {
    let parent = parent(map! { name: "a", related: map! { text: "b" } });
    let related = parent.related("related").unwrap();
    assert_eq!(related["text"], Value::from("b"));
    let input = map! { related: map! { id: &related["id"], text: "c" } };
    let updated = update(&parent, "update", input).unwrap();
    assert_eq!(updated.related("related").unwrap()["text"], Value::from("c"));
    assert_eq!(stored_values(Related::resource(), "text"), values(["c"]));
}

#[test]
fn direct_control_creates_updates_and_destroys() {
    for action in ["update", "bulk"] {
        clear(Other::resource());
        let parent = parent(map! { others: [map! { text: "first" }, map! { text: "second" }] });
        assert_eq!(texts(&parent, "others", "text"), values(["first", "second"]));
        let kept = parent.related_list("others")[1].clone();
        let input = map! { others: [map! { id: &kept["id"], text: "kept" }, map! { text: "new" }] };
        let updated = update(&parent, action, input).unwrap();
        assert_eq!(texts(&updated, "others", "text"), values(["kept", "new"]), "{action}");
        // The primary destroy action only archives.
        let archived = |record: &&Record| !record["archived_at"].is_nil();
        let others = stored(Other::resource());
        assert_eq!(others.len(), 3);
        let archived: Vec<&Record> = others.iter().filter(archived).collect();
        assert_eq!((archived.len(), &archived[0]["text"]), (1, &Value::from("first")));
        let mut notified = seen();
        notified.sort();
        let expected = ["other.archive", "other.create", "other.update"];
        assert_eq!(notified[..3], expected, "{action}");
        assert_eq!(notified[3], format!("parent.{action}"));
    }
}

#[test]
fn results_are_in_the_order_of_the_input() {
    for action in ["update", "bulk"] {
        let parent = parent(map! { others: [map! { text: "old 1" }, map! { text: "old 2" }] });
        let old = |at: usize| {
            let old = &parent.related_list("others")[at];
            map! { id: &old["id"], text: &old["text"] }
        };
        let others = [map! { text: "new 1" }, old(0), map! { text: "new 2" }, old(1)];
        let updated = update(&parent, action, map! { others: others }).unwrap();
        let expected = values(["new 1", "old 1", "new 2", "old 2"]);
        assert_eq!(texts(&updated, "others", "text"), expected, "{action}");
    }
}

#[test]
fn the_order_can_be_stored() {
    let others = [map! { text: "a" }, map! { text: "b" }];
    let parent = create(Parent, "create_ordered", map! { others: others }).unwrap();
    assert_eq!(texts(&parent, "others", "order"), [0, 1].map(Value::from));
    assert_eq!(stored_values(Other::resource(), "order"), [0, 1].map(Value::from));
}

// ------------------------------------------------------------------------------------ Many to many

/// A parent with the tags `a` and `b`.
fn tagged() -> (Record, Map) {
    clear(Tag::resource());
    clear(Link::resource());
    let parent = parent(map! { tags: [map! { name: "a" }, map! { name: "b" }] });
    assert_eq!(texts(&parent, "tags", "name"), values(["a", "b"]));
    assert_eq!(stored(Link::resource()).len(), 2);
    let second = map! { id: &parent.related_list("tags")[1]["id"], name: "b" };
    (parent, second)
}

#[test]
fn missing_records_are_destroyed_with_their_link() {
    let (parent, second) = tagged();
    let input = map! { tags: [second, map! { name: "c" }] };
    let updated = update(&parent, "tags_hard", input).unwrap();
    assert_eq!(texts(&updated, "tags", "name"), values(["b", "c"]));
    assert_eq!(stored_values(Tag::resource(), "name"), values(["b", "c"]));
    assert_eq!(stored(Link::resource()).len(), 2);

    let (parent, second) = tagged();
    let input = map! { tags: [second, map! { name: "c" }] };
    update(&parent, "tags_soft", input).unwrap();
    let archived = |resource: Resource| {
        stored(resource).iter().filter(|record| !record["archived_at"].is_nil()).count()
    };
    assert_eq!(stored_values(Tag::resource(), "name"), values(["a", "b", "c"]));
    assert_eq!((archived(Tag::resource()), archived(Link::resource())), (1, 1));
}

#[test]
fn matches_are_destroyed_with_or_without_their_link() {
    let run = |action: &str| {
        let (parent, _) = tagged();
        let input = map! { tags: [map! { id: &parent.related_list("tags")[0]["id"] }] };
        let updated = update(&parent, action, input).unwrap();
        assert_eq!(texts(&updated, "tags", "name"), values(["b"]), "{action}");
        assert_eq!(stored(Link::resource()).len(), 1, "{action}");
        stored_values(Tag::resource(), "name")
    };
    assert_eq!(run("destroy_tags"), values(["b"]));
    assert_eq!(run("destroy_tags_and_links"), values(["b"]));
    assert_eq!(run("destroy_tag_links"), values(["a", "b"]));
    // `tests/config.rs` has the setting that also destroys the tags then
}

resource! {
    pub Node, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes { uuid_primary_key :id  attribute :name, :string, allow_nil?: false, public?: true }
    identities { identity :name, [:name], pre_check_with: Blog }
    relationships {
        many_to_many :nodes, Node,
            through: Edge,
            source_attribute_on_join_resource: :from_id,
            destination_attribute_on_join_resource: :to_id,
            public?: true
    }
}
resource! {
    pub Edge, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes { attribute :weight, :integer, public?: true }
    relationships {
        belongs_to :from, Node, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :to, Node, primary_key?: true, allow_nil?: false, public?: true
    }
}

#[test]
fn identities_find_records_and_join_keys_go_to_the_link() {
    let node = |name: &str| create(Node, "create", map! { name: name }).unwrap();
    let (main, _, _) = (node("main"), node("a"), node("b"));
    let opts = || ManageOpts {
        on_lookup: OnLookup::Relate,
        on_no_match: OnNoMatch::Create,
        on_match: OnMatch::UpdateJoin,
        on_missing: OnMissing::Unrelate,
        join_keys: vec![Atom::new("weight")],
        use_identities: Some(vec![Atom::new("name")]),
        ..Default::default()
    };
    let manage_with = |record: &Record, input: Value, opts: ManageOpts| {
        ash::update(Changeset::new(record).manage_relationship("nodes", input, opts), ()).unwrap()
    };
    let manage = |record: &Record, input: Value| manage_with(record, input, opts());
    let weights = || stored_values(Edge::resource(), "weight");
    let main = manage(&main, list![map! { name: "a", weight: 1 }, map! { name: "c", weight: 3 }]);
    assert_eq!(texts(&main, "nodes", "name"), values(["a", "c"]));
    assert_eq!((stored(Node::resource()).len(), weights()), (4, vec![1.into(), 3.into()]));
    let main = manage(&main, list![map! { name: "a", weight: 10 }, map! { name: "b", weight: 2 }]);
    assert_eq!(texts(&main, "nodes", "name"), values(["a", "b"]));
    assert_eq!((stored(Node::resource()).len(), weights()), (4, vec![2.into(), 10.into()]));
    let by_name = ManageOpts { value_is_key: Some(Atom::new("name")), ..opts() };
    let main = manage_with(&main, list!["b"], by_name);
    assert_eq!((texts(&main, "nodes", "name"), weights()), (values(["b"]), vec![2.into()]));
}

// --------------------------------------------------------------------------------------- Failures

#[test]
fn input_that_can_not_be_found() {
    let not_found = |on_match: OnMatch, on_lookup: OnLookup| ManageOpts {
        on_match,
        on_lookup,
        on_no_match: OnNoMatch::Error,
        ..Default::default()
    };
    let run = |opts: ManageOpts| {
        let id = ash::uuid::generate();
        let changeset = Changeset::new(parent(map! {})).manage_relationship("others", &*id, opts);
        (ash::update(changeset, ()), id)
    };
    let failing = [
        ManageOpts::of_type(ManageType::Remove),
        ManageOpts::of_type(ManageType::Append),
        not_found(OnMatch::UnrelateWith("update".into()), OnLookup::Ignore),
        not_found(OnMatch::DestroyWith("archive".into()), OnLookup::Ignore),
        not_found(OnMatch::Update, OnLookup::Ignore),
        not_found(OnMatch::UpdateWith("update".into()), OnLookup::Ignore),
    ];
    for opts in failing {
        let (result, id) = run(opts.clone());
        let error = assert_error(result, &format!("record with id: \"{id}\" not found"));
        assert!(error.has_kind(ErrorKind::NotFound), "{opts:?}");
    }
    let (result, _) = run(not_found(OnMatch::Ignore, OnLookup::Ignore));
    assert_error(
        result,
        "Invalid value provided for others: changes would create a new related record.",
    );
    let ignored =
        ManageOpts { on_no_match: OnNoMatch::Ignore, ..ManageOpts::of_type(ManageType::Remove) };
    assert!(run(ignored).0.is_ok());
}

#[test]
fn every_instruction_can_be_an_error() {
    let parent = parent(map! { others: [map! { text: "a" }] });
    let related = parent.related_list("others")[0].clone();
    let run = |input: Value, opts: ManageOpts| {
        ash::update(Changeset::new(&parent).manage_relationship("others", input, opts), ())
    };
    let opts = ManageOpts { on_match: OnMatch::Error, ..Default::default() };
    assert_error(run(list![&related], opts), "changes would update a record");
    let opts = ManageOpts { on_missing: OnMissing::Error, ..Default::default() };
    assert_error(run(list![], opts), "changes would destroy a record");
    let opts = ManageOpts {
        on_match: OnMatch::Missing,
        on_missing: OnMissing::Unrelate,
        ..Default::default()
    };
    let updated = run(list![&related], opts).unwrap();
    assert!(updated.related_list("others").is_empty());
    let unrelated = stored(Other::resource());
    assert!(unrelated.iter().all(|other| other["parent_id"].is_nil()));
}

/// Manages a relationship to a single record, which is a parent named "old" or related to "old", and
/// returns the names of the related record and of all stored ones.
fn manage_single(
    relationship: &str,
    input: impl Fn(&Record) -> Value,
    opts: ManageOpts,
) -> ash::Result<(Option<String>, Vec<Value>)> {
    for resource in [Parent::resource(), Related::resource()] {
        clear(resource);
    }
    let (source, field, resource) = if relationship == "parent" {
        let input = map! { text: "a", parent: map! { name: "old" } };
        (create(Related, "with_parent", input).unwrap(), "name", Parent::resource())
    } else {
        (parent(map! { related: map! { text: "old" } }), "text", Related::resource())
    };
    let old = source.related(relationship).unwrap();
    let changeset = Changeset::new(&source).manage_relationship(relationship, input(old), opts);
    let updated = ash::update(changeset, ())?;
    let related = updated.related(relationship).map(|r| r[field].to_string());
    if relationship == "parent" {
        assert_eq!(updated["parent_id"].is_nil(), related.is_none());
        assert_eq!(stored(Related::resource())[0]["parent_id"], updated["parent_id"]);
    }
    let loaded = ash::load(updated, relationship, Opts::new().reuse_values(false)).unwrap();
    assert_eq!(loaded.related(relationship).map(|r| r[field].to_string()), related);
    Ok((related, stored_values(resource, field)))
}

#[test]
fn single_records_are_replaced_and_removed() {
    for (relationship, field) in [("parent", "name"), ("related", "text")] {
        let new = |_: &Record| Value::from(map! { (field): "new" });
        let nothing = |_: &Record| Value::Nil;
        let same = |old: &Record| Value::from(map! { id: &old["id"], (field): "changed" });
        let run = |input: &dyn Fn(&Record) -> Value, type_: ManageType| {
            manage_single(relationship, input, ManageOpts::of_type(type_)).unwrap()
        };
        let named = |name: &str| Some(name.to_owned());
        assert_eq!(run(&new, ManageType::DirectControl), (named("new"), values(["new"])));
        assert_eq!(run(&nothing, ManageType::DirectControl), (None, vec![]));
        assert_eq!(run(&same, ManageType::DirectControl), (named("changed"), values(["changed"])));
        assert_eq!(run(&same, ManageType::Remove), (None, values(["old"])));
        assert_eq!(run(&nothing, ManageType::AppendAndRemove), (None, values(["old"])));
        assert_eq!(run(&nothing, ManageType::Append), (named("old"), values(["old"])));
        if relationship == "parent" {
            assert_eq!(run(&new, ManageType::Create), (named("new"), values(["new", "old"])));
        }

        // Naming the action makes no difference, also where only the source changes.
        let unrelate = ManageOpts {
            on_missing: OnMissing::UnrelateWith("update".into()),
            ..Default::default()
        };
        let expected = (None, values(["old"]));
        assert_eq!(manage_single(relationship, nothing, unrelate).unwrap(), expected);
        let unrelate =
            ManageOpts { on_match: OnMatch::UnrelateWith("update".into()), ..Default::default() };
        assert_eq!(manage_single(relationship, same, unrelate).unwrap(), expected);

        let destroy = ManageOpts { on_match: OnMatch::Destroy, ..Default::default() };
        assert_eq!(manage_single(relationship, same, destroy).unwrap(), (None, vec![]));
        let refuse = ManageOpts { on_missing: OnMissing::Error, ..Default::default() };
        let result = manage_single(relationship, nothing, refuse);
        assert_error(result, "changes would destroy a record");
        let refuse = ManageOpts { on_match: OnMatch::Error, ..Default::default() };
        let result = manage_single(relationship, same, refuse);
        assert_error(result, "changes would update a record");
    }
}

#[test]
fn error_paths_can_be_chosen() {
    let path =
        |opts: ManageOpts| {
            let opts = ManageOpts { on_no_match: OnNoMatch::Create, ..opts };
            let changeset = Changeset::for_create(Parent, "create", map! {}, ())
                .manage_relationship("others", list![map! {}], opts);
            ash::create(changeset, ()).unwrap_err().errors()[0].path().to_vec()
        };
    assert_eq!(path(ManageOpts::default()), [Value::atom("others"), 0.into()]);
    let chosen = vec![Value::atom("items")];
    let opts = ManageOpts { error_path: Some(chosen.clone()), ..Default::default() };
    assert_eq!(path(opts), chosen);
    let opts = ManageOpts { inputs_was_list: Some(false), ..Default::default() };
    assert_eq!(path(opts), [Value::atom("others")]);
    let opts = ManageOpts { meta: map! { id: "form" }, ..Default::default() };
    assert_eq!(path(opts), [Value::from("form"), 0.into()]);
}

// ------------------------------------------------------------------------------- Managing in destroys

#[test]
fn relationships_can_be_managed_while_destroying() {
    let destroy = |record: &Record, action: &str, input: Map| {
        ash::destroy(Changeset::for_destroy(record, action, input, ()), ())
    };
    let bulk_destroy = |record: &Record, action: &str, input: Map| {
        let opts = Opts::new().strategy(&[BulkStrategy::Stream]).return_errors(true);
        let result = ash::bulk_destroy(vec![record.clone()], action, input, opts);
        match result.errors.unwrap().pop() {
            None => Ok(None),
            Some(error) => Err(error),
        }
    };
    type Destroy<'a> = &'a dyn Fn(&Record, &str, Map) -> ash::Result<Option<Record>>;
    for destroy in [&destroy as Destroy<'_>, &bulk_destroy] {
        for action in ["destroy_and_manage", "archive_and_manage"] {
            for resource in [Parent::resource(), Other::resource(), Related::resource()] {
                clear(resource);
            }
            let source = parent(map! { others: [map! { text: "a" }, map! { text: "b" }] });
            let first = &source.related_list("others")[0]["id"];
            let input = map! {
                related: map! { text: "created" },
                others: [map! { id: first, text: "changed" }],
            };
            destroy(&source, action, input).unwrap();
            let parents = stored(Parent::resource());
            let expected = usize::from(action == "archive_and_manage");
            assert_eq!(parents.len(), expected);
            assert!(parents.iter().all(|parent| !parent["archived_at"].is_nil()));
            assert_eq!(stored_values(Other::resource(), "text"), values(["b", "changed"]));
            let archived = |other: &Record| !other["archived_at"].is_nil();
            let others = stored(Other::resource());
            assert!(others.iter().all(|other| archived(other) == (other["text"] == "b".into())));
            let related = &stored(Related::resource())[0];
            assert_eq!(
                (&related["text"], &related["parent_id"]),
                (&"created".into(), &source["id"])
            );

            let source = parent(map! {});
            let result = destroy(&source, action, map! { related: map! { text: () } });
            assert_eq!(result.unwrap_err().class(), ErrorClass::Invalid);
        }
        clear(Other::resource());
        let source = parent(map! { others: [map! { text: "a" }, map! { text: "b" }] });
        destroy(&source, "destroy_with_others", map! { others: Vec::<Map>::new() }).unwrap();
        assert!(stored(Other::resource()).is_empty());
    }
}

#[test]
fn every_destroyed_record_gets_its_own_related_records() {
    let sources = vec![parent(map! { name: "a" }), parent(map! { name: "b" })];
    let opts = opts! { return_records: true, return_errors: true };
    let result = ash::bulk_destroy(
        sources.clone(),
        "destroy_and_manage",
        map! { related: map! { text: "created" } },
        opts.strategy(&[BulkStrategy::Stream]),
    );
    assert_eq!(result.status, ash::BulkStatus::Success, "{:?}", result.errors);
    assert_eq!(result.records.unwrap().len(), 2);
    assert!(stored(Parent::resource()).is_empty());
    for source in sources {
        let source = ash::load(source, "related", ()).unwrap();
        assert_eq!(source.related("related").unwrap()["text"], Value::from("created"));
    }
}

// ----------------------------------------------------------------------------------------- Lookups

resource! {
    pub Post, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read]
        create :create {
            accept [:title]
            argument :author, :map
            change manage_relationship(:author,
                type: :append_and_remove, on_lookup: :relate, on_no_match: :error)
        }
        create :by_allowed {
            accept [:title]
            argument :author, :map
            change manage_relationship(:author,
                type: :append_and_remove,
                on_lookup: {:relate, :create, expr(name == "Allowed")},
                on_no_match: :error)
        }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
    relationships { belongs_to :author, Tag, public?: true }
}

#[test]
fn lookups_only_accept_plain_values() {
    let author = create(Tag, "create", map! { name: "a" }).unwrap();
    create(Tag, "create", map! { name: "b" }).unwrap();
    let run = |id: Value| create(Post, "create", map! { title: "x", author: map! { ("id"): id } });
    assert_eq!(run(author["id"].clone()).unwrap()["author_id"], author["id"]);
    let predicate = map! { ("not_equals"): "00000000-0000-0000-0000-000000000000" };
    match run(predicate.into()) {
        Ok(post) => assert!(post["author_id"].is_nil()),
        Err(error) => assert!(!error.to_string().contains("at most one"), "{error}"),
    }
}

#[test]
fn lookups_can_have_a_filter() {
    let tag = |name: &str| create(Tag, "create", map! { name: name }).unwrap();
    let (allowed, forbidden) = (tag("Allowed"), tag("Not allowed"));
    let by =
        |author: &Record| create(Post, "by_allowed", map! { author: map! { id: &author["id"] } });
    assert_eq!(by(&allowed).unwrap()["author_id"], allowed["id"]);
    assert!(by(&forbidden).is_err());
    let tagged = |tag: &Record| {
        update(&parent(map! {}), "allowed_tags", map! { tags: [map! { id: &tag["id"] }] })
    };
    assert_eq!(texts(&tagged(&allowed).unwrap(), "tags", "name"), values(["Allowed"]));
    assert!(tagged(&forbidden).is_err());

    let add = |order: i64| {
        let other = create(Other, "create", map! { text: "a", order: order }).unwrap();
        update(&parent(map! {}), "add_published", map! { others: [map! { id: &other["id"] }] })
    };
    assert_eq!(texts(&add(1).unwrap(), "others", "order"), [1.into()]);
    assert!(add(2).is_err());
}

resource! {
    pub Employee, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read, create: [:id, :org_id, :name, :project_id]]
        update :update { primary? true  require_atomic? false }
    }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :org_id, :integer, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
        attribute :project_id, :integer, public?: true
    }
}
resource! {
    pub ProjectSkill, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, :destroy, create: :*] }
    attributes {
        attribute :project_id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :skill_id, :integer, primary_key?: true, allow_nil?: false, public?: true
    }
}
resource! {
    pub Skill, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, :destroy, create: [:id, :org_id]] }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :org_id, :integer, allow_nil?: false, public?: true
    }
}
resource! {
    pub Project, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read]
        create :create {
            primary? true
            accept [:id, :org_id]
            argument :assignee_id, :integer
            change manage_relationship(:assignee_id, :assignee, type: :append_and_remove) {
                where present(:assignee_id)
            }
        }
        update :assign {
            require_atomic? false
            argument :assignee_id, :integer, allow_nil?: false
            change manage_relationship(:assignee_id, :assignee, type: :append_and_remove)
        }
        update :assign_reviewer {
            require_atomic? false
            argument :reviewer_id, :integer, allow_nil?: false
            change manage_relationship(:reviewer_id, :reviewer, type: :append_and_remove)
        }
        update :add_employees {
            require_atomic? false
            argument :employee_ids, {:array, :integer}, allow_nil?: false
            change manage_relationship(:employee_ids, :employees, type: :append, value_is_key: :id)
        }
        update :bulk_add_employees {
            require_atomic? false
            argument :employees, {:array, :map}, allow_nil?: false
            change manage_relationship(:employees,
                on_lookup: :relate, on_no_match: :create, bulk?: true)
        }
        update :add_skills {
            require_atomic? false
            argument :skill_ids, {:array, :integer}, allow_nil?: false
            change manage_relationship(:skill_ids, :skills, type: :append_and_remove, value_is_key: :id)
        }
        update :replace_skills {
            require_atomic? false
            argument :skill_ids, {:array, :integer}, allow_nil?: false
            change manage_relationship(:skill_ids, :skills,
                on_lookup: :relate, on_no_match: :error, on_missing: :destroy, value_is_key: :id)
        }
        update :replace_org_ten_skills {
            require_atomic? false
            argument :skill_ids, {:array, :integer}, allow_nil?: false
            change manage_relationship(:skill_ids, :org_ten_skills,
                on_lookup: :relate, on_no_match: :error, on_missing: :destroy, value_is_key: :id)
        }
    }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :org_id, :integer, allow_nil?: false, public?: true
    }
    relationships {
        belongs_to :assignee, Employee,
            attribute_type: :integer, filter: expr(org_id == parent(org_id)), public?: true
        belongs_to :reviewer, Employee,
            attribute_type: :integer, filter: expr(org_id == parent(assignee.org_id)), public?: true
        has_many :employees, Employee {
            destination_attribute :project_id
            filter expr(org_id == parent(org_id))
            public? true
        }
        many_to_many :skills, Skill {
            through ProjectSkill
            source_attribute_on_join_resource :project_id
            destination_attribute_on_join_resource :skill_id
            filter expr(org_id == parent(org_id))
            public? true
        }
        many_to_many :org_ten_skills, Skill {
            through ProjectSkill
            source_attribute_on_join_resource :project_id
            destination_attribute_on_join_resource :skill_id
            filter expr(org_id == 10)
            public? true
        }
    }
}
#[track_caller]
fn assert_filtered_out(result: ash::Result<Record>) {
    let error = result.unwrap_err();
    assert!(!error.to_string().contains("parent(...)"), "{error}");
}

#[test]
fn filters_of_relationships_can_refer_to_the_source() {
    for (id, org_id) in [(1, 10), (2, 20)] {
        create(Employee, "create", map! { id: id, org_id: org_id }).unwrap();
        create(Skill, "create", map! { id: id, org_id: org_id }).unwrap();
    }
    let project = create(Project, "create", map! { id: 1, org_id: 10 }).unwrap();
    let ids = |record: &Record, relationship: &str| texts(record, relationship, "id");

    let assigned = update(&project, "assign", map! { assignee_id: 1 }).unwrap();
    assert_eq!(assigned["assignee_id"], Value::from(1));
    assert_filtered_out(update(&project, "assign", map! { assignee_id: 2 }));
    // The attributes of a create are pending.
    assert!(create(Project, "create", map! { id: 2, org_id: 10, assignee_id: 1 }).is_ok());
    assert_filtered_out(create(Project, "create", map! { id: 3, org_id: 20, assignee_id: 1 }));
    let result = update(&project, "assign_reviewer", map! { reviewer_id: 1 });
    assert_error(result, "parent(...)");

    let updated = update(&project, "add_employees", map! { employee_ids: [1] }).unwrap();
    assert_eq!(ids(&updated, "employees"), [1.into()]);
    assert_filtered_out(update(&project, "add_employees", map! { employee_ids: [2] }));
    let employees = [map! { id: 1 }, map! { id: 3, org_id: 10, name: "new" }];
    let updated = update(&project, "bulk_add_employees", map! { employees: employees }).unwrap();
    assert_eq!(ids(&updated, "employees"), [1, 3].map(Value::from));
    let related: Vec<Record> = stored(Employee::resource())
        .into_iter()
        .filter(|employee| employee["project_id"] == Value::from(1))
        .collect();
    assert_eq!(related.len(), 2);

    let updated = update(&project, "add_skills", map! { skill_ids: [1] }).unwrap();
    assert_eq!(ids(&updated, "skills"), [1.into()]);
    assert_filtered_out(update(&project, "add_skills", map! { skill_ids: [2] }));
}

#[test]
fn links_of_filtered_relationships_are_destroyed_too() {
    let project = create(Project, "create", map! { id: 1, org_id: 10 }).unwrap();
    for action in ["replace_skills", "replace_org_ten_skills"] {
        create(Skill, "create", map! { id: 1, org_id: 10 }).unwrap();
        update(&project, "add_skills", map! { skill_ids: [1] }).unwrap();
        update(&project, action, map! { skill_ids: Vec::<i64>::new() }).unwrap();
        assert!(stored(Skill::resource()).is_empty(), "{action}");
        assert!(stored(ProjectSkill::resource()).is_empty(), "{action}");
    }
}

resource! {
    pub ActorNode, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read, create: :*]
        update :assign {
            require_atomic? false
            argument :node_ids, {:array, :uuid}
            change manage_relationship(:node_ids, :nodes,
                type: :append_and_remove, on_no_match: :error, on_match: :ignore, on_lookup: :relate)
        }
    }
    attributes { uuid_primary_key :id }
    relationships {
        many_to_many :nodes, ActorNode {
            through ActorEdge
            source_attribute_on_join_resource :from_id
            destination_attribute_on_join_resource :to_id
            filter expr(is_nil(^actor(:tenant_id)))
        }
    }
}
resource! {
    pub ActorEdge, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, :destroy, create: :*] }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :from, ActorNode  belongs_to :to, ActorNode }
}

#[test]
fn filters_of_relationships_can_refer_to_the_actor() {
    let node = || create(ActorNode, "create", map! {}).unwrap();
    let run = |tenant: Option<&str>| {
        let opts = Opts::new().actor(map! { tenant_id: tenant });
        let input = map! { node_ids: [node()["id"].clone()] };
        ash::update(Changeset::for_update(node(), "assign", input, opts), ())
    };
    assert!(run(None).is_ok());
    assert_eq!(stored(ActorEdge::resource()).len(), 1);
    assert!(run(Some("some tenant")).is_err());
}

resource! {
    pub TenantEmployee, domain: Blog, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org_id }
    actions { defaults [:read, create: [:id]] }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :org_id, :integer, allow_nil?: false, public?: true
    }
}
resource! {
    pub TenantLink, domain: Blog, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org_id }
    actions { defaults [:read, :destroy, create: :*] }
    attributes {
        attribute :project_id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :employee_id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :org_id, :integer, allow_nil?: false, public?: true
    }
}
resource! {
    pub TenantProject, domain: Blog, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org_id }
    actions {
        defaults [:read, create: [:id]]
        create :assigned {
            accept [:id]
            argument :assignee_id, :integer, allow_nil?: false
            change manage_relationship(:assignee_id, :assignee, type: :append_and_remove)
        }
        update :add_employees {
            require_atomic? false
            argument :ids, {:array, :integer}, allow_nil?: false
            change manage_relationship(:ids, :employees, type: :append_and_remove, value_is_key: :id)
        }
    }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :org_id, :integer, allow_nil?: false, public?: true
    }
    relationships {
        belongs_to :assignee, TenantEmployee,
            attribute_type: :integer, filter: expr(org_id == parent(org_id)), public?: true
        many_to_many :employees, TenantEmployee {
            through TenantLink
            join_relationship :links
            source_attribute_on_join_resource :project_id
            destination_attribute_on_join_resource :employee_id
            filter expr(org_id == parent(org_id) and org_id == parent(links.org_id))
            public? true
        }
    }
}

#[test]
fn filters_of_relationships_can_refer_to_the_tenant() {
    let tenant = |tenant: i64| Opts::new().tenant(tenant);
    let run = |resource: Resource, action: &str, input: Map, opts: Opts| {
        ash::create(Changeset::for_create(resource, action, input, opts), ())
    };
    for (id, org) in [(1, 10), (2, 20)] {
        run(TenantEmployee::resource(), "create", map! { id: id }, tenant(org)).unwrap();
    }
    let project = TenantProject::resource();
    let created = run(project, "assigned", map! { id: 1, assignee_id: 1 }, tenant(10)).unwrap();
    assert_eq!((&created["assignee_id"], &created["org_id"]), (&1.into(), &10.into()));
    let result = run(project, "assigned", map! { id: 2, assignee_id: 2 }, tenant(10));
    assert_filtered_out(result);

    // Links that do not exist yet can be referred to as well.
    let project = run(project, "create", map! { id: 3 }, tenant(10)).unwrap();
    let add = |id: i64| {
        let changeset =
            Changeset::for_update(&project, "add_employees", map! { ids: [id] }, tenant(10));
        ash::update(changeset, ())
    };
    assert_eq!(texts(&add(1).unwrap(), "employees", "id"), [1.into()]);
    assert_filtered_out(add(2));
}

// ------------------------------------------------------------------------- Clearing relationships

resource! {
    pub Draft, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        update :review {
            require_atomic? false
            argument :reviewer_id, :uuid
            change manage_relationship(:reviewer_id, :reviewer, type: :append_and_remove)
            change before_action(|changeset, _context| {
                if changeset.get_attribute("requires_review").is_truthy() {
                    return changeset;
                }
                let opts = ManageOpts::of_type(ManageType::AppendAndRemove);
                changeset.manage_relationship("reviewer", Value::Nil, opts)
            })
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :requires_review, :boolean, allow_nil?: false, default: false, public?: true
    }
    relationships { belongs_to :reviewer, Tag, public?: true }
}

#[test]
fn relationships_can_be_cleared_in_hooks() {
    let reviewer = create(Tag, "create", map! { name: "a" }).unwrap();
    let draft =
        create(Draft, "create", map! { requires_review: true, reviewer_id: &reviewer["id"] });
    let draft = ash::load(draft.unwrap(), "reviewer", ()).unwrap();
    assert_eq!(draft.related("reviewer").unwrap()["id"], reviewer["id"]);
    let updated = update(&draft, "review", map! { requires_review: false }).unwrap();
    assert!(updated["reviewer_id"].is_nil());
    assert!(ash::load(updated, "reviewer", ()).unwrap()["reviewer"].is_nil());
}

// ----------------------------------------------------------------------------------- Authorization

resource! {
    pub Guarded, domain: Blog, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    policies {
        policy action_type(:read) { authorize_if expr(name != "hidden") }
        policy action_type([:create, :update, :destroy]) { authorize_if actor_attribute_equals(:admin, true) }
    }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships { belongs_to :owner, Owner, public?: true }
}
resource! {
    pub Owner, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*, update: :*] }
    attributes { uuid_primary_key :id }
    relationships { has_many :guarded, Guarded, public?: true }
}

#[test]
fn related_actions_are_authorized() {
    let owner = create(Owner, "create", map! {}).unwrap();
    let guarded = |name: &str| {
        ash::create_input(Guarded, map! { name: name }, Opts::new().authorize(false)).unwrap()
    };
    let run = |input: Value, opts: ManageOpts, admin: bool| {
        let changeset = Changeset::new(&owner).manage_relationship("guarded", input, opts);
        ash::update(changeset, Opts::new().actor(map! { admin: admin }).authorize(true))
    };
    let create = || ManageOpts::of_type(ManageType::Create);
    assert!(run(list![map! { name: "a" }], create(), true).is_ok());
    let error = run(list![map! { name: "a" }], create(), false).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Forbidden);
    let unchecked = ManageOpts { authorize: false, ..create() };
    assert!(run(list![map! { name: "a" }], unchecked, false).is_ok());

    let append = || ManageOpts::of_type(ManageType::Append);
    assert!(run(list![&guarded("visible")["id"]], append(), true).is_ok());
    assert!(run(list![&guarded("visible")["id"]], append(), false).is_err());
    // What can not be read, can not be found.
    let error = run(list![&guarded("hidden")["id"]], append(), true).unwrap_err();
    assert!(error.has_kind(ErrorKind::NotFound), "{error}");
}

#[test]
fn notifications_can_be_returned() {
    let input = map! {
        related: map! { text: "a" }, others: [map! { text: "b" }], tags: [map! { name: "c" }],
    };
    let changeset = Changeset::for_create(Parent, "create", input, ());
    let opts = Opts::new().return_notifications(true);
    let (_, notifications) = ash::create_returning_notifications(changeset, opts).unwrap();
    let mut names: Vec<_> =
        notifications.iter().map(|n| n.resource.unwrap().short_name().to_string()).collect();
    names.sort();
    assert_eq!(names, ["link", "other", "parent", "related", "tag"]);
    assert!(seen().is_empty());
}

#[test]
fn options_can_be_introspected() {
    use ash::actions::managed_relationships::{Instructions, RelatedAction};
    use ash::changeset::JoinParams;
    let instructions = |name: &str, opts: ManageOpts| {
        let relationship = Parent::resource().relationship(name).unwrap().clone();
        (Instructions::new(&relationship, &opts).unwrap(), relationship)
    };
    let destination = |name: &str| RelatedAction::Destination(name.into());
    let join = |name: &str, keys: JoinParams| RelatedAction::Join(name.into(), keys);
    let none = || JoinParams::Keys(vec![]);

    let relate = || ManageOpts { on_lookup: OnLookup::Relate, ..Default::default() };
    let (others, relationship) = instructions("others", relate());
    assert_eq!(others.on_lookup_update_action(&relationship), Some(destination("update")));
    assert_eq!(others.on_lookup_read_action(), Some("read".into()));
    assert!(others.could_lookup() && !others.could_create() && !others.could_update());
    let (tags, relationship) = instructions("tags", relate());
    assert_eq!(tags.on_lookup_update_action(&relationship), Some(join("create", none())));

    let control = || ManageOpts::of_type(ManageType::DirectControl);
    let (others, relationship) = instructions("others", control());
    assert_eq!(others.on_match_actions(&relationship), [destination("update")]);
    assert_eq!(others.on_no_match_actions(&relationship), [destination("create")]);
    assert_eq!(others.on_missing_actions(&relationship), [destination("archive")]);
    assert!(others.could_handle_missing() && others.could_create() && others.could_update());
    let (tags, relationship) = instructions("tags", control());
    assert_eq!(
        tags.on_match_actions(&relationship),
        [destination("update"), join("update", none())]
    );
    assert_eq!(
        tags.on_no_match_actions(&relationship),
        [destination("create"), join("create", none())]
    );
    assert_eq!(
        tags.on_missing_actions(&relationship),
        [destination("destroy"), join("destroy", JoinParams::None)]
    );
}

// ------------------------------------------------------------------------------ Domains and key types

domain! {
    pub OtherDomain;
    resources { allow_unregistered? true }
}
resource! {
    pub Page, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*]
        create :create {
            primary? true
            argument :linked_pages, {:array, :map}
            argument :notes, {:array, :map}
            change manage_relationship(:linked_pages, type: :create)
            change manage_relationship(:notes, type: :direct_control)
        }
    }
    attributes {
        uuid_primary_key :id, type: :ci_string
        attribute :title, :string, allow_nil?: false, public?: true
    }
    relationships {
        has_many :page_links, PageLink {
            destination_attribute :source_id
            domain OtherDomain
        }
        many_to_many :linked_pages, Page {
            through PageLink
            join_relationship :page_links
            source_attribute_on_join_resource :source_id
            destination_attribute_on_join_resource :destination_id
            public? true
        }
        has_many :notes, Note, domain: OtherDomain, public?: true
    }
}
resource! {
    pub PageLink, domain: OtherDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :source_id, :uuid, public?: true
        attribute :destination_id, :uuid, public?: true
    }
}
resource! {
    pub Note, domain: OtherDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :page_id, :uuid, public?: true
        attribute :text, :string, public?: true
    }
}

/// The key of a page is a `:ci_string`, but the attributes that refer to it are `:uuid`s.
#[test]
fn keys_can_have_different_types_and_resources_different_domains() {
    let input = map! {
        title: "buz",
        linked_pages: [map! { title: "foo" }, map! { title: "bar" }],
        notes: [map! { text: "a" }],
    };
    let page = create(Page, "create", input).unwrap();
    assert_eq!(texts(&page, "linked_pages", "title"), values(["foo", "bar"]));
    assert_eq!(texts(&page, "notes", "text"), values(["a"]));
    let fresh = ash::get(Page, page.value("id"), Opts::new().load(["linked_pages", "notes"]));
    let fresh = fresh.unwrap();
    let mut titles = texts(&fresh, "linked_pages", "title");
    titles.sort();
    assert_eq!(titles, values(["bar", "foo"]));
    assert_eq!(texts(&fresh, "notes", "text"), values(["a"]));

    let control = || ManageOpts::of_type(ManageType::DirectControl);
    let kept = map! { id: &fresh.related_list("notes")[0]["id"], text: "b" };
    let changeset = Changeset::new(&fresh)
        .manage_relationship("notes", list![kept, map! { text: "c" }], control())
        .manage_relationship("linked_pages", list![], control());
    let updated = ash::update(changeset, ()).unwrap();
    assert_eq!(texts(&updated, "notes", "text"), values(["b", "c"]));
    assert_eq!(stored_values(Note::resource(), "text"), values(["b", "c"]));
    assert!(updated.related_list("linked_pages").is_empty());
    assert_eq!(stored(PageLink::resource()).len(), 0);
}

// ------------------------------------------------------------------------- Less common instructions

resource! {
    pub Team, domain: Blog, data_layer: Ets, simple_notifiers: [Recorder];
    ets { private? true  transaction_group :managed_teams }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :upsert { upsert? true  upsert_identity :name }
    }
    attributes { uuid_primary_key :id  attribute :name, :string, allow_nil?: false, public?: true }
    identities { identity :name, [:name], pre_check_with: Blog }
    relationships {
        has_many :players, Player, public?: true
        many_to_many :leagues, League, through: Membership, public?: true
    }
}
resource! {
    pub Player, domain: Blog, data_layer: Ets, simple_notifiers: [Recorder];
    ets { private? true  transaction_group :managed_teams }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :active { filter expr(active) }
        update :transfer {
            accept [:name]
            require_atomic? false
            change set_attribute(:active, false)
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, allow_nil?: false, public?: true
        attribute :number, :integer, public?: true
        attribute :active, :boolean, default: true, public?: true
    }
    identities {
        identity :name, [:name], pre_check_with: Blog
        identity :number, [:team_id, :number], pre_check_with: Blog
    }
    relationships { belongs_to :team, Team, public?: true }
}
resource! {
    pub League, domain: Blog, data_layer: Ets, simple_notifiers: [Recorder];
    ets { private? true  transaction_group :managed_teams }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, allow_nil?: false, public?: true
        attribute :level, :integer, public?: true
    }
    identities { identity :name, [:name], pre_check_with: Blog }
}
resource! {
    pub Membership, domain: Blog, data_layer: Ets, simple_notifiers: [Recorder];
    ets { private? true  transaction_group :managed_teams }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :join { change set_new_attribute(:role, "joined") }
        update :promote { change set_attribute(:role, "promoted") }
    }
    attributes { attribute :role, :string, public?: true  attribute :since, :integer, public?: true }
    relationships {
        belongs_to :team, Team, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :league, League, primary_key?: true, allow_nil?: false, public?: true
    }
}

fn team(name: &str) -> Record {
    create(Team, "create", map! { name: name }).unwrap()
}
fn manage(record: &Record, name: &str, input: Value, opts: ManageOpts) -> ash::Result<Record> {
    ash::update(Changeset::new(record).manage_relationship(name, input, opts), ())
}
fn dsl(options: Keyword) -> ManageOpts {
    ManageOpts::from_keyword(&options).unwrap()
}

#[test]
fn lookups_can_update_what_they_find() {
    let red = team("red");
    create(Player, "create", map! { name: "a" }).unwrap();
    create(Player, "create", map! { name: "b", active: false }).unwrap();
    let relate = |action: Value| kw! { on_lookup: action, on_no_match: atom!("error") };
    // The rest of the input goes to the update that sets the foreign key.
    let input = list![map! { name: "a", number: 7 }];
    let updated = manage(&red, "players", input, dsl(relate(atom!("relate").into()))).unwrap();
    assert_eq!(texts(&updated, "players", "number"), [7.into()]);

    let with = |name: &str| {
        let lookup = (atom!("relate"), atom!("transfer"), atom!("active"));
        manage(&team(name), "players", list![map! { name: name }], dsl(relate(lookup.into())))
    };
    let moved = with("a").unwrap();
    assert_eq!(texts(&moved, "players", "active"), [false.into()]);
    assert!(with("b").unwrap_err().has_kind(ErrorKind::NotFound));

    // The join record is created by one action, and the destination is updated by `on_match`.
    create(League, "create", map! { name: "first" }).unwrap();
    let names = ["relate_and_update", "join", "read"].map(Value::atom);
    let lookup = Value::tuple(names.into_iter().chain([list![atom!("since")]]));
    let opts = dsl(kw! {
        on_lookup: lookup,
        on_match: atom!("update"),
        on_no_match: atom!("error"),
    });
    let input = list![map! { name: "first", level: 3, since: 2020 }];
    let updated = manage(&red, "leagues", input, opts).unwrap();
    assert_eq!(texts(&updated, "leagues", "level"), [3.into()]);
    let membership = &stored(Membership::resource())[0];
    assert_eq!((&membership["role"], &membership["since"]), (&"joined".into(), &2020.into()));
}

#[test]
fn join_records_can_be_updated_with_an_action() {
    let created = |level: i64| map! { name: format!("league {level}"), level: level };
    let create = ManageOpts::of_type(ManageType::Create);
    let red = manage(&team("red"), "leagues", list![created(1), created(2)], create).unwrap();
    let input = |level: i64| map! { name: format!("league {level}"), since: 1999, level: 9 };
    let opts = dsl(kw! {
        on_match: (atom!("update_join"), atom!("promote"), list![atom!("since")]),
        use_identities: [atom!("name")],
    });
    let updated = manage(&red, "leagues", list![input(1)], opts).unwrap();
    // What does not match is ignored, and what is missing stays.
    let mut levels = texts(&updated, "leagues", "level");
    levels.sort();
    assert_eq!(levels, [1, 2].map(Value::from));
    assert_eq!(stored_values(Membership::resource(), "role"), [Value::Nil, "promoted".into()]);
    assert_eq!(stored_values(Membership::resource(), "since"), [1999.into(), Value::Nil]);
}

#[test]
fn identities_and_their_priority() {
    let create = ManageOpts::of_type(ManageType::Create);
    let players = list![map! { name: "a", number: 1 }, map! { name: "b", number: 2 }];
    let red = manage(&team("red"), "players", players, create).unwrap();
    let update = |identities: &[&str], input: Map| {
        let identities: Vec<Atom> = identities.iter().map(|name| Atom::new(name)).collect();
        let opts = ManageOpts {
            on_match: OnMatch::Update,
            use_identities: Some(identities),
            ..Default::default()
        };
        manage(&red, "players", list![input], opts).unwrap();
        let mut players: Vec<(String, String)> = stored(Player::resource())
            .iter()
            .map(|player| (player["name"].to_string(), player["number"].to_string()))
            .collect();
        players.sort();
        players
    };
    let pairs = |pairs: [(&str, &str); 2]| pairs.map(|(a, b)| (a.to_owned(), b.to_owned()));
    let result = update(&["name"], map! { name: "a", number: 3 });
    assert_eq!(result, pairs([("a", "3"), ("b", "2")]));
    // The foreign key does not have to be repeated.
    let result = update(&["number"], map! { name: "c", number: 2 });
    assert_eq!(result, pairs([("a", "3"), ("c", "2")]));
}

#[test]
fn several_batches_are_managed_in_order() {
    let create = || ManageOpts::of_type(ManageType::Create);
    let with_order = |order: i64| ManageOpts { meta: map! { order: order }, ..create() };
    let changeset = Changeset::new(team("red"))
        .manage_relationship("players", list![map! { name: "second" }], with_order(2))
        .manage_relationship("leagues", list![map! { name: "third" }], with_order(3))
        .manage_relationship("players", list![map! { name: "first" }], with_order(1))
        .manage_relationship(
            "players",
            list![map! { name: "ignored" }],
            ManageOpts { ignore: true, ..create() },
        );
    seen();
    let opts = Opts::new().return_notifications(true);
    let (updated, notifications) = ash::update_returning_notifications(changeset, opts).unwrap();
    assert_eq!(texts(&updated, "players", "name"), values(["first", "second"]));
    assert_eq!(texts(&updated, "leagues", "name"), values(["third"]));
    assert_eq!(notifications.len(), 5);
    assert_eq!(stored_values(Player::resource(), "name"), values(["first", "second"]));
}

#[test]
fn upserts_manage_what_the_existing_record_has() {
    let upsert = |players: &[&str]| {
        let input: Vec<Map> = players.iter().map(|name| map! { name: *name }).collect();
        let opts = ManageOpts {
            use_identities: Some(vec![Atom::new("name")]),
            ..ManageOpts::of_type(ManageType::DirectControl)
        };
        let changeset = Changeset::for_create(Team, "upsert", map! { name: "red" }, ())
            .manage_relationship("players", input, opts);
        ash::create(changeset, ()).unwrap()
    };
    let first = upsert(&["a", "b"]);
    let second = upsert(&["b", "c"]);
    assert_eq!(first["id"], second["id"]);
    assert_eq!(texts(&second, "players", "name"), values(["b", "c"]));
    assert_eq!(stored_values(Player::resource(), "name"), values(["b", "c"]));
}

#[test]
fn failures_roll_everything_back() {
    let create = || ManageOpts::of_type(ManageType::Create);
    let players = || list![map! { name: "a" }, map! { name: () }];
    let changeset = Changeset::for_create(Team, "create", map! { name: "red" }, ())
        .manage_relationship("leagues", list![map! { name: "first" }], create())
        .manage_relationship("players", players(), create());
    seen();
    let error = ash::create(changeset, ()).unwrap_err();
    assert_eq!(error.errors()[0].path(), [Value::atom("players"), 1.into()]);
    for resource in [Team::resource(), Player::resource(), League::resource()] {
        assert!(stored(resource).is_empty(), "{resource:?}");
    }
    assert!(seen().is_empty());
    let red = team("red");
    assert!(manage(&red, "players", players(), create()).is_err());
    assert!(stored(Player::resource()).is_empty());
}
