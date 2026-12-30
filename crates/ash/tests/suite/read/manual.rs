//! Manual reads.

use crate::support::{see, seen};
use ash::data_layer::DlQuery;
use ash::page::PageOpts;
use ash::prelude::*;
use ash::resource::manual::{ManualRead, ManualReadResult};

domain! { pub ManualReadDomain; resources { allow_unregistered? true } }

/// Never finds anything, and says when it is asked to load relationships.
struct Nothing;
impl ManualRead for Nothing {
    fn read(&self, _: &Query, _: DlQuery, _: &Context) -> Result<ManualReadResult> {
        Ok(vec![Record::build(ManualAuthor::resource(), map! { id: ash::uuid::generate() })].into())
    }
    fn load_relationships(
        &self,
        _: &Query,
        records: Vec<Record>,
        _: &Context,
        _: bool,
    ) -> Option<Result<ManualReadResult>> {
        see("loading relationships");
        Some(Ok(records.into()))
    }
}
resource! {
    pub ManualAuthor, domain: ManualReadDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [create: :*]
        read :read {
            primary? true
            manual Nothing
            pagination offset?: true, required?: false
        }
        read :all
    }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships {
        has_one :self, ManualAuthor, source_attribute: :id, destination_attribute: :id
    }
}
fn posts(query: &Query) -> Result<ManualReadResult> {
    let post = |(id, name): (&str, &str)| {
        Record::build(ManualPost::resource(), map! { id: id, name: name })
    };
    let posts = [
        ("0a71151f-173c-40e9-b3b1-e3f29c49483f", "post1"),
        ("4137893e-b28f-445e-9b63-e394953942e2", "post2"),
    ];
    let records = query.apply_to(posts.map(post).to_vec(), ())?;
    let counts = query.page.as_ref().is_some_and(|page| page.count == Some(true));
    Ok(ManualReadResult { records, full_count: counts.then_some(2) })
}
resource! {
    pub ManualPost, domain: ManualReadDomain;
    actions {
        read :read {
            primary? true
            manual |query, _, _| posts(query)
            pagination offset?: true, required?: false
        }
    }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
}
fn names(records: &[Record]) -> Value {
    records.iter().map(|record| record.value("name")).collect()
}

#[test]
fn relationships_can_be_loaded_manually() {
    ash::create_input(ManualAuthor::resource(), map! { name: "name" }, ()).unwrap();
    let authors = ash::read(ManualAuthor::query().load("self"), ()).unwrap();
    assert_eq!(authors.len(), 1);
    assert!(authors[0]["self"].is_not_loaded());
    assert_eq!(seen(), ["loading relationships"]);
    let authors = ash::read(ManualAuthor::query(), opts! { action: "all" }).unwrap();
    assert_eq!(names(&authors), list!["name"]);
}

#[test]
fn queries_can_be_applied() {
    let read = |query: Query| names(&ash::read(query, ()).unwrap());
    assert_eq!(read(ManualPost::query()), list!["post1", "post2"]);
    assert_eq!(read(ManualPost::query().limit(1)), list!["post1"]);
    assert_eq!(read(ManualPost::query().filter(expr!(name == "post2"))), list!["post2"]);
}

#[test]
fn counts_are_up_to_the_action() {
    for (count, expected) in [(true, Some(2)), (false, None)] {
        let page = PageOpts::new().limit(1).count(count);
        let page = ash::read(ManualPost::query().page(page), ()).unwrap().into_page().unwrap();
        assert_eq!((names(&page), page.count, page.more), (list!["post1"], expected, true));
    }
}
