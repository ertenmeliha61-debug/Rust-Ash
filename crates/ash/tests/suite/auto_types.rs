//! Calculations of type `:auto`, which take the type of their expression, and publications that
//! return them.

use ash::data_layer::{DataLayer, DlQuery, Feature};
use ash::notifier::pub_sub::{Broker, Payload, PubSub, publications};
use ash::prelude::*;
use ash::types::{self, AsType};
use std::cell::RefCell;

enum_type! { pub Priority { :low, :medium, :high, :critical } }
new_type! { pub WrappedString, subtype_of: :string, constraints: [max_length: 255] }
new_type! {
    pub Content, subtype_of: :union,
    constraints: [types: [
        text: [
            type: :map, constraints: [fields: [body: [type: :string]]],
            tag: :type, tag_value: :text,
        ],
        link: [
            type: :map, constraints: [fields: [url: [type: :string]]],
            tag: :type, tag_value: :link,
        ],
    ]]
}

domain! {
    AutoDomain;
    resources { allow_unregistered? true }
}
resource! {
    pub Address, domain: AutoDomain, embedded: true, name: "AutoTypes.Address";
    attributes {
        attribute :street, :string, public?: true
        attribute :city, :string, public?: true
    }
}
resource! {
    pub Metadata, domain: AutoDomain, embedded: true, name: "AutoTypes.Metadata";
    attributes {
        attribute :source, :string, public?: true
        attribute :version, :integer, public?: true
        attribute :address, Address, public?: true
    }
}
resource! {
    pub Tag, domain: AutoDomain, data_layer: Ets, name: "AutoTypes.Tag";
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :label, :string, public?: true
        attribute :score, :integer, public?: true
    }
    relationships { belongs_to :post, Post, public?: true }
    actions { defaults [:read, create: :*] }
}

/// Remembers what this thread broadcasts.
struct Messages;
thread_local! {
    static MESSAGES: RefCell<Vec<(String, Value)>> = const { RefCell::new(vec![]) };
}
impl Broker for Messages {
    fn broadcast(&self, topic: &str, _event: &str, payload: Payload, _dispatcher: Option<Atom>) {
        let value = payload.value().cloned().expect("every publication has a transform");
        MESSAGES.with_borrow_mut(|messages| messages.push((topic.to_owned(), value)));
    }
}

resource! {
    pub Post, domain: AutoDomain, data_layer: Ets, notifiers: [PubSub], name: "AutoTypes.Post";
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :body, :string, public?: true
        attribute :score, :integer, public?: true
        attribute :rating, :float, public?: true
        attribute :active, :boolean, public?: true
        attribute :amount, :decimal, public?: true
        attribute :slug, :ci_string, public?: true
        attribute :published_at, :utc_datetime_usec, public?: true
        attribute :priority, Priority, public?: true
        attribute :metadata, Metadata, public?: true
        attribute :content, Content, public?: true
        attribute :short_title, WrappedString, public?: true
        attribute :all_metadata, {:array, Metadata}, public?: true
        attribute :all_priorities, {:array, Priority}, public?: true
        attribute :tags_list, {:array, :string}, public?: true
    }
    relationships {
        has_many :tags, Tag
        belongs_to :parent, Post, public?: true
    }
    calculations {
        calculate :title_calc, :auto, expr(title)
        calculate :score_calc, :auto, expr(score)
        calculate :rating_calc, :auto, expr(rating)
        calculate :active_calc, :auto, expr(active)
        calculate :id_calc, :auto, expr(id)
        calculate :amount_calc, :auto, expr(amount)
        calculate :slug_calc, :auto, expr(slug)
        calculate :published_at_calc, :auto, expr(published_at)
        calculate :priority_calc, :auto, expr(priority)
        calculate :metadata_calc, :auto, expr(metadata)
        calculate :content_calc, :auto, expr(content)
        calculate :short_title_calc, :auto, expr(short_title)
        calculate :all_metadata_calc, :auto, expr(all_metadata)
        calculate :all_priorities_calc, :auto, expr(all_priorities)
        calculate :tags_list_calc, :auto, expr(tags_list)

        calculate :full_text, :auto, expr(title <> " " <> body)
        calculate :is_active, :auto, expr(active == true)
        calculate :conditional_title, :auto,
            expr(if is_nil(body) { title } else { title <> ": " <> body })
        calculate :score_plus_one, :auto, expr(score + 1)
        calculate :typed_score, :auto, expr(type(score, :integer))
        calculate :card, :auto, expr(%{title: title, score: score, active: active})

        calculate :has_tags, :auto, expr(exists(tags, true))
        calculate :tag_count, :auto, expr(count(tags))
        calculate :first_tag_label, :auto, expr(first(tags, field: :label))
        calculate :max_tag_score, :auto, expr(max(tags, field: :score))
        calculate :min_tag_score, :auto, expr(min(tags, field: :score))
        calculate :sum_tag_score, :auto, expr(sum(tags, field: :score))
        calculate :tag_labels, :auto, expr(list(tags, field: :label))

        calculate :parent_title, :auto, expr(parent.title)
        calculate :parent_priority, :auto, expr(parent.priority)
        calculate :score_calc_copy, :auto, expr(score_calc)
        calculate :address, Address, expr(metadata[:address])
        calculate :home, :auto, expr(^home())
    }
    pub_sub {
        module Messages
        prefix "post"
        publish :create, "title", transform: :conditional_title
        publish :create, "active", transform: :is_active
        publish :create, "score", transform: :score_plus_one
        publish :create, "tag_count", transform: :tag_count
        publish :create, "tags_list", transform: :tags_list_calc
        publish :create, "card", transform: :card
        publish :create, "priority", transform: :priority_calc
        publish :create, "metadata", transform: :metadata_calc
        publish :create, "address", transform: :address
        publish :create, "content", transform: :content_calc
        publish :create, "short_title", transform: :short_title_calc
        publish :create, "all_metadata", transform: :all_metadata_calc
        publish :create, "all_priorities", transform: :all_priorities_calc
        publish :create, "amount", transform: :amount_calc
        publish :create, "id", transform: :id_calc
        publish :create, "published_at", transform: :published_at_calc
        publish :create, "slug", transform: :slug_calc
        publish :create, "explicit", transform: :title_calc, returns: :integer
    }
    actions { defaults [:read, create: :*] }
}

fn home() -> Record {
    Record::build(Address::resource(), map! { street: "Elm Street", city: "Springwood" })
}
fn post(input: Map) -> Record {
    ash::create_input(Post, input, ()).unwrap()
}
fn decimal(text: &str) -> Value {
    ash::value::decimal::parse(text).unwrap().into()
}
fn full() -> Map {
    let address = map! { street: "1 Main", city: "NYC" };
    let metadata = map! { source: "web", version: 3, address: address };
    map! {
        title: "Hello",
        body: "World",
        score: 42,
        rating: 4.5,
        active: true,
        amount: "99.5",
        slug: "My-Slug",
        published_at: "2026-01-01T00:00:00.000001Z",
        priority: "high",
        metadata: metadata.clone(),
        content: map! { type: "text", body: "hello" },
        short_title: "brief",
        all_metadata: list![metadata],
        all_priorities: list!["high", "low"],
        tags_list: list!["elixir", "ash"],
    }
}

/// The type of every calculation is found, and the loaded value has it.
#[test]
fn types_and_values() {
    let parent = post(map! { title: "Parent", priority: "critical" });
    let post = post(full().with("parent_id", parent["id"].clone()));
    for (label, score) in [("a", 1), ("b", 3)] {
        let input = map! { label: label, score: score, post_id: post["id"].clone() };
        ash::create_input(Tag, input, ()).unwrap();
    }
    let field = |name: &str| post[name].clone();
    let card = map! { title: "Hello", score: 42, active: true };
    let cases: Vec<(&str, TypeRef, Value)> = vec![
        ("title_calc", "string".into(), "Hello".into()),
        ("score_calc", "integer".into(), 42.into()),
        ("rating_calc", "float".into(), 4.5.into()),
        ("active_calc", "boolean".into(), true.into()),
        ("id_calc", "uuid".into(), field("id")),
        ("amount_calc", "decimal".into(), decimal("99.5")),
        ("slug_calc", "ci_string".into(), field("slug")),
        ("published_at_calc", "utc_datetime_usec".into(), field("published_at")),
        ("priority_calc", Priority::type_ref(), Value::atom("high")),
        ("metadata_calc", Metadata::type_ref(), field("metadata")),
        ("content_calc", Content::type_ref(), field("content")),
        ("short_title_calc", WrappedString::type_ref(), "brief".into()),
        ("all_metadata_calc", TypeRef::array(Metadata::type_ref()), field("all_metadata")),
        ("all_priorities_calc", TypeRef::array(Priority::type_ref()), field("all_priorities")),
        ("tags_list_calc", TypeRef::array("string"), list!["elixir", "ash"]),
        ("full_text", "string".into(), "Hello World".into()),
        ("is_active", "boolean".into(), true.into()),
        ("conditional_title", "string".into(), "Hello: World".into()),
        ("score_plus_one", "integer".into(), 43.into()),
        ("typed_score", "integer".into(), 42.into()),
        ("card", "map".into(), card.into()),
        ("has_tags", "boolean".into(), true.into()),
        ("tag_count", "integer".into(), 2.into()),
        ("first_tag_label", "string".into(), Value::Nil),
        ("max_tag_score", "integer".into(), 3.into()),
        ("min_tag_score", "integer".into(), 1.into()),
        ("sum_tag_score", "integer".into(), 4.into()),
        ("tag_labels", TypeRef::array("string"), Value::Nil),
        ("parent_title", "string".into(), "Parent".into()),
        ("parent_priority", Priority::type_ref(), Value::atom("critical")),
        ("score_calc_copy", "integer".into(), 42.into()),
        ("home", Address::type_ref(), home().into()),
    ];
    let names: Vec<&str> = cases.iter().map(|(name, _, _)| *name).collect();
    let loaded = ash::load(post.clone(), names, ()).unwrap();
    for (name, type_, expected) in cases {
        let calculation = Post::resource().calculation(name).unwrap();
        assert_eq!(calculation.type_, type_, "{name}");
        let value = &loaded[name];
        // The order of the tags is random.
        match name {
            "first_tag_label" => assert!(["a".into(), "b".into()].contains(value), "{value:?}"),
            "tag_labels" => assert_eq!(value.as_list().unwrap().len(), 2),
            _ => {
                let equal = types::equal(&type_, value, &expected, &calculation.constraints);
                assert!(equal, "{name}: {value:?} is not {expected:?}");
            }
        }
    }
    let without_body = self::post(map! { title: "Only" });
    let loaded = ash::load(without_body, "conditional_title", ()).unwrap();
    assert_eq!(loaded["conditional_title"], "Only".into());
}

mod cycles {
    use super::*;

    resource! {
        pub Chicken, domain: AutoDomain, data_layer: Ets, name: "AutoTypes.Chicken";
        attributes { uuid_primary_key :id }
        relationships { belongs_to :egg, Egg }
        calculations { calculate :origin, :auto, expr(egg.origin) }
    }
    resource! {
        pub Egg, domain: AutoDomain, data_layer: Ets, name: "AutoTypes.Egg";
        attributes { uuid_primary_key :id }
        relationships { belongs_to :chicken, Chicken }
        calculations { calculate :origin, :auto, expr(chicken.origin) }
    }

    #[test]
    fn between_resources_are_reported() {
        for resource in [Chicken::resource(), Egg::resource()] {
            let error = resource.verify().unwrap_err().to_string();
            assert!(error.contains("Circular dependency detected"), "{error}");
            assert!(error.contains("Chicken.origin") && error.contains("Egg.origin"), "{error}");
        }
    }
}

#[test]
fn constraints_of_the_expression_are_kept() {
    let constraints = |name: &str| Post::resource().calculation(name).unwrap().constraints.clone();
    let card = constraints("card");
    let fields = card.get_keyword("fields").unwrap();
    let names: Vec<Atom> = fields.keys().collect();
    assert_eq!(names, [atom!("active"), atom!("score"), atom!("title")]);
    for (name, type_) in [("title", "string"), ("score", "integer"), ("active", "boolean")] {
        let field = fields.get_keyword(name).unwrap();
        assert_eq!(field.fetch("type"), Value::from(TypeRef::from(type_)));
    }
    assert_eq!(constraints("short_title_calc").get_int("max_length"), Some(255));
}

#[test]
fn publications_return_the_type_of_their_calculation() {
    let publications = publications(Post::resource());
    let returns = |topic: &str| {
        let found = publications.iter().find(|p| format!("{:?}", p.topic).contains(topic));
        found.unwrap_or_else(|| panic!("no publication for {topic}")).returns.clone().unwrap()
    };
    for (topic, type_) in [
        ("\"title\"", TypeRef::from("string")),
        ("\"active\"", "boolean".into()),
        ("\"score\"", "integer".into()),
        ("\"tag_count\"", "integer".into()),
        ("\"tags_list\"", TypeRef::array("string")),
        ("\"card\"", "map".into()),
        ("\"priority\"", Priority::type_ref()),
        ("\"metadata\"", Metadata::type_ref()),
        ("\"address\"", Address::type_ref()),
        ("\"content\"", Content::type_ref()),
        ("\"short_title\"", WrappedString::type_ref()),
        ("\"all_metadata\"", TypeRef::array(Metadata::type_ref())),
        ("\"all_priorities\"", TypeRef::array(Priority::type_ref())),
        ("\"amount\"", "decimal".into()),
        ("\"id\"", "uuid".into()),
        ("\"published_at\"", "utc_datetime_usec".into()),
        ("\"slug\"", "ci_string".into()),
        ("\"explicit\"", "integer".into()),
    ] {
        assert_eq!(returns(topic), type_, "{topic}");
    }
    let card = publications.iter().find(|p| format!("{:?}", p.topic).contains("\"card\""));
    assert!(card.unwrap().constraints.get_keyword("fields").unwrap().has_key("score"));
    assert!(ash::notifier::pub_sub::publications(Tag::resource()).is_empty());
}

#[test]
fn calculated_values_are_broadcast() {
    let post = post(full());
    let messages = MESSAGES.take();
    let sent = |topic: &str| {
        let topic = format!("post:{topic}");
        messages.iter().find(|(sent, _)| *sent == topic).map(|(_, value)| value.clone()).unwrap()
    };
    assert_eq!(sent("title"), "Hello: World".into());
    assert_eq!(sent("active"), true.into());
    assert_eq!(sent("score"), 43.into());
    assert_eq!(sent("tag_count"), 0.into());
    assert_eq!(sent("tags_list"), list!["elixir", "ash"]);
    assert_eq!(sent("card"), map! { title: "Hello", score: 42, active: true }.into());
    assert_eq!(sent("priority"), Value::atom("high"));
    assert_eq!(sent("metadata").field("address").field("city"), "NYC".into());
    assert_eq!(sent("address").field("street"), "1 Main".into());
    assert_eq!(sent("content").as_union().unwrap().type_name, atom!("text"));
    assert_eq!(sent("content").field("value").field("body"), "hello".into());
    assert_eq!(sent("short_title"), "brief".into());
    assert_eq!(sent("all_priorities"), list![atom!("high"), atom!("low")]);
    assert_eq!(sent("amount"), decimal("99.5"));
    assert_eq!(sent("id"), post["id"]);
    assert_eq!(sent("slug").as_str(), Some("My-Slug"));

    self::post(map! { title: "Only" });
    let messages = MESSAGES.take();
    assert!(messages.contains(&("post:title".into(), "Only".into())));
}

/// Does not support any expression in filters.
struct Minimal;
impl DataLayer for Minimal {
    fn name(&self) -> Atom {
        atom!("AutoTypes.Minimal")
    }
    fn can(&self, _: Resource, feature: Feature<'_>) -> bool {
        matches!(feature, Feature::Read | Feature::NestedExpressions)
    }
    fn resource_to_query(&self, _: Resource, _: Option<Domain>) -> DlQuery {
        unreachable!("nothing is read")
    }
}
resource! {
    pub MinimalPost, domain: AutoDomain, data_layer: Minimal, name: "AutoTypes.MinimalPost";
    attributes {
        uuid_primary_key :id
        attribute :score, :integer, public?: true
    }
    calculations { calculate :is_score_nil, :auto, expr(is_nil(score)) }
    actions { defaults [:read] }
}

#[test]
fn types_do_not_depend_on_the_data_layer() {
    let calculation = MinimalPost::resource().calculation("is_score_nil").unwrap();
    assert_eq!(calculation.type_, TypeRef::from("boolean"));
}
