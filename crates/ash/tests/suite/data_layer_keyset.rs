//! Tests of keyset pagination that is done by the data layer.

use ash::data_layer::{self, DataLayer, DlQuery, DlResult, Feature};
use ash::filter::Filter;
use ash::page::{Page, PageOpts};
use ash::prelude::*;
use ash::sort::Sort;

/// Returns a single record, with a made up cursor.
struct Cursors {
    by_default: bool,
    supported: bool,
}
impl DataLayer for Cursors {
    fn name(&self) -> Atom {
        atom!("Cursors")
    }
    fn can(&self, _: Resource, feature: Feature<'_>) -> bool {
        match feature {
            Feature::Keyset => self.supported,
            Feature::Read | Feature::Create | Feature::Limit | Feature::Filter => true,
            Feature::BooleanFilter | Feature::Sort | Feature::SortType(_) => true,
            Feature::FilterOperator(_) | Feature::FilterFunction(_) => true,
            _ => false,
        }
    }
    fn data_layer_keyset_by_default(&self) -> bool {
        self.by_default
    }
    fn resource_to_query(&self, _: Resource, _: Option<Domain>) -> DlQuery {
        DlQuery::new(Map::new())
    }
    fn set_context(&self, _: Resource, _: DlQuery, context: &Map) -> DlResult<DlQuery> {
        Ok(DlQuery::new(context.clone()))
    }
    fn limit(&self, query: DlQuery, limit: usize, _: Resource) -> DlResult<DlQuery> {
        let context: Map = query.take();
        Ok(DlQuery::new(context.with("limit", limit)))
    }
    fn sort(&self, query: DlQuery, _: &Sort, _: Resource) -> DlResult<DlQuery> {
        Ok(query)
    }
    fn filter(&self, query: DlQuery, _: &Filter, _: Resource) -> DlResult<DlQuery> {
        Ok(query)
    }
    fn run_query(&self, query: DlQuery, resource: Resource) -> DlResult<Vec<Record>> {
        let context: Map = query.take();
        let path = ["data_layer", "keyset_opts", "after"].map(Value::atom);
        let after = Value::from(&context).get_path(&path);
        let (name, cursor) = match after.as_str() {
            Some("page1-cursor") => ("record-1", Some("page2-cursor")),
            Some("page2-cursor") => ("record-2", None),
            _ if context.get_atom("reverse").is_some() => ("record-3", Some("reversed-cursor")),
            _ => ("record-0", Some("page1-cursor")),
        };
        let id = ash::uuid::generate();
        let mut record = Record::build(resource, map! { id: id, name: name });
        if self.supported {
            record.put_metadata("keyset", cursor);
        }
        record.put_metadata("limit", context.get_atom("limit").cloned());
        Ok(vec![record])
    }
}
static BY_DEFAULT: Cursors = Cursors { by_default: true, supported: true };
static ON_REQUEST: Cursors = Cursors { by_default: false, supported: true };
static UNSUPPORTED: Cursors = Cursors { by_default: false, supported: false };

domain! {
    pub KeysetDomain;

    resources { allow_unregistered? true }
}
macro_rules! resource_with {
    ($name:ident, $data_layer:ident, $($via_data_layer:tt)+) => {
        resource! {
            pub $name, domain: KeysetDomain, data_layer: $data_layer;

            attributes {
                uuid_primary_key :id
                attribute :name, :string, public?: true
            }
            actions { read :read { pagination keyset?: true, via_data_layer?: $($via_data_layer)+ } }
        }
    };
}
resource_with!(Default, BY_DEFAULT, :data_layer_default);
resource_with!(Requested, ON_REQUEST, true);
resource_with!(NotRequested, ON_REQUEST, :data_layer_default);
resource_with!(TurnedOff, BY_DEFAULT, false);
resource_with!(Unsupported, UNSUPPORTED, true);

fn read(query: impl Into<Query>, page: PageOpts) -> Page {
    let query = query.into().for_read("read", (), ());
    ash::read(query.page(page), ()).unwrap().into_page().unwrap()
}
fn first(page: &Page) -> (String, Value) {
    let cursor = page[0].get_metadata("keyset").cloned().unwrap_or_default();
    (page[0]["name"].to_string(), cursor)
}

/// The limit that the data layer got.
fn limit(page: &Page) -> Value {
    page[0].get_metadata("limit").cloned().unwrap_or_default()
}

#[test]
fn the_data_layer_provides_the_cursors() {
    assert!(data_layer::can(Default::resource(), Feature::Keyset));
    let page = || PageOpts::new().limit(1);
    let start = read(Default, page());
    assert_eq!((start.len(), limit(&start)), (1, 1.into()));
    assert_eq!(first(&start), ("record-0".into(), "page1-cursor".into()));
    assert!(start.more);
    let second = read(Default, page().after("page1-cursor"));
    assert_eq!(first(&second), ("record-1".into(), "page2-cursor".into()));
    assert!(second.more);
    let last = read(Default, page().after("page2-cursor"));
    assert_eq!(first(&last), ("record-2".into(), Value::Nil));
    assert!(!last.more);

    let query = Query::new(Default::resource()).put_context("reverse", true).sort("name");
    assert_eq!(first(&read(query, page())), ("record-3".into(), "reversed-cursor".into()));
}

#[test]
fn an_action_can_decide_who_paginates() {
    assert!(!data_layer::can(Unsupported::resource(), Feature::Keyset));
    let page = || PageOpts::new().limit(1);
    let cursor = |page: Page| first(&page).1;
    assert_eq!(cursor(read(Requested, page())), "page1-cursor".into());
    for page in [read(NotRequested, page()), read(TurnedOff, page()), read(Unsupported, page())] {
        // Another record would say whether there are more.
        assert_eq!((page.len(), limit(&page)), (1, 2.into()));
        assert!(!page.more);
        assert_ne!(cursor(page), "page1-cursor".into());
    }
}
