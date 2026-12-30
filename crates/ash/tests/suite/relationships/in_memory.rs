//! Relationships in a data layer without lateral joins: limits, offsets and pages of the records
//! of each source record are applied in memory.

use super::*;
use crate::support::{id, start_mnesia};
use ash::data_layer::mnesia::Mnesia;
use ash::page::{Page, PageOpts, PageRequest, PageType};
use ash::sort::SortOrder;

domain! { pub RelMemoryDomain; resources { allow_unregistered? true } }

resource! {
    pub RelMemoryAuthor, domain: RelMemoryDomain, data_layer: Mnesia;
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships {
        has_many :posts, RelMemoryPost, destination_attribute: :author_id, public?: true
        has_many :top_posts, RelMemoryPost {
            destination_attribute :author_id
            sort position: :desc
            limit 2
        }
        has_one :second_post, RelMemoryPost {
            destination_attribute :author_id
            sort position: :asc
            offset 1
        }
        has_many :same_name, RelMemoryPost {
            no_attributes? true
            filter expr(title == parent(name) and author_id == parent(id))
        }
        has_many :later_posts, RelMemoryPost {
            destination_attribute :author_id
            filter expr(title > parent(name))
        }
        has_many :author_tags, RelMemoryAuthorTag, destination_attribute: :author_id
        has_many :tags_through, RelMemoryTag { through [:author_tags, :tag]  sort name: :asc }
        many_to_many :tags, RelMemoryTag {
            public? true
            through RelMemoryAuthorTag
            source_attribute_on_join_resource :author_id
            destination_attribute_on_join_resource :tag_id
        }
        many_to_many :tags_after_name, RelMemoryTag {
            through RelMemoryAuthorTag
            join_relationship :tags_join_assoc
            source_attribute_on_join_resource :author_id
            destination_attribute_on_join_resource :tag_id
            filter expr(name > "tag " <> parent(name))
        }
    }
}
resource! {
    pub RelMemoryPost, domain: RelMemoryDomain, data_layer: Mnesia;
    actions {
        default_accept :*
        defaults [create: :*]
        read :read { primary? true  pagination keyset?: true, offset?: true, required?: false }
        read :keyset { pagination keyset?: true, required?: false }
    }
    attributes {
        uuid_primary_key :id
        attribute :author_id, :uuid, public?: true
        attribute :title, :string, public?: true
        attribute :position, :integer, public?: true
    }
}
resource! {
    pub RelMemoryTag, domain: RelMemoryDomain, data_layer: Mnesia;
    actions {
        default_accept :*
        defaults [create: :*]
        read :read { primary? true  pagination keyset?: true, offset?: true, required?: false }
        read :keyset { pagination keyset?: true, required?: false }
    }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
}
resource! {
    pub RelMemoryAuthorTag, domain: RelMemoryDomain, data_layer: Mnesia;
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        attribute :author_id, :uuid, primary_key?: true, allow_nil?: false, public?: true
    }
    relationships {
        belongs_to :tag, RelMemoryTag, primary_key?: true, allow_nil?: false, public?: true
    }
}

/// Two authors. The first one has the posts and tags 1 to 5, the second one 4 to 6. The store has to
/// be kept while they are used.
fn authors() -> (Vec<Record>, impl Drop) {
    let store = start_mnesia(&[
        RelMemoryAuthor::resource(),
        RelMemoryPost::resource(),
        RelMemoryTag::resource(),
        RelMemoryAuthorTag::resource(),
    ]);
    let tags: Vec<Record> = (1..=6)
        .map(|i| create(RelMemoryTag::resource(), map! { name: format!("tag {i}") }))
        .collect();
    let author = |name: &str, positions: std::ops::RangeInclusive<i64>| {
        let author = create(RelMemoryAuthor::resource(), map! { name: name });
        for position in positions {
            let title = format!("{position}");
            let input = map! { author_id: id(&author), title: title, position: position };
            create(RelMemoryPost::resource(), input);
            let tag = id(&tags[position as usize - 1]);
            create(RelMemoryAuthorTag::resource(), map! { author_id: id(&author), tag_id: tag });
        }
        author
    };
    (vec![author("3", 1..=5), author("5", 4..=6)], store)
}
fn load_on(authors: &[Record], load: impl Into<LoadStatement>) -> Vec<Record> {
    ash::load(authors.to_vec(), load, ()).unwrap()
}
fn page<'a>(record: &'a Record, relationship: &str) -> &'a Page {
    match &record[relationship] {
        Value::Opaque(opaque) => opaque.downcast_ref::<Page>().expect("a page"),
        value => panic!("expected a page, got {value:?}"),
    }
}
fn posts() -> Query {
    RelMemoryPost::query().sort("position")
}
fn options(limit: usize) -> PageOpts {
    PageOpts::new().limit(limit)
}
fn tags() -> Query {
    RelMemoryTag::query().sort("name")
}

#[test]
fn limits_and_offsets() {
    let (authors, _store) = authors();
    let titles = |relationship: &str, query: Option<Query>| -> [Value; 2] {
        let load = match query {
            Some(query) => LoadStatement::from((relationship, query)),
            None => relationship.into(),
        };
        let authors = load_on(&authors, load);
        [0, 1].map(|index| values(&authors[index].related_list(relationship), "title"))
    };
    assert_eq!(titles("top_posts", None), [list!["5", "4"], list!["6", "5"]]);
    let one = titles("top_posts", Some(RelMemoryPost::query().limit(1)));
    assert_eq!(one, [list!["5"], list!["6"]]);
    let some = titles("posts", Some(posts().limit(2).offset(1)));
    assert_eq!(some, [list!["2", "3"], list!["5", "6"]]);
    assert_eq!(titles("same_name", None), [list!["3"], list!["5"]]);
    let seconds = load_on(&authors, "second_post");
    assert_eq!(values(&seconds, "second_post").as_list().unwrap()[0].field("title"), "2".into());
    assert_eq!(seconds[1]["second_post"].field("title"), "5".into());

    let named = load_on(&authors, ("tags", tags().limit(2).offset(1)));
    assert_eq!(values(&named[0].related_list("tags"), "name"), list!["tag 2", "tag 3"]);
    assert_eq!(values(&named[1].related_list("tags"), "name"), list!["tag 5", "tag 6"]);
}

#[test]
fn parent_in_filters() {
    let (authors, _store) = authors();
    let authors = load_on(&authors, ["later_posts", "tags_after_name"]);
    assert_eq!(related(&authors[0], "later_posts", "title"), list!["4", "5"]);
    assert_eq!(related(&authors[1], "later_posts", "title"), list!["6"]);
    assert_eq!(related(&authors[0], "tags_after_name", "name"), list!["tag 4", "tag 5"]);
    assert_eq!(related(&authors[1], "tags_after_name", "name"), list!["tag 6"]);
}

#[test]
fn pages() {
    let (authors, _store) = authors();
    let titles = |page: &Page, field: &str| values(&page.results, field);
    for (relationship, field, query) in [("posts", "title", posts()), ("tags", "name", tags())] {
        let name = |numbers: &[i64]| -> Value {
            let prefix = if field == "name" { "tag " } else { "" };
            numbers.iter().map(|number| format!("{prefix}{number}")).collect()
        };
        for action in ["read", "keyset"] {
            let query = query.clone().for_read(action, (), ());
            let options = options(2).count(true);
            let loaded = load_on(&authors, (relationship, query.clone().page(options.clone())));
            let (first, second) = (page(&loaded[0], relationship), page(&loaded[1], relationship));
            let type_ = if action == "read" { PageType::Offset } else { PageType::Keyset };
            assert_eq!((first.type_, second.type_), (type_, type_));
            assert_eq!((titles(first, field), first.more), (name(&[1, 2]), true));
            assert_eq!((titles(second, field), second.more), (name(&[4, 5]), true));
            assert_eq!((first.count, second.count), (Some(5), Some(3)));

            let next = ash::page(first, PageRequest::Next).unwrap();
            assert_eq!((titles(&next, field), next.more), (name(&[3, 4]), true), "{action}");
            let last = ash::page(second, PageRequest::Next).unwrap();
            assert_eq!((titles(&last, field), last.more), (name(&[6]), false), "{action}");
            let previous = ash::page(&next, PageRequest::Prev).unwrap();
            assert_eq!(titles(&previous, field), name(&[1, 2]), "{action}");

            // The page can also be asked for with a keyset.
            let keyset = Page::keyset_of(&first[1]).unwrap().to_owned();
            let after = query.clone().page(options.clone().after(keyset.clone()));
            let loaded = load_on(&authors, (relationship, after));
            assert_eq!(titles(page(&loaded[0], relationship), field), name(&[3, 4]), "{action}");
            assert_eq!(titles(page(&loaded[1], relationship), field), name(&[4, 5]), "{action}");
            let before = query.clone().page(options.clone().before(keyset));
            let loaded = load_on(&authors, (relationship, before));
            assert_eq!(titles(page(&loaded[0], relationship), field), name(&[1]), "{action}");
        }
    }
    let later = load_on(&authors, ("later_posts", posts().page(options(1))));
    let next = ash::page(page(&later[0], "later_posts"), PageRequest::Next).unwrap();
    assert_eq!((titles(&next, "title"), next.more), (list!["5"], false));

    // The limit of the relationship or its query says which records there are to page through.
    let of_top = load_on(&authors, ("top_posts", RelMemoryPost::query().page(options(3))));
    assert_eq!(titles(page(&of_top[0], "top_posts"), "title"), list!["5", "4"]);
    let limited = tags().offset(1).limit(3).page(options(2));
    let limited = load_on(&authors, ("tags", limited));
    let first = page(&limited[0], "tags");
    assert_eq!((titles(first, "name"), first.more), (list!["tag 2", "tag 3"], true));
    let next = ash::page(first, PageRequest::Next).unwrap();
    assert_eq!((titles(&next, "name"), next.more), (list!["tag 4"], false));

    let descending = RelMemoryPost::query().sort([("position", SortOrder::Desc)]);
    let page_ = PageOpts::new().limit(2).offset(1);
    let loaded = load_on(&authors, ("posts", descending.page(page_)));
    assert_eq!(titles(page(&loaded[0], "posts"), "title"), list!["4", "3"]);
}

#[test]
fn through_paths() {
    let (authors, _store) = authors();
    let authors = load_on(&authors, "tags_through");
    let names = |author: &Record| values(&author.related_list("tags_through"), "name");
    assert_eq!(names(&authors[0]), list!["tag 1", "tag 2", "tag 3", "tag 4", "tag 5"]);
    assert_eq!(names(&authors[1]), list!["tag 4", "tag 5", "tag 6"]);

    let load = |query: Query| load_on(&authors, ("tags_through", query));
    let limited = load(RelMemoryTag::query().filter(expr!(name != "tag 4")).limit(2).offset(1));
    assert_eq!(names(&limited[0]), list!["tag 2", "tag 3"]);
    assert_eq!(names(&limited[1]), list!["tag 6"]);
    let paged = load(RelMemoryTag::query().page(options(2).count(true)));
    let first = page(&paged[1], "tags_through");
    assert_eq!(values(&first.results, "name"), list!["tag 4", "tag 5"]);
    assert_eq!((first.count, first.more), (Some(3), true));
    let next = ash::page(first, PageRequest::Next).unwrap();
    assert_eq!((values(&next.results, "name"), next.more), (list!["tag 6"], false));
}
