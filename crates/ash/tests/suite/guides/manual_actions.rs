//! `documentation/topics/actions/manual-actions.md` and
//! `documentation/how-to/wrap-external-apis.livemd`

use super::*;
use crate::support::{see, seen};
use ash::data_layer::DlQuery;
use ash::page::PageOpts;
use ash::resource::manual::{
    ManualContext, ManualCreate, ManualDestroy, ManualRead, ManualReadResult, ManualResult,
    ManualUpdate,
};
use ash::sort::SortOrder;

mod writes {
    use super::*;

    struct DoCreate;
    impl ManualCreate for DoCreate {
        fn create(&self, changeset: &Changeset, _: &ManualContext) -> Result<ManualResult> {
            see("create");
            // An error should be returned if something failed
            if changeset.get_attribute("name").is_nil() {
                return Err("no name".into());
            }
            Ok(changeset.apply_attributes()?.into())
        }
    }
    struct DoUpdate;
    impl ManualUpdate for DoUpdate {
        fn update(&self, changeset: &Changeset, _: &ManualContext) -> Result<ManualResult> {
            // The underlying record
            let name = changeset.data_record().unwrap()["name"].to_string();
            Ok(changeset.apply_attributes()?.with("name", name + "!").into())
        }
    }
    struct DoDestroy;
    impl ManualDestroy for DoDestroy {
        fn destroy(&self, changeset: &Changeset, _: &ManualContext) -> Result<ManualResult> {
            Ok(changeset.data_record().unwrap().clone().into())
        }
    }

    resource! {
        pub Thing, domain: Guides;
        attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
        actions {
            create :special_create {
                accept [:name]
                change before_action(|changeset, _| { see("before"); changeset })
                change after_action(|_, record, _| { see("after"); Ok(record) })
                manual DoCreate
            }
            update :special_update { manual DoUpdate }
            destroy :special_destroy { manual DoDestroy }
            create :inline {
                accept [:name]
                manual |changeset, _context| changeset.apply_attributes()
            }
        }
    }

    #[test]
    fn replace_the_data_layer() {
        let create = |name: &str, action: &str| {
            let input = if name.is_empty() {
                map! {}
            } else {
                map! { name: name }
            };
            ash::create_input(Thing, input, opts! { action: action })
        };
        let thing = create("a", "special_create").unwrap();
        assert_eq!(thing["name"], "a".into());
        assert_eq!(seen(), ["before", "create", "after"]);
        let error = create("", "special_create").unwrap_err();
        assert!(error.to_string().contains("no name"), "{error}");
        assert_eq!(create("b", "inline").unwrap()["name"], "b".into());

        let thing = ash::update_input(&thing, (), opts! { action: "special_update" }).unwrap();
        assert_eq!(thing["name"], "a!".into());
        let opts = opts! { action: "special_destroy", return_destroyed: true };
        assert_eq!(ash::destroy(&thing, opts).unwrap().unwrap()["name"], "a!".into());
        assert_eq!(ash::destroy(&thing, opts! { action: "special_destroy" }).unwrap(), None);
    }
}

mod reads {
    use super::*;

    struct ApiRead {
        prefix: &'static str,
    }
    impl ManualRead for ApiRead {
        fn read(&self, query: &Query, _: DlQuery, _: &Context) -> Result<ManualReadResult> {
            let all = (1..=25).map(|i| {
                let name = format!("{}{i:02}", self.prefix);
                Record::build(Thing::resource(), map! { id: ash::uuid::generate(), name: name })
            });
            let all: Vec<Record> = all.collect();
            let full_count = query.page.as_ref().and_then(|page| page.count).map(|_| all.len());
            Ok(ManualReadResult { records: query.apply_to(all, ())?, full_count })
        }
    }
    resource! {
        pub Thing, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id  attribute :name, :string }
        actions {
            read :action_name {
                manual (ApiRead { prefix: "x" })
            }
            read :paged {
                manual (ApiRead { prefix: "y" })
                pagination offset?: true, countable: true
            }
            read :inline {
                manual |query, _data_layer_query, _context| {
                    let one = Record::build(Thing::resource(), map! { name: "one" });
                    query.apply_to(vec![one], ())
                }
            }
            read :read {
                primary? true
                modify_query |query, data_layer_query| {
                    see(format!("{}", query.action.as_ref().unwrap().name));
                    let data_layer = Thing::resource().data_layer();
                    Ok(data_layer.limit(data_layer_query, 1, Thing::resource())?)
                }
            }
        }
    }

    #[test]
    fn honor_the_query() {
        let query = Query::new(Thing)
            .for_read("action_name", (), ())
            .filter(expr!(name > "x03"))
            .sort([("name", SortOrder::Desc)])
            .limit(2);
        assert_eq!(read(query, "name"), texts(["x25", "x24"]));
        assert_eq!(read(Query::new(Thing).for_read("inline", (), ()), "name"), texts(["one"]));
    }
    #[test]
    fn can_know_the_count() {
        let query = Query::new(Thing).for_read("paged", (), ()).sort("name");
        let page = PageOpts::new().limit(2).offset(4).count(true);
        let page = ash::read(query, opts! { page: page }).unwrap().into_page().unwrap();
        assert_eq!(
            page.results.iter().map(|r| r["name"].clone()).collect::<Vec<_>>(),
            texts(["y05", "y06"])
        );
        assert_eq!(page.count, Some(25));
        assert!(page.more);
    }
    #[test]
    fn modifying_the_query() {
        for name in ["a", "b"] {
            create(Thing, map! { name: name });
        }
        assert_eq!(read(Thing, "name").len(), 1);
        assert_eq!(seen(), ["read"]);
    }
}

mod external_apis {
    use super::*;

    domain! {
        pub Library;
        resources {
            resource Doc {
                define :search, args: [:query], type: :read
            }
        }
    }
    resource! {
        pub Doc, domain: Library;
        attributes {
            uuid_primary_key :id
            attribute :author_name, :string
            attribute :title, :string
            attribute :type, :string
        }
        actions {
            read :search {
                primary? true
                argument :query, :string, allow_nil?: false
                prepare |query, _| {
                    // We require that they limit the results to some reasonable set
                    // (because this API is huge)
                    match query.limit {
                        Some(limit) if limit > 250 => {
                            query.add_error("must supply a limit that is less than or equal to 250")
                        }
                        Some(_) => query,
                        // limit 5 by default
                        None => query.limit(5),
                    }
                }
                manual SearchDocs
            }
        }
    }

    struct SearchDocs;
    impl ManualRead for SearchDocs {
        fn read(&self, query: &Query, _: DlQuery, _: &Context) -> Result<ManualReadResult> {
            if !query.sort.is_empty() || query.offset != 0 {
                return Err("Cannot sort or offset documents".into());
            }
            let limit = query.limit.unwrap_or(usize::MAX);
            let query = query.clone().limit(None);
            let search = query.arguments["query"].to_string();
            let mut results = vec![];
            for page in 0.. {
                let docs = get(&search, page);
                // the api gives us batches of 100
                let is_last = docs.len() < 100;
                let docs = docs.into_iter().map(|doc| Record::build(Doc::resource(), doc));
                results.extend(query.apply_to(docs.collect(), ())?);
                if is_last || results.len() >= limit {
                    break;
                }
            }
            results.truncate(limit);
            Ok(results.into())
        }
    }
    /// Stands in for `https://openlibrary.org/search.json`.
    fn get(query: &str, page: usize) -> Vec<Map> {
        see(format!("page {page}"));
        let docs = (page * 100..350).take(100);
        docs.map(|i| {
            let part = if i % 50 == 7 { "The Two Towers" } else { "Other" };
            map! { title: format!("{query} {i}: {part}"), type: "work" }
        })
        .collect()
    }

    #[test]
    fn are_used_like_any_other_resource() {
        let search = "Lord of the rings";
        let docs = Library::search(search, (), ()).unwrap();
        assert_eq!(docs.len(), 5);
        assert_eq!(docs[0]["title"], "Lord of the rings 0: Other".into());
        assert_eq!(seen(), ["page 0"]);

        let query = Query::new(Doc).filter(expr!(contains(title, "Two")));
        let docs = Library::search(search, (), opts! { query: query }).unwrap();
        assert_eq!(docs.len(), 5);
        assert!(docs.iter().all(|doc| doc["title"].to_string().contains("Two Towers")));
        assert_eq!(seen(), ["page 0", "page 1", "page 2"]);

        let many = opts! { query: Query::new(Doc).limit(251) };
        let error = Library::search(search, (), many).unwrap_err();
        assert!(error.to_string().contains("less than or equal to 250"), "{error}");
        let sorted = opts! { query: Query::new(Doc).sort("title") };
        let error = Library::search(search, (), sorted).unwrap_err();
        assert!(error.to_string().contains("Cannot sort or offset documents"), "{error}");
    }
}
