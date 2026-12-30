//! Tests for resolving sorts.

use ash::data_layer::{DataLayer, DlQuery, Feature};
use ash::expr::RefField;
use ash::filter::{HydrateContext, hydrate_refs};
use ash::prelude::*;
use ash::resource::calculation::calculation_each;
use ash::resource::{
    AggregateDef, AggregateKind, AggregateTarget, Argument, Attribute, CalculationDef,
    Relationship, ResourceDsl,
};
use ash::sort::{self, SortField, SortInput, SortInputItem, SortOrder, UntrustedSort};
use std::sync::LazyLock;

/// Supports everything, but stores nothing.
struct Anything;
impl DataLayer for Anything {
    fn name(&self) -> Atom {
        atom!("Sort.Anything")
    }
    fn can(&self, _resource: Resource, _feature: Feature<'_>) -> bool {
        true
    }
    fn resource_to_query(&self, _resource: Resource, _domain: Option<Domain>) -> DlQuery {
        unreachable!("nothing is read")
    }
}
struct NoSort;
impl DataLayer for NoSort {
    fn name(&self) -> Atom {
        atom!("Sort.NoSort")
    }
    fn can(&self, _resource: Resource, feature: Feature<'_>) -> bool {
        !matches!(feature, Feature::Sort | Feature::SortType(_))
    }
    fn resource_to_query(&self, _resource: Resource, _domain: Option<Domain>) -> DlQuery {
        unreachable!("nothing is read")
    }
}

fn define(name: &str) -> ResourceDsl {
    ResourceDsl::new(name)
        .tap(|dsl| dsl.data_layer = Some(&Anything))
        .add(Attribute::uuid_primary_key("id"))
        .add(Action::read("read").tap(|action| action.primary = true))
}
fn public(name: &str, type_: impl Into<TypeRef>) -> Attribute {
    Attribute { public: true, ..Attribute::new(name, type_) }
}
fn unsortable(name: &str) -> Attribute {
    Attribute { sortable: false, ..public(name, "string") }
}
fn calculate(name: &str, expr: Expr) -> CalculationDef {
    CalculationDef { public: true, ..CalculationDef::new(name, "string", expr) }
}
fn public_relationship(relationship: Relationship) -> Relationship {
    Relationship { public: true, ..relationship }
}

static AUTHOR: LazyLock<Resource> = LazyLock::new(|| {
    define("Sort.Author")
        .add(public("name", "string"))
        .add(unsortable("unsortable_name"))
        .add(Attribute::new("private_name", "string"))
        .add(calculate("full_name", expr!(name <> " " <> private_name)))
        .add(calculate("hidden_name", expr!(name <> unsortable_name)))
        .build()
        .unwrap()
});
static COMMENT: LazyLock<Resource> = LazyLock::new(|| {
    define("Sort.Comment")
        .add(public("contents", "string"))
        .add(public("likes", "integer"))
        .add(public("post_id", "uuid"))
        .build()
        .unwrap()
});
static POST: LazyLock<Resource> = LazyLock::new(|| {
    let average = |name: &str| AggregateDef {
        public: true,
        field: Some(atom!("likes")),
        ..AggregateDef::new(
            name,
            AggregateKind::Avg,
            AggregateTarget::Relationship(vec![atom!("comments")]),
        )
    };
    define("Sort.Post")
        .add(public("title", "string"))
        .add(public("contents", "string"))
        .add(public("tags", TypeRef::array("string")))
        .add(unsortable("unsortable_title"))
        .add(Attribute::new("points", "integer"))
        .add(average("average_likes"))
        .add(AggregateDef { sortable: false, ..average("unsortable_likes") })
        .add(calculate("shout", expr!(title <> "!")))
        .add(CalculationDef { sortable: false, ..calculate("unsortable_shout", expr!(title)) })
        .add(CalculationDef {
            arguments: vec![Argument { allow_nil: false, ..Argument::new("suffix", "string") }],
            ..calculate("suffixed", expr!(title <> ^arg(:suffix)))
        })
        .add(calculate("ranked", expr!(title <> unsortable_title)))
        .add(calculate("nested", expr!(ranked <> "!")))
        .add(calculate("edited_by", expr!(title <> unsortable_author.name)))
        .add(CalculationDef {
            public: true,
            ..CalculationDef::new(
                "runtime_only",
                "string",
                calculation_each(|_, _| Ok(Value::from("x"))),
            )
        })
        .add(public_relationship(Relationship::belongs_to("author", *AUTHOR)))
        .add(Relationship {
            sortable: false,
            ..public_relationship(Relationship::belongs_to("unsortable_author", *AUTHOR))
        })
        .add(Relationship::belongs_to("private_author", *AUTHOR))
        .add(public_relationship(Relationship::has_many("comments", *COMMENT)))
        .build()
        .unwrap()
});

/// Shows a sort as `field: order` pairs. Anonymous calculations are shown as `calc`.
fn show(sort: &SortInput) -> Vec<String> {
    let field = |field: &SortField| match field {
        SortField::Name { path, name, args: None } if path.is_empty() => name.to_string(),
        SortField::Calculation(calculation) => {
            assert_eq!(calculation.name, Value::atom("__calc__"));
            "calc".to_owned()
        }
        other => panic!("unexpected {other:?}"),
    };
    sort.0.iter().map(|item| format!("{}: {}", field(&item.field), item.order.as_str())).collect()
}
fn input(text: &str) -> Vec<String> {
    show(&sort::parse_input(*POST, text).unwrap())
}
fn input_error(text: &str) -> AshError {
    sort::parse_input(*POST, text).unwrap_err()
}
fn parse(sort: impl Into<SortInput>) -> Result<sort::Sort, AshError> {
    sort::parse(*POST, sort, &HydrateContext::new(*POST))
}
fn field_of(error: &AshError) -> (ErrorKind, Option<Value>, Option<Value>) {
    (error.kind(), error.get("field").cloned(), error.get("resource").cloned())
}

mod untrusted_input {
    use super::*;

    #[test]
    fn prefixes() {
        assert_eq!(input("+title,-contents"), ["title: asc", "contents: desc"]);
        assert_eq!(
            input("++title,--contents"),
            ["title: asc_nils_first", "contents: desc_nils_last"]
        );
        assert_eq!(input("title"), ["title: asc"]);
        assert_eq!(input(""), Vec::<String>::new());
    }
    #[test]
    fn lists_of_fields() {
        fn parse(sort: impl Into<UntrustedSort>) -> Vec<String> {
            show(&sort::parse_input(*POST, sort).unwrap())
        }
        let both = ["title: asc", "contents: desc"];
        assert_eq!(parse([atom!("title")]), both[..1]);
        assert_eq!(parse(SortInput::from(atom!("title"))), both[..1]);
        assert_eq!(parse(["+title", "-contents"]), both);
        assert_eq!(parse([("title", SortOrder::Asc), ("contents", SortOrder::Desc)]), both);
        assert_eq!(parse([("author.full_name", SortOrder::Asc)]), ["calc: asc"]);
    }
    #[test]
    fn related_fields() {
        assert_eq!(input("-author.name"), ["calc: desc"]);
        assert_eq!(input("author.full_name"), ["calc: asc"]);
        let sort = sort::parse_input(*POST, "author.name").unwrap();
        let SortField::Calculation(calculation) = &sort.0[0].field else { panic!() };
        // Only visible if the actor can read the author.
        assert!(calculation.authorize);
        assert_eq!(calculation.type_, Some(TypeRef::from("string")));
        let expr = calculation.module.expression(&calculation.context);
        let refs = ash::filter::list_refs(&expr, false, false);
        assert_eq!(refs.len(), 1);
        assert!(refs[0].input);
        assert_eq!(refs[0].relationship_path, vec![atom!("author")]);
    }
    #[test]
    fn private_fields() {
        for (text, name, resource) in [
            ("points", "points", *POST),
            ("+private_author.name", "name", *POST),
            ("+author.private_name", "private_name", *AUTHOR),
            ("a_name_that_no_field_has", "a_name_that_no_field_has", *POST),
            ("title,,contents", "", *POST),
        ] {
            let error = input_error(text);
            assert_eq!(
                field_of(&error),
                (ErrorKind::NoSuchField, Some(name.into()), Some(resource.into())),
                "{text}"
            );
        }
        assert!(Atom::existing("a_name_that_nobody_interned").is_none());
        input_error("a_name_that_nobody_interned,a_name_that_nobody_interned.x");
        assert!(Atom::existing("a_name_that_nobody_interned").is_none());
    }
    #[test]
    fn unsortable_fields() {
        for name in ["unsortable_title", "unsortable_likes", "unsortable_shout", "author"] {
            let expected =
                (ErrorKind::UnsortableField, Some(Value::atom(name)), Some(Value::from(*POST)));
            assert_eq!(field_of(&input_error(name)), expected);
            assert_eq!(field_of(&parse(name).unwrap_err()), expected);
        }
    }
    #[test]
    fn unsortable_paths() {
        let error = input_error("author.unsortable_name");
        assert_eq!(error.message_text(), ":unsortable_name is not sortable on Sort.Author");
        let error = input_error("unsortable_author.name");
        assert_eq!(error.message_text(), ":unsortable_author is not sortable on Sort.Post");
        let error = input_error("comments.contents");
        assert_eq!(error.get("reason"), Some(&Value::atom("to_many")));
        assert!(error.message_text().contains("as it is a to-many relationship"));
        assert_eq!(parse("comments.contents").unwrap_err(), error);
        // It suggests what can be sorted by instead
        let sortable = Value::list(sort::sortable_fields(*POST));
        assert_eq!(error.get("sortable_fields"), Some(&sortable));
    }
    #[test]
    fn errors_list_the_sortable_fields() {
        let fields = [
            "id",
            "title",
            "contents",
            "author_id",
            "unsortable_author_id",
            "average_likes",
            "shout",
            "suffixed",
            "ranked",
            "nested",
            "edited_by",
        ];
        let names: Vec<Atom> = fields.iter().map(|name| Atom::new(name)).collect();
        assert_eq!(sort::sortable_fields(*POST), names);
        assert_eq!(
            input_error("unsortable_title").get("sortable_fields"),
            Some(&Value::list(names))
        );
        // Applications can make their own
        let error = AshError::new(ErrorKind::UnsortableField).with("field", atom!("name"));
        assert_eq!(error.get("sortable_fields"), None);
        let error = error.with("resource", *POST).with("sortable_fields", list![atom!("title")]);
        assert_eq!(error.message_text(), ":name is not sortable on Sort.Post");
        assert_eq!(error.get("sortable_fields"), Some(&list![atom!("title")]));
    }
    #[test]
    fn data_layers_that_can_not_sort() {
        let author = define("Sort.NoSortAuthor")
            .tap(|dsl| dsl.data_layer = Some(&NoSort))
            .add(public("name", "string"))
            .build()
            .unwrap();
        let post = define("Sort.NoSortPost")
            .tap(|dsl| dsl.data_layer = Some(&NoSort))
            .add(public_relationship(Relationship::belongs_to("author", author)))
            .build()
            .unwrap();
        for (resource, text) in [(author, "name"), (post, "author.name")] {
            let error = sort::parse_input(resource, text).unwrap_err();
            assert_eq!(
                field_of(&error),
                (ErrorKind::UnsortableField, Some(Value::atom("name")), Some(author.into()))
            );
            assert_eq!(error.get("sortable_fields").unwrap().as_list(), Some(&[][..]));
        }
    }
    #[test]
    fn handlers() {
        let handler = |field: &str| match field {
            "loud" => Some(Ok(SortField::Name {
                path: vec![],
                name: atom!("suffixed"),
                args: Some(map! { suffix: "!" }),
            })),
            "forbidden" => Some(Err(AshError::unknown("no"))),
            _ => None,
        };
        let parse = |text: &str| {
            let item =
                SortInputItem { field: SortField::Input(text.to_owned()), order: SortOrder::Asc };
            sort::parse_input_with(*POST, SortInput(vec![item]), Some(&handler))
        };
        let sort = parse("-loud").unwrap();
        assert_eq!(sort.0[0].order, SortOrder::Desc);
        assert!(matches!(&sort.0[0].field, SortField::Name { args: Some(_), .. }));
        assert_eq!(show(&parse("--title").unwrap()), ["title: desc_nils_last"]);
        assert!(parse("forbidden").is_err());
    }
}

mod application_sorts {
    use super::*;

    #[test]
    fn names_are_resolved() {
        let sort = parse(["title", "-points", "average_likes"]).unwrap();
        assert_eq!(sort.len(), 3);
        assert!(matches!(&sort[0].field, RefField::Attribute(a) if a.name == "title"));
        assert_eq!(sort[1].order, SortOrder::Desc);
        let RefField::Aggregate(aggregate) = &sort[2].field else { panic!() };
        assert_eq!(aggregate.load, Some(atom!("average_likes")));
    }
    #[test]
    fn calculations_with_arguments() {
        let sort = parse(("suffixed", map! { suffix: "?" }, SortOrder::Desc)).unwrap();
        let RefField::Calculation(calculation) = &sort[0].field else { panic!() };
        assert_eq!(calculation.calc_name, Some(atom!("suffixed")));
        assert_eq!(calculation.context.arg("suffix"), "?".into());
        assert_eq!(parse("suffixed").unwrap_err().kind(), ErrorKind::InvalidCalculationArgument);
    }
    #[test]
    fn expressions_are_trusted() {
        for expr in
            [expr!(unsortable_title), expr!(author.unsortable_name), expr!(unsortable_author.name)]
        {
            let sort = parse((expr, SortOrder::Desc)).unwrap();
            assert!(matches!(&sort[0].field, RefField::Calculation(_)));
        }
    }
    #[test]
    fn as_options() {
        let parse = |value: Value| show_options(&SortInput::from_value(&value).unwrap());
        fn show_options(sort: &SortInput) -> Vec<String> {
            sort.0.iter().map(|item| format!("{:?} {}", item.field, item.order.as_str())).collect()
        }
        let expected = show_options(&SortInput::from([
            ("title", SortOrder::Asc),
            ("points", SortOrder::Desc),
        ]));
        assert_eq!(parse(kw! { title: atom!("asc"), points: atom!("desc") }.into()), expected);
        assert_eq!(
            parse(list![atom!("title"), Value::tuple([atom!("points"), atom!("desc")])]),
            expected
        );
        let error = SortInput::from_value(&kw! { title: atom!("up") }.into()).unwrap_err();
        assert_eq!(error.message_text(), "No such sort order :up");
        let error = SortInput::from_value(&5.into()).unwrap_err();
        assert_eq!(error.message_text(), "5 is not a valid sort");
    }
    #[test]
    fn reversing() {
        let sort = parse(["title", "++points"]).unwrap();
        let orders: Vec<_> = sort::reverse(&sort).iter().map(|item| item.order).collect();
        assert_eq!(orders, [SortOrder::Desc, SortOrder::DescNilsLast]);
    }
}

mod expressions {
    use super::*;

    fn validate(expr: Expr, calculation: Option<Atom>) -> Result<(), AshError> {
        let expr = hydrate_refs(&expr, &HydrateContext::new(*POST)).unwrap();
        sort::validate_expression_refs(*POST, &expr, calculation)
    }
    #[test]
    fn unsortable_refs() {
        assert!(validate(expr!(title <> author.name), None).is_ok());
        for (expr, name) in [
            (expr!(unsortable_title), "unsortable_title"),
            (expr!(unsortable_author.name), "unsortable_author"),
            (expr!(author.unsortable_name), "unsortable_name"),
        ] {
            assert_eq!(validate(expr, None).unwrap_err().get_field(), Some(Atom::new(name)));
        }
    }
    #[test]
    fn errors_name_the_calculation() {
        for (expr, name, resource) in [
            (expr!(ranked), "ranked", *POST),
            (expr!(nested), "nested", *POST),
            (expr!(edited_by), "edited_by", *POST),
            (expr!(author.hidden_name), "hidden_name", *AUTHOR),
        ] {
            let error = validate(expr, None).unwrap_err();
            assert_eq!(
                field_of(&error),
                (ErrorKind::UnsortableField, Some(Value::atom(name)), Some(resource.into()))
            );
            assert_eq!(error.get("reason"), Some(&Value::atom("reference")));
            assert!(!error.message_text().contains("unsortable"));
        }
        let error = validate(expr!(unsortable_title), Some(atom!("shout"))).unwrap_err();
        assert_eq!(error.get_field(), Some(atom!("shout")));
    }
}

mod reads {
    use super::*;
    use ash::data_layer::ets::Ets;
    use ash::policy::PolicyAuthorizer;

    resource! {
        pub SortedAuthor, domain: SortBlog, data_layer: Ets, name: "Sort.ReadAuthor";
        ets { private? true }
        actions { defaults [:read, create: :*] }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :internal_score, :string, sortable?: false
        }
        calculations { calculate :display_name, :string, expr(name <> internal_score), public?: true }
    }
    resource! {
        pub SortedRating, domain: SortBlog, data_layer: Ets, name: "Sort.Rating";
        ets { private? true }
        actions { defaults [:read, create: :*] }
        attributes {
            uuid_primary_key :id
            attribute :score, :integer, public?: true
            attribute :post_id, :uuid, public?: true
        }
    }
    resource! {
        pub SortedPost, domain: SortBlog, data_layer: Ets, name: "Sort.ReadPost";
        ets { private? true }
        actions { defaults [:read, create: :*] }
        attributes {
            uuid_primary_key :id
            attribute :title, :string, public?: true
            attribute :internal_rank, :string, sortable?: false
        }
        relationships {
            belongs_to :author, SortedAuthor, public?: true, attribute_public?: true
            belongs_to :reviewer, SortedAuthor, sortable?: false
            belongs_to :hidden_author, HiddenAuthor, public?: true, attribute_public?: true
            has_many :ratings, SortedRating, destination_attribute: :post_id, public?: true
        }
        aggregates { avg :average_score, :ratings, :score, public?: true }
        calculations {
            calculate :shout, :string, expr(title <> "!"), public?: true
            calculate :suffixed, :string, expr(title <> ^arg(:suffix)) {
                public? true
                argument :suffix, :string, allow_nil?: false
            }
            calculate :ranked_title, :string, expr(title <> internal_rank), public?: true
            calculate :nested_title, :string, expr(ranked_title <> "!"), public?: true
            calculate :reviewed_title, :string, expr(title <> reviewer.name), public?: true
        }
    }
    resource! {
        pub HiddenAuthor, domain: SortBlog, data_layer: Ets, name: "Sort.HiddenAuthor",
            authorizers: [PolicyAuthorizer];
        ets { private? true }
        actions { defaults [:read, create: :*] }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :hidden, :boolean, default: false, public?: true, sortable?: false
        }
        policies { policy always() { authorize_if expr(hidden == false) } }
    }
    domain! {
        pub SortBlog, name: "Sort.Blog";
        resources {
            resource SortedAuthor
            resource SortedRating
            resource SortedPost
            resource SortedKinds
            resource HiddenAuthor
        }
    }

    resource! {
        pub SortedValue, embedded: true, name: "Sort.Value";
        attributes { attribute :value, :string, public?: true }
    }
    resource! {
        pub SortedKinds, domain: SortBlog, data_layer: Ets, name: "Sort.Kinds";
        attributes {
            uuid_primary_key :id
            attribute :title, :string, public?: true
            attribute :secret, :string
            attribute :unsortable, :string, public?: true, sortable?: false
            attribute :embedded, SortedValue, public?: true
            attribute :tags, {:array, :string}, public?: true
        }
        calculations {
            calculate :suffixed, :string, expr(title <> ^arg(:suffix)) {
                public? true
                argument :suffix, :string, allow_nil?: false
            }
            calculate :suffixed_or_bang, :string, expr(title <> ^arg(:suffix)) {
                public? true
                argument :suffix, :string, allow_nil?: false, default: "!"
            }
        }
        actions { defaults [:read] }
    }

    #[test]
    fn what_can_be_sorted_by_depends_on_the_type() {
        let names = ["id", "title", "suffixed", "suffixed_or_bang"];
        let names: Value = names.into_iter().map(Atom::new).collect();
        for field in ["unsortable", "embedded"] {
            let error = sort::parse_input(SortedKinds::resource(), field).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::UnsortableField, "{field}");
            assert_eq!(error.get("sortable_fields"), Some(&names), "{field}");
        }
        let suffixed = [("suffixed", map! { ("suffix"): "?" }, SortOrder::Asc)];
        assert_eq!(sort::parse_input(SortedKinds::resource(), suffixed).unwrap().0.len(), 1);
    }

    fn create<T: ResourceModule>(_: T, input: Map) -> Value {
        let opts = opts! { authorize: false };
        ash::create_input(T::resource(), input, opts).unwrap()["id"].clone()
    }
    fn titles(query: Query) -> Vec<String> {
        titles_with(query, opts! {})
    }
    fn titles_with(query: Query, opts: Opts) -> Vec<String> {
        let records = ash::read(query, opts).unwrap();
        records.into_iter().map(|record| record["title"].to_string()).collect()
    }
    fn posts() -> Query {
        Query::new(SortedPost::resource())
    }

    #[test]
    fn related_fields_and_calculations() {
        for (title, name) in [("a", "z"), ("b", "y"), ("c", "x")] {
            let author = create(SortedAuthor, map! { name: name, });
            create(SortedPost, map! { title: title, author_id: author });
        }
        assert_eq!(titles(posts().sort_input("-title")), ["c", "b", "a"]);
        assert_eq!(titles(posts().sort_input("author.name")), ["c", "b", "a"]);
        assert_eq!(titles(posts().sort_input("-author.name")), ["a", "b", "c"]);
        assert_eq!(titles(posts().sort("-shout")), ["c", "b", "a"]);
        assert_eq!(
            titles(posts().sort(("suffixed", map! { suffix: "?" }, SortOrder::Desc))),
            ["c", "b", "a"]
        );
        assert_eq!(titles(posts().sort((expr!(author.name), SortOrder::Asc))), ["c", "b", "a"]);
    }
    #[test]
    fn nils_first_and_last() {
        create(SortedPost, map! { title: "a" });
        create(SortedPost, map! {});
        create(SortedPost, map! { title: "b" });
        for (sort, expected) in [
            ("title", ["a", "b", ""]),
            ("-title", ["", "b", "a"]),
            ("++title", ["", "a", "b"]),
            ("--title", ["b", "a", ""]),
        ] {
            assert_eq!(titles(posts().sort_input(sort)), expected, "{sort}");
        }
    }
    #[test]
    fn aggregates() {
        for (title, scores) in [("low", [1, 2]), ("high", [5, 6])] {
            let post = create(SortedPost, map! { title: title });
            for score in scores {
                create(SortedRating, map! { score: score, post_id: post.clone() });
            }
        }
        assert_eq!(titles(posts().sort("-average_score")), ["high", "low"]);
        assert_eq!(titles(posts().sort_input("average_score")), ["low", "high"]);
        let descending = [("average_score", SortOrder::Desc)];
        assert_eq!(titles(posts().sort_input(descending)), ["high", "low"]);
        assert_eq!(titles(posts().sort_input(["-average_score", "title"])), ["high", "low"]);
        assert!(!posts().sort_input([("internal_rank", SortOrder::Desc)]).valid);

        let suffixed = [("suffixed", map! { suffix: "!" }, SortOrder::Desc)];
        assert_eq!(titles(posts().sort_input(suffixed)), ["low", "high"]);
        assert!(!posts().sort_input("suffixed").valid);
    }
    #[test]
    fn input_can_not_use_unsortable_fields_through_calculations() {
        let author = create(SortedAuthor, map! { name: "author" });
        create(SortedPost, map! { title: "title", author_id: author });
        for (sort, field, resource) in [
            ("ranked_title", "ranked_title", SortedPost::resource()),
            ("nested_title", "nested_title", SortedPost::resource()),
            ("reviewed_title", "reviewed_title", SortedPost::resource()),
            ("author.display_name", "display_name", SortedAuthor::resource()),
        ] {
            let error = ash::read(posts().sort_input(sort), ()).unwrap_err();
            let error = error.find(ErrorKind::UnsortableField).expect(sort);
            assert_eq!(error.get_field(), Some(Atom::new(field)));
            assert_eq!(error.get("resource"), Some(&resource.into()));
            assert!(!error.message_text().contains("internal"));
        }
        // Sorts written by the application are trusted.
        assert_eq!(titles(posts().sort("ranked_title")), ["title"]);
        assert_eq!(titles(posts().sort((expr!(author.display_name), SortOrder::Asc))), ["title"]);
    }
    #[test]
    fn related_records_that_are_hidden_do_not_affect_the_order() {
        for (name, hidden) in [("z", false), ("y", false), ("a", true)] {
            let author = create(HiddenAuthor, map! { name: name, hidden: hidden });
            create(SortedPost, map! { title: name, hidden_author_id: author });
        }
        let query = || posts().sort_input("hidden_author.name");
        assert_eq!(titles_with(query(), opts! { authorize: true }), ["y", "z", "a"]);
        assert_eq!(titles_with(query(), opts! { authorize: false }), ["a", "y", "z"]);
    }
}
