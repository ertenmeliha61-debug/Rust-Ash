//! Tests for load statements, and for finding out what is loaded.

use ash::load::{LoadItem, LoadedOpts, loaded};
use ash::page::{Page, PageOpts};
use ash::prelude::*;
use ash::query::{Aggregate, QueryCalculation};
use ash::resource::AggregateKind;
use ash::value::{NotLoaded, NotLoadedType};

resource! {
    pub LoadBio, embedded: true;
    attributes {
        attribute :first_name, :string, public?: true
        attribute :last_name, :string, public?: true
    }
    calculations { calculate :full_name, :string, expr(first_name <> " " <> last_name) }
}
resource! {
    pub LoadAuthor, data_layer: Ets;
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :bio, LoadBio, public?: true
    }
    relationships {
        has_many :posts, LoadPost { destination_attribute :author_id }
        belongs_to :mentor, LoadAuthor
    }
    calculations {
        calculate :loud_name, :string, expr(name <> ^arg(:suffix)) {
            argument :suffix, :string, default: "!"
        }
        calculate :hidden, :string, expr(name) { field? false }
        calculate :bio_copy, LoadBio, expr(bio)
    }
    aggregates { count :post_count, :posts }
    actions { defaults [:read] }
}
resource! {
    pub LoadPost, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :title, :string }
    relationships { belongs_to :author, LoadAuthor }
    actions { defaults [:read] }
}

fn author() -> Record {
    Record::new(LoadAuthor::resource())
}

mod statements {
    use super::*;

    #[test]
    fn merging() {
        let left = LoadStatement::from([
            LoadItem::from("name"),
            ("posts", ["title"]).into(),
            ("loud_name", map! { suffix: "?" }).into(),
        ]);
        let right = LoadStatement::from([
            LoadItem::from("name"),
            ("posts", LoadStatement::from(("author", "name"))).into(),
            ("loud_name", map! { suffix: "." }).into(),
            "mentor".into(),
        ]);
        let merged = left.merge(right);
        assert_eq!(merged.names(), ["name", "posts", "loud_name", "mentor"]);
        let LoadItem::Field { nested, .. } = &merged.0[1] else { panic!() };
        assert_eq!(nested.names(), ["title", "author"]);
        let LoadItem::Field { args, .. } = &merged.0[2] else { panic!() };
        assert_eq!(*args, Some(map! { suffix: "." }));
    }

    #[test]
    fn queries_are_merged() {
        let query = |field: &str| Query::new(LoadPost::resource()).load(field);
        let merged = LoadStatement::from(("posts", query("title")))
            .merge(LoadStatement::from(("posts", query("author").limit(2))));
        let query = Query::new(LoadAuthor::resource()).load(merged);
        let nested = query.load[0].as_ref().unwrap();
        assert_eq!(nested.limit, Some(2));
        assert!(nested.loading(&["author"]) && nested.selecting("title"));
    }

    #[test]
    fn from_values() {
        let value = list![
            Atom::new("name"),
            "mentor",
            kw! {
                posts: list![Atom::new("title"), kw! { author: Atom::new("name") }],
                loud_name: map! { suffix: "?" },
                bio_copy: (map! {}, list![Atom::new("full_name")]),
            },
        ];
        let statement = LoadStatement::from_value(&value).unwrap();
        assert_eq!(statement.names(), ["name", "mentor", "posts", "loud_name", "bio_copy"]);
        let paths: Vec<String> = statement
            .paths()
            .into_iter()
            .map(|path| path.iter().map(Atom::as_str).collect::<Vec<_>>().join("."))
            .collect();
        assert_eq!(
            paths,
            [
                "name",
                "mentor",
                "posts.title",
                "posts.author.name",
                "loud_name",
                "bio_copy.full_name"
            ]
        );
        let query = Query::new(LoadAuthor::resource()).load(statement.clone());
        assert_eq!(query.errors, []);
        // Statements can be put into options as they are.
        assert_eq!(LoadStatement::from_value(&statement.clone().into()).unwrap(), statement);
        assert!(LoadStatement::from_value(&Value::Nil).unwrap().is_empty());
        for invalid in [Value::from(1), list![2], (Value::from(1), Value::Nil).into()] {
            let error = LoadStatement::from_value(&invalid).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidLoad);
        }
    }

    #[test]
    fn everything_a_query_loads() {
        let query = Query::new(LoadAuthor::resource())
            .load(["posts", "loud_name", "post_count"])
            .load(("bio", ["full_name"]));
        let statement = query.load_statement();
        assert_eq!(statement.names(), ["posts", "bio", "loud_name", "post_count"]);
        let again = Query::new(LoadAuthor::resource()).load(statement);
        assert_eq!(again.errors, []);
        assert!(again.loading(&["bio"]) && again.loading(&["post_count"]));
    }

    #[test]
    fn loads_through_values_are_shown() {
        for load in [
            LoadItem::from(("bio", ["full_name"])),
            LoadItem::from(("bio_copy", (map! {}, LoadStatement::from("full_name")))),
        ] {
            let query = Query::new(LoadAuthor::resource()).load(load);
            assert_eq!(query.errors, []);
            assert!(format!("{query:?}").contains("full_name"), "{query:?}");
        }
    }
}

mod checks {
    use super::*;

    #[test]
    fn a_new_record_has_nothing_loaded() {
        let author = author();
        for (field, kind) in [
            ("posts", NotLoadedType::Relationship),
            ("loud_name", NotLoadedType::Calculation),
            ("post_count", NotLoadedType::Aggregate),
        ] {
            assert!(!author.is_loaded(field));
            let Value::NotLoaded(not_loaded) = &author[field] else { panic!() };
            assert_eq!(not_loaded.kind, kind);
            assert_eq!(not_loaded.resource, Some(LoadAuthor::resource()));
        }
        assert!(author.is_loaded("name"));
        assert!(author.is_loaded(LoadStatement(vec![LoadItem::All])));
        assert!(author.is_loaded(()));
        assert!(!author.is_loaded("nope"));
    }

    /// A record already says what its fields belong to.
    #[test]
    fn what_is_not_loaded_names_its_resource_outside_of_records() {
        let not_loaded = |resource| {
            let (field, kind) = (Atom::new("posts"), NotLoadedType::Relationship);
            Value::NotLoaded(NotLoaded { field, kind, resource }.into())
        };
        let resource = LoadAuthor::resource();
        let text = format!("#Ash.NotLoaded<:relationship, field: :posts, resource: {resource:?}>");
        assert_eq!(format!("{:?}", not_loaded(Some(resource))), text);
        assert_eq!(format!("{:?}", list![not_loaded(Some(resource))]), format!("[{text}]"));
        assert_eq!(
            format!("{:?}", not_loaded(None)),
            "#Ash.NotLoaded<:relationship, field: :posts>"
        );
        let mentor = author();
        let shown = format!("{:?}", author().with("mentor", mentor).with("name", "x"));
        assert!(shown.contains("#Ash.NotLoaded<:relationship, field: :posts>"), "{shown}");
        assert!(!shown.contains("resource:"), "{shown}");
        // It is not only left out from then on.
        assert_eq!(format!("{:?}", not_loaded(Some(resource))), text);
    }

    #[test]
    fn paths_through_relationships() {
        let mentor = author().with("name", "a").with("loud_name", "A");
        let with = |mentor: Value| author().with("mentor", mentor);
        assert!(with((&mentor).into()).is_loaded(("mentor", ["name", "loud_name"])));
        assert!(!with((&mentor).into()).is_loaded(("mentor", ["name", "posts"])));
        // It can not be known what would be loaded on nothing.
        assert!(with(Value::Nil).is_loaded("mentor"));
        assert!(!with(Value::Nil).is_loaded(("mentor", "loud_name")));
        let unknown = LoadedOpts { unknown: true, ..Default::default() };
        assert!(with(Value::Nil).is_loaded_with(("mentor", "loud_name"), &unknown));
    }

    #[test]
    fn lists_and_pages() {
        let records = vec![author().with("post_count", 1), author()];
        let any = LoadedOpts { any: true, ..Default::default() };
        let load = LoadStatement::from("post_count");
        let query = Query::new(LoadAuthor::resource()).page(PageOpts::new().limit(1));
        let page = Page::offset(records.clone(), None, query, false, Opts::new());
        for value in [Value::from(records), Value::opaque(page)] {
            assert!(!loaded(&value, &load, &LoadedOpts::default()));
            assert!(loaded(&value, &load, &any));
        }
        assert!(loaded(&list![], &load, &LoadedOpts::default()));
    }

    #[test]
    fn calculations_with_arguments_in_strict_mode() {
        let author = author().with("loud_name", "A!");
        let strict = LoadedOpts { strict: true, ..Default::default() };
        assert!(author.is_loaded("loud_name"));
        assert!(!author.is_loaded_with("loud_name", &strict));
        assert!(author.is_loaded_with("name", &strict));
    }

    #[test]
    fn values_without_a_field() {
        let mut author = author();
        assert!(!author.is_loaded("hidden"));
        author.calculations.put("hidden", "x");
        assert!(author.is_loaded("hidden"));

        let calculation = |name: &str| -> QueryCalculation {
            QueryCalculation::from_expr(name, expr!(name), Some("string".into()), kw! {}).unwrap()
        };
        author.calculations.insert("ad hoc", 1);
        assert!(author.is_loaded(calculation("ad hoc")));
        assert!(!author.is_loaded(calculation("other")));
        let aggregate = |name: &str| {
            let path = vec![Atom::new("posts")];
            let resource = LoadAuthor::resource();
            Aggregate::new(resource, name, AggregateKind::Count, path, Default::default()).unwrap()
        };
        author.aggregates.insert("count", 1);
        assert!(author.is_loaded(aggregate("count")) && !author.is_loaded(aggregate("other")));
    }

    #[test]
    fn values_of_types() {
        let bio = Record::build(LoadBio::resource(), map! { first_name: "a" });
        let unloaded = author().with("bio", &bio);
        assert!(unloaded.is_loaded("bio"));
        assert!(!unloaded.is_loaded(("bio", "full_name")));
        assert!(author().with("bio", bio.with("full_name", "a b")).is_loaded(("bio", "full_name")));
    }

    #[test]
    fn unloading() {
        let mentor = author().with("post_count", 1).with("name", "m");
        let author = author().with("mentor", mentor).with("loud_name", "x");
        let without = author.clone().unload(&["mentor", "post_count"]);
        assert!(!without.is_loaded(("mentor", "post_count")));
        assert_eq!(without.related("mentor").unwrap()["name"], "m".into());
        let without = author.unload_many(&[&["mentor"], &["loud_name"]]);
        assert!(!without.is_loaded("mentor") && !without.is_loaded("loud_name"));
    }
}

mod records {
    use super::*;

    #[test]
    fn metadata() {
        let mut author = author();
        author.set_metadata(map! { a: map! { b: 1 } }).set_metadata(map! { a: map! { c: 2 } });
        assert_eq!(author.get_metadata_path(&["a", "b"]), 1.into());
        assert_eq!(author.get_metadata_path(&["a", "c"]), 2.into());
        assert_eq!(author.get_metadata_path(&["x", "c"]), Value::Nil);
        assert_eq!(author.get_metadata("a"), Some(&map! { b: 1, c: 2 }.into()));
    }

    #[test]
    fn selection() {
        let author = Query::new(LoadAuthor::resource());
        let resource = author.resource;
        let not_loaded = resource.default_fields()[&Atom::new("posts")].clone();
        let author = Record::new(resource).with("name", not_loaded);
        assert!(!author.is_selected("name") && author.is_selected("bio"));
        assert!(!author.is_loaded("name"));
    }

    #[test]
    fn identity() {
        let id = "0b6d1f0e-3c5e-4a37-9a3f-111111111111";
        let with_id = |id: &str| author().with("id", id);
        assert!(with_id(id).primary_key_matches(&with_id(id).with("name", "x")));
        assert!(!with_id(id).primary_key_matches(&with_id("other")));
        assert!(!author().primary_key_matches(&author()));
        let post = Record::new(LoadPost::resource()).with("id", id);
        assert!(!with_id(id).primary_key_matches(&post));
    }
}

mod builtin_calculations {
    use super::*;
    use ash::CalculationContext;
    use ash::resource::CalculationDef;
    use ash::resource::calculation::builtins::{
        Expression, FetchAgg, FetchCalc, Literal, RuntimeExpression, concat,
    };
    use ash::resource::calculation::{Calculation, calculation_each};
    use std::sync::Arc;

    fn context(arguments: Map) -> CalculationContext {
        CalculationContext {
            base: ash::Context { actor: Some(map! { name: "me" }.into()), ..Default::default() },
            resource: Some(LoadAuthor::resource()),
            type_: Some("string".into()),
            constraints: kw! {},
            arguments,
        }
    }
    fn run(calculation: &dyn Calculation, records: &[Record], arguments: Map) -> Vec<Value> {
        calculation.calculate(records, &context(arguments)).unwrap().unwrap()
    }
    fn query() -> Query {
        Query::new(LoadAuthor::resource())
    }

    #[test]
    fn concatenation() {
        let calculation = concat(vec![Atom::new("id"), Atom::new("name")], "-");
        let author = author().with("id", "1").with("name", "a");
        assert_eq!(run(&*calculation, &[author], map! {}), ["1-a".into()]);
        let expr = calculation.expression(&context(map! {}));
        assert_eq!(expr, expr!((id <> "-") <> name));
        assert_eq!(calculation.load(&query(), &context(map! {})).names(), ["id", "name"]);
        assert!(concat(vec![], "").init().is_err());
    }

    #[test]
    fn expressions() {
        let expr = expr!(name <> ^arg(:suffix) <> ^actor(:name));
        let records = [author().with("name", "a"), author().with("name", "b")];
        let expected = ["a!me", "b!me"].map(Value::from);
        let arguments = || map! { suffix: "!" };
        let calculation = Expression { expr: expr.clone() };
        assert_eq!(run(&calculation, &records, arguments()), expected);
        assert_eq!(run(&RuntimeExpression { expr }, &records, arguments()), expected);
        assert!(run(&calculation, &[], arguments()).is_empty());

        // The type of the calculation is only added when it is not there already.
        let is_typed = |expr: Expr| {
            let expr = Expression { expr }.expression(&context(map! {}));
            format!("{expr:?}").matches("type(").count()
        };
        assert_eq!(is_typed(expr!(name)), 1);
        assert_eq!(is_typed(expr!(type(name, :string))), 1);
    }

    #[test]
    fn what_expressions_need() {
        let expr = expr!(name <> mentor.name <> loud_name(suffix: "?"));
        let load = Expression { expr }.load(&query(), &context(map! {}));
        let paths: Vec<_> = load.paths().into_iter().map(|path| path[0]).collect();
        assert!(paths.contains(&Atom::new("name")) && paths.contains(&Atom::new("mentor")));
        assert!(query().load(load).loading(&["mentor", "name"]));
    }

    #[test]
    fn fetching_and_literals() {
        let mut author = author().with("post_count", 3);
        author.calculations.insert("x", 1);
        author.aggregates.insert("x", 2);
        let records = [author];
        let run = |calculation: &dyn Calculation| run(calculation, &records, map! {});
        let name = Value::from("x");
        assert_eq!(run(&FetchCalc { name: name.clone(), load: None }), [1.into()]);
        assert_eq!(run(&FetchAgg { name: name.clone(), load: None }), [2.into()]);
        let load = Some(Atom::new("post_count"));
        assert_eq!(run(&FetchAgg { name, load }), [3.into()]);
        assert_eq!(run(&Literal { value: 5.into(), precomputed: false }), [5.into()]);
        assert_eq!(run(&Literal { value: list![6], precomputed: true }), [6.into()]);
    }

    #[test]
    fn definitions_accept_expressions_and_functions() {
        let from_expr = CalculationDef::new("a", "string", expr!(name));
        assert!(from_expr.calculation.has_expression());
        let from_fn = CalculationDef::new(
            "b",
            "string",
            calculation_each(|record, _| Ok(record.value("name"))),
        );
        assert!(!from_fn.calculation.has_expression());
        let records = [author().with("name", "a")];
        assert_eq!(run(&*from_fn.calculation, &records, map! {}), ["a".into()]);
        let shared: Arc<dyn Calculation> = from_fn.calculation.clone();
        assert_eq!(CalculationDef::new("c", "string", shared).name, "c");
    }
}

mod inputs {
    use super::*;

    #[test]
    fn keys_are_checked() {
        let resource = LoadAuthor::resource();
        assert!(resource.input(map! { name: "a", bio: () }).is_ok());
        let error = resource.input(map! { mentor_id: "a" }).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NoSuchInput);
        assert!(resource.input_for("read", map! { name: "a" }).is_err());
        assert_eq!(resource.input_for("x", ()).unwrap_err().kind(), ErrorKind::NoSuchAction);
    }
}
