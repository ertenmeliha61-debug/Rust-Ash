//! Loading through attributes, calculations and aggregates.

use super::*;
use crate::support::{assert_error, id};

domain! { pub RelValueDomain; resources { allow_unregistered? true } }

resource! {
    pub RelBio, embedded: true, authorizers: [PolicyAuthorizer];
    attributes {
        attribute :first_name, :string, public?: true
        attribute :last_name, :string, public?: true
        attribute :type, :string { allow_nil? false  default "bio" }
        attribute :forbidden_field, :string, public?: true
    }
    calculations {
        calculate :full_name, :string, expr(first_name <> " " <> last_name), public?: true
        calculate :forbidden_name, :string, expr(first_name <> " " <> last_name), public?: true
    }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy :* { authorize_if always() }
        field_policy :forbidden_field { forbid_if always() }
        field_policy :forbidden_name { forbid_if always() }
    }
}
resource! {
    pub RelOtherBio, embedded: true, authorizers: [PolicyAuthorizer];
    attributes {
        attribute :first_name, :string, public?: true
        attribute :last_name, :string, public?: true
        attribute :type, :string { allow_nil? false  default "other_kind_of_bio" }
    }
    calculations {
        calculate :full_name, :string, expr(first_name <> " " <> last_name), public?: true
        calculate :forbidden_name, :string, expr(first_name <> " " <> last_name), public?: true
    }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy :* { authorize_if always() }
        field_policy :forbidden_name { forbid_if always() }
    }
}
ash::new_type! {
    pub RelBioUnion, subtype_of: :union, constraints: [types: [
        bio: [type: RelBio, tag: :type, tag_value: "bio"],
        other_kind_of_bio: [type: RelOtherBio, tag: :type, tag_value: "other_kind_of_bio"]
    ]]
}
resource! {
    pub RelValueAuthor, domain: RelValueDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :bio, RelBio, public?: true
        attribute :bio_union, RelBioUnion, public?: true
    }
    calculations { calculate :bio_union_calc, RelBioUnion, expr(bio_union), public?: true }
    aggregates { count :posts_count, :posts }
    relationships { has_many :posts, RelValuePost, destination_attribute: :author_id, public?: true }
}
resource! {
    pub RelValuePost, domain: RelValueDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
    aggregates {
        first :author_bio, :author, :bio, public?: true
        list :author_bios, :author, :bio, public?: true
    }
    relationships { belongs_to :author, RelValueAuthor, public?: true }
}

fn donald() -> Map {
    map! { first_name: "donald", last_name: "duck" }
}
fn author(input: Map) -> Record {
    create(RelValueAuthor::resource(), input.merge(map! { name: "zerg" }))
}
fn read_authorized(query: Query) -> Vec<Record> {
    ash::read(query, opts! { authorize: true, actor: map! { name: "zerg" } })
        .unwrap()
        .into_records()
}

#[test]
fn attributes() {
    author(map! { bio: donald() });
    let query = RelValueAuthor::query().load(("bio", "full_name"));
    assert_eq!(read(query.clone())[0]["bio"].field("full_name"), "donald duck".into());
    author(map! {});
    let bios: Vec<Record> = read(query.filter(expr!(is_nil(bio))));
    assert!(bios[0]["bio"].is_nil());
}

#[test]
fn unions() {
    for type_ in ["bio", "other_kind_of_bio"] {
        author(map! { bio_union: donald().merge(map! { type: type_ }) });
    }
    let full_name = || LoadStatement::from("full_name");
    let every = LoadStatement::from([("*", full_name())]);
    let each = LoadStatement::from([("bio", full_name()), ("other_kind_of_bio", full_name())]);
    for load in [every, each] {
        let authors = read(RelValueAuthor::query().load(("bio_union", load)));
        assert_eq!(authors.len(), 2);
        for author in authors {
            let bio = author["bio_union"].field("value");
            assert_eq!(bio.field("full_name"), "donald duck".into());
        }
    }
    let names = LoadStatement::from(["full_name", "forbidden_name"]);
    let load = (map! {}, LoadStatement::from([("*", names)]));
    let authors = read_authorized(RelValueAuthor::query().load(("bio_union_calc", load)));
    assert_eq!(authors.len(), 2);
    for author in authors {
        let bio = author["bio_union_calc"].field("value");
        assert_eq!(bio.field("full_name"), "donald duck".into());
        assert!(bio.field("forbidden_name").is_forbidden_field());
        if bio.field("type") == "bio".into() {
            assert!(bio.field("forbidden_field").is_forbidden_field());
        }
    }
}

#[test]
fn aggregates() {
    let author = author(map! { bio: donald() });
    let post = create(RelValuePost::resource(), map! { author_id: id(&author) });
    assert_eq!(load(&post, "author_bio")["author_bio"].field("first_name"), "donald".into());

    let load = LoadStatement::from([("author_bio", "full_name"), ("author_bios", "full_name")]);
    let nested = read(RelValueAuthor::query().load(("posts", load.clone())));
    for post in [
        read(RelValuePost::query().load(load.clone())).remove(0),
        super::load(&post, load.clone()),
        nested[0].related_list("posts").remove(0),
    ] {
        assert_eq!(post["author_bio"].field("full_name"), "donald duck".into());
        let bios = post["author_bios"].as_list().unwrap();
        assert_eq!(bios.len(), 1);
        assert_eq!(bios[0].field("full_name"), "donald duck".into());
    }

    let forbidden = LoadStatement::from([("author_bio", "forbidden_name")]);
    let post = read_authorized(RelValuePost::query().load(forbidden)).remove(0);
    assert!(post["author_bio"].field("forbidden_name").is_forbidden_field());

    let query = RelValueAuthor::query().load(("posts_count", "full_name"));
    assert_error(ash::read(query, ()), "is not a valid load");
}
