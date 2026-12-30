//! The macros: what they expand to.

use ash::expr::Template;
use ash::prelude::*;

mod expressions {
    use super::*;

    #[test]
    fn literals() {
        assert_eq!(expr!(1), Expr::from(1));
        assert_eq!(expr!(-1.5), Expr::from(-1.5));
        assert_eq!(expr!("a"), Expr::from("a"));
        assert_eq!(expr!(true), Expr::from(true));
        assert_eq!(expr!(nil), Expr::from(()));
        assert_eq!(expr!(:open), Expr::from(Atom::new("open")));
        assert_eq!(expr!(:"any text"), Expr::from(Atom::new("any text")));
        assert_eq!(expr!([1, "a", :b]), Expr::Value(list![1, "a", atom!("b")]));
        assert_eq!(expr!([]), Expr::Value(Value::list(Vec::<Value>::new())));
        assert_eq!(expr!([a: 1]), Expr::from(kw! { a: 1 }));
        assert_eq!(expr!(%{a: 1}), Expr::from(map! { a: 1 }));
        assert_eq!(expr!({:a, 1}), Expr::Value(Value::tuple([Value::atom("a"), Value::from(1)])));
        assert_eq!(
            expr!(~D[2020-01-31]),
            Expr::from("2020-01-31".parse::<chrono::NaiveDate>().unwrap())
        );
        assert_eq!(
            expr!(~U[2020-01-31 10:20:30Z]),
            Expr::from("2020-01-31T10:20:30Z".parse::<chrono::DateTime<chrono::Utc>>().unwrap())
        );
        assert_eq!(expr!(~w(a b)a), Expr::Value(list![atom!("a"), atom!("b")]));
    }

    #[test]
    fn fields_and_calls() {
        assert_eq!(expr!(title), Expr::field("title"));
        assert_eq!(expr!(type), Expr::field("type"));
        assert_eq!(expr!(active?), Expr::field("active?"));
        assert_eq!(expr!(author.name), Expr::related_field(&["author"], "name"));
        assert_eq!(expr!(a.b.c), Expr::related_field(&["a", "b"], "c"));
        assert_eq!(expr!(is_nil(title)), Expr::call("is_nil", vec![Expr::field("title")]));
        assert_eq!(
            expr!(metadata[:key][0]),
            Expr::function(
                ash::expr::function::builtin("get_path").unwrap(),
                vec![Expr::field("metadata"), Expr::Value(list![atom!("key"), 0])]
            )
        );
        assert_eq!(expr!(title |> string_trim()), expr!(string_trim(title)));
        let Expr::Call(call) = expr!(author.full_name(separator: " ")) else { panic!() };
        assert_eq!(call.name, "full_name");
        assert_eq!(call.relationship_path, vec![Atom::new("author")]);
        assert_eq!(call.named, Some(vec![(Atom::new("separator"), Expr::from(" "))]));
        // Options of functions are a list, arguments of calculations are not
        assert_eq!(
            expr!(string_split(title, ",", trim?: true)),
            Expr::call(
                "string_split",
                vec![Expr::field("title"), Expr::from(","), Expr::from(kw! { "trim?": true })]
            )
        );
        assert_eq!(
            expr!(required!(title, 1)),
            Expr::call("required!", vec![Expr::field("title"), 1.into()])
        );
    }

    #[test]
    fn precedence() {
        assert_eq!(expr!(a or b and c), expr!(a or (b and c)));
        assert_eq!(
            expr!(a + b * c),
            Expr::op("+", Expr::field("a"), Expr::op("*", Expr::field("b"), Expr::field("c")))
        );
        assert_eq!(expr!(a - b - c), expr!((a - b) - c));
        assert_eq!(expr!(a <> b <> c), expr!(a <> (b <> c)));
        // The operators do not get lost in a macro of the application.
        macro_rules! pass_on {
            ($($expr:tt)*) => { expr!($($expr)*) };
        }
        assert_eq!(pass_on!(a <> "!" |> string_length()), expr!(string_length(a <> "!")));
        assert_eq!(expr!(a <> b == c), expr!((a <> b) == c));
        assert_eq!(expr!(not a in [1]), expr!(not (a in [1])));
        assert_eq!(expr!(a not in [1]), expr!(not (a in [1])));
        assert_eq!(expr!(not is_nil(a) and b), expr!((not is_nil(a)) and b));
        assert_eq!(expr!(a || b <> c), expr!(a || (b <> c)));
        assert_eq!(expr!(a > 1 == true), expr!((a > 1) == true));
        assert_eq!(expr!(-a), Expr::call("-", vec![Expr::field("a")]));
    }

    #[test]
    fn booleans_are_simplified() {
        assert_eq!(expr!(true and a), expr!(a));
        assert_eq!(expr!(a and false), Expr::from(false));
        assert_eq!(expr!(a or true), Expr::from(true));
        assert_eq!(expr!(not true), Expr::from(false));
        assert_eq!(expr!(a or a), expr!(a));
        // Everything else stays as it is written, which is how explanations show it.
        assert_eq!(expr!(not not a), expr!(a).not().not());
        assert_eq!(format!("{:?}", expr!(a or (b and c))), "a or (b and c)");
    }

    #[test]
    fn conditions() {
        let expected = Expr::call("if", vec![expr!(score > 10), "good".into(), "bad".into()]);
        assert_eq!(expr!(if score > 10 { "good" } else { "bad" }), expected);
        assert_eq!(expr!(if (score > 10) { "good" } else { "bad" }), expected);
        assert_eq!(expr!(if(score > 10, do: "good", else: "bad")), expected);
        assert_eq!(
            expr!(cond { score > 10 => "good", true => "bad" }),
            expr!(if score > 10 {
                "good"
            } else if true {
                "bad"
            })
        );
        assert_eq!(
            expr!(cond { a -> 1  b -> 2 }),
            expr!(if a {
                1
            } else if b {
                2
            } else {
                nil
            })
        );
    }

    #[test]
    fn pins() {
        let list = vec!["a", "b"];
        let name = String::from("n");
        struct User {
            id: i64,
        }
        impl User {
            fn id(&self) -> i64 {
                self.id
            }
        }
        let user = User { id: 4 };
        assert_eq!(expr!(status in ^list), expr!(status in ["a", "b"]));
        assert_eq!(
            expr!(status not in ^list and name == ^name),
            expr!(status not in ["a", "b"] and name == "n")
        );
        assert_eq!(expr!(a == ^(1 + 2)), expr!(a == 3));
        assert_eq!(expr!(a == ^user.id()), expr!(a == 4));
        assert_eq!(expr!(a == ^user.id and b), expr!(a == 4 and b));
        assert_eq!(expr!(a == ^list[1]), expr!(a == "b"));
        assert_eq!(expr!(a in [^user.id, 5]), expr!(a in [4, 5]));
        assert_eq!(expr!(a == ^Value::from(1)), expr!(a == 1));
        let inner = expr!(a == 1);
        assert_eq!(expr!(^inner and b == 2), expr!(a == 1 and b == 2));
        assert_eq!(expr!(%{total: a + 1}), Expr::Map(vec![(atom!("total").into(), expr!(a + 1))]));
        assert_eq!(expr!(%{a: ^name}), Expr::from(map! { a: "n" }));
    }

    #[test]
    fn templates() {
        assert_eq!(expr!(^actor(:id)), Expr::actor("id"));
        assert_eq!(
            expr!(^actor([:org, :id])),
            Expr::Template(Template::Actor(vec![Value::atom("org"), Value::atom("id")]))
        );
        assert_eq!(expr!(^arg(:name)), Expr::arg("name"));
        assert_eq!(expr!(^context(:key)), Expr::context("key"));
        assert_eq!(expr!(^tenant()), Expr::Template(Template::Tenant));
        assert_eq!(expr!(^atomic_ref(:name)), Expr::atomic_ref("name"));
        assert_eq!(
            expr!(^combinations(:name)),
            Expr::Template(Template::Combinations("name".into()))
        );
        let field = Atom::new("title");
        assert_eq!(expr!(^ref(field)), expr!(^ref(:title)));
        assert_eq!(
            expr!(^ref([:author], :name)),
            Expr::Template(Template::Ref {
                path: vec![Expr::from(atom!("author"))],
                name: Expr::from(atom!("name")).into()
            })
        );
    }

    #[test]
    #[allow(deprecated)] // the warning for comparisons with `nil`
    fn nil_comparisons_are_kept() {
        assert_eq!(expr!(a == nil), Expr::op("==", Expr::field("a"), ()));
    }

    #[test]
    fn exists_and_parent() {
        assert_eq!(
            expr!(exists(comments, body == "x")),
            Expr::exists(&["comments"], expr!(body == "x"))
        );
        assert_eq!(expr!(exists(comments)), Expr::exists(&["comments"], true));
        assert_eq!(expr!(exists(a.b, true)), Expr::exists(&["a", "b"], true));
        assert_eq!(expr!(exists([:a, :b], true)), Expr::exists(&["a", "b"], true));
        let path = vec![Atom::new("a"), Atom::new("b")];
        assert_eq!(expr!(exists(^path, true)), Expr::exists(&["a", "b"], true));
        let Expr::Exists(exists) = expr!(author.exists(friends, id == ^actor(:id))) else {
            panic!()
        };
        assert_eq!(exists.at_path, vec![Atom::new("author")]);
        assert_eq!(exists.path, vec![Atom::new("friends")]);
        assert_eq!(expr!(parent(name)), Expr::parent(Expr::field("name")));
        assert_eq!(expr!(upsert_conflict(:name)), Expr::upsert_conflict("name"));
    }

    #[test]
    fn inline_aggregates() {
        let Expr::Call(call) = expr!(count(comments, query: [filter: expr(likes > 10)])) else {
            panic!()
        };
        assert_eq!(call.args, vec![Expr::field("comments")]);
        let query = kw! { filter: expr!(likes > 10) };
        assert_eq!(call.named, Some(vec![("query".into(), Expr::from(query))]));
    }

    #[test]
    fn functions() {
        let Expr::Call(call) = expr!(lazy(|| 1 + 1)) else { panic!() };
        let [Expr::Value(Value::Function(f))] = &call.args[..] else { panic!() };
        assert_eq!(f.call(&[]).unwrap(), Value::from(2));
        let Expr::Call(call) = expr!(fragment(|args| args.len(), a, 1)) else { panic!() };
        assert_eq!(call.args[1..], [expr!(a), expr!(1)]);
        assert_eq!(
            expr!(fragment("? + ?", a, 1)),
            Expr::call("fragment", vec!["? + ?".into(), expr!(a), 1.into()])
        );
        assert_eq!(
            expr!("#{first} #{last}"),
            expr!(type(first, :string) <> (" " <> type(last, :string)))
        );
    }
}

mod definitions {
    use super::*;
    use ash::resource::*;
    use ash::sort::{SortField, SortInput, SortInputItem, SortOrder};

    struct Search;
    impl Extension for Search {
        fn name(&self) -> Atom {
            atom!("Search")
        }
        fn sections(&self) -> Vec<Atom> {
            vec![atom!("search")]
        }
    }

    resource! {
        /// Who writes.
        pub Author, domain: Blog;

        attributes {
            uuid_primary_key :id
            attribute :name, :string
        }
        relationships { has_many :posts, Post }
        actions { defaults [:read] }
    }

    resource! {
        pub Comment, domain: Blog, name: "MyApp.Comment", validate_domain_inclusion?: false;

        attributes {
            uuid_primary_key :id
            attribute :body, :string
            attribute :hidden, :boolean, default: false
            timestamps()
        }
        relationships { belongs_to :post, Post }
    }

    const MAX: usize = 7;
    fn slug() -> String {
        "slug".into()
    }

    resource! {
        /// A blog post.
        pub Post, domain: Blog, data_layer: Ets, extensions: [Search];

        resource {
            base_filter expr(is_nil(archived_at))
            plural_name :posts
            default_context %{shared: %{a: 1}}
            hide_inspect_fields [:score]
            require_primary_key? true
        }

        attributes {
            uuid_primary_key :id
            attribute :title, :string { allow_nil? false  public? true  constraints [max_length: 100] }
            attribute :tags, {:array, :string}, default: []
            attribute :score, :integer {
                default 0
                filterable? :simple_equality
                description: "How good"
            }
            attribute :slug, :string, default: slug, update_default: || 1 + 1
            attribute :archived_at, :utc_datetime_usec, default: Value::now
            create_timestamp :inserted_at
            update_timestamp :updated_at, public?: true
        }

        relationships {
            belongs_to :author, Author { allow_nil? false  public? true  attribute_type :integer }
            has_many :comments, Comment {
                filter expr(hidden == false)
                filter [body: "x", score: [greater_than: 1]]
                sort [inserted_at: :desc]
            }
            has_one :latest_comment, Comment {
                sort inserted_at: :desc_nils_last, body: :asc
                from_many? true
                temporal_keys {:valid_at, nil}
                read_action_arguments %{a: 1}
            }
            has_many :authors_of_comments, through: [:comments, :author]
            many_to_many :categories, Comment {
                through Comment
                source_attribute_on_join_resource :post_id
                destination_attribute_on_join_resource :category_id
            }
            has_many :manual, Comment { manual |_records, _context| Ok(Vec::<Vec<Record>>::new()) }
        }

        calculations {
            calculate :title_length, :integer, expr(string_length(title)) { public? true }
            calculate :inline, :string, |records, _context| { Ok(vec![Value::Nil; records.len()]) }
            calculate :shout, :string, expr(title <> ^arg(:suffix)) {
                argument :suffix, :string, default: "!", allow_expr?: true
                load [:title, author: [:name], comments: %{limit: 1}]
            }
        }

        aggregates {
            count :comment_count, :comments { filter expr(hidden == false)  uniq? true }
            first :latest_body, [:comments], :body { sort inserted_at: :desc }
            exists :has_comments, :comments { join_filter :comments, expr(hidden == false) }
            count :all_comments, Comment
            sum :total, :comments { field :score }
        }

        identities {
            identity :unique_title, [:title, :author_id], pre_check_with: Blog
            identity :slug, :slug { where expr(is_nil(archived_at))  nils_distinct? false }
        }

        actions {
            defaults [:read, :destroy, create: :*, update: [:title]]
            default_accept [:title]

            create :publish {
                description "Publishes"
                primary? true
                accept [:title]
                argument :notify, :boolean { default false }
                change |changeset, _context| changeset
                metadata :token, :string, allow_nil?: false
                upsert? true
                upsert_identity :unique_title
                upsert_fields {:replace_all_except, [:id]}
                upsert_condition expr(score > upsert_conflict(:score))
                multitenancy :allow_global
                skip_unknown_inputs :*
                touches_resources [Author, Comment]
                transaction? false
            }
            read :search {
                argument :text, :string, allow_nil?: false
                filter expr(contains(title, ^arg(:text)))
                filter expr(score > 1)
                prepare |query, _context| query
                pagination offset?: true, default_limit: MAX, countable: :by_default, max_page_size: 10
                timeout 1_000
            }
            read :by_slug { get_by :slug }
            read :paged { pagination { keyset? true  required? false } }
            update :archive {
                accept []
                require_atomic? false
                atomic_upgrade_with nil
                minimum_bulk_strategy :atomic_batches
                error_handler |_subject, error| vec![error]
            }
            destroy :soft { soft? true }
            action :ping, :string {
                argument :name, :string
                constraints [max_length: 5]
                run |_input, _context| Ok("pong")
            }
            action :nothing { run |_input, _context| Ok(()) }
        }

        changes { change |changeset, _context| changeset { on [:create, :destroy]  only_when_valid? true } }
        preparations { prepare |query, _context| query }
        validations { validate |_subject, _context| Ok(()), message: "no", on: [:update] }
        pipelines { pipeline :audit { change |changeset, _context| changeset } }

        multitenancy {
            strategy :attribute
            attribute :org_id
            global? true
            parse_attribute |tenant| tenant.clone()
        }
        temporal { recorded_at :recorded }
        ets {
            private? true
            table :posts
        }
        search {
            language "en"
            index [:title, :score], unique: true { where "x" }
            // A single value is an option, unless the name is used more than once.
            track :title
            track :score
            nested { deep 1 }
        }
    }

    domain! {
        /// The blog.
        pub Blog, name: "MyApp.Blog";

        execution { timeout 30_000  trace_name "blog" }
        authorization { authorize :always  require_actor? true }
        resources {
            allow_unregistered? true
            resource Author
            resource Comment
            resource Post
        }
    }

    fn attribute(dsl: &ResourceDsl, name: &str) -> Attribute {
        dsl.attributes.iter().find(|a| a.name == name).unwrap().clone()
    }
    fn relationship(dsl: &ResourceDsl, name: &str) -> Relationship {
        dsl.relationships.iter().find(|a| a.name == name).unwrap().clone()
    }
    fn action(dsl: &ResourceDsl, name: &str) -> Action {
        dsl.actions.iter().find(|a| a.name == name).unwrap().clone()
    }
    fn atoms(names: &[&str]) -> Vec<Atom> {
        names.iter().map(|n| Atom::new(n)).collect()
    }

    #[test]
    fn header_and_settings() {
        let dsl = Post::dsl();
        assert_eq!(dsl.name, concat!(module_path!(), "::Post"));
        assert_eq!(Comment::dsl().name, "MyApp.Comment");
        assert!(!Comment::dsl().validate_domain_inclusion);
        assert_eq!(dsl.description.as_deref(), Some("A blog post."));
        assert_eq!(dsl.base_filter, Some(expr!(is_nil(archived_at))));
        assert_eq!(dsl.plural_name, Some("posts".into()));
        assert_eq!(dsl.default_context, map! { shared: map! { a: 1 } });
        assert_eq!(dsl.hide_inspect_fields, atoms(&["score"]));
        let multitenancy = dsl.multitenancy.unwrap();
        assert_eq!(multitenancy.strategy, MultitenancyStrategy::Attribute);
        assert_eq!(multitenancy.attribute, Some("org_id".into()));
        assert!(multitenancy.global && multitenancy.parse_attribute.is_some());
        assert_eq!(dsl.temporal.unwrap().recorded_at, Some("recorded".into()));
    }

    #[test]
    fn attributes() {
        let dsl = Post::dsl();
        assert_eq!(attribute(&dsl, "id"), Attribute::uuid_primary_key("id"));
        assert_eq!(
            attribute(&dsl, "title"),
            Attribute {
                allow_nil: false,
                public: true,
                constraints: kw! { max_length: 100 },
                ..Attribute::new("title", "string")
            }
        );
        assert_eq!(
            attribute(&dsl, "tags"),
            Attribute {
                default: Some(DefaultValue::Value(Value::list(Vec::<Value>::new()))),
                ..Attribute::new("tags", TypeRef::array("string"))
            }
        );
        let score = attribute(&dsl, "score");
        assert_eq!(score.filterable, Filterable::SimpleEquality);
        assert_eq!(score.default, Some(0.into()));
        assert_eq!(score.description.as_deref(), Some("How good"));
        let slug = attribute(&dsl, "slug");
        assert_eq!(slug.default.unwrap().resolve(), Value::from("slug"));
        assert_eq!(slug.update_default.unwrap().resolve(), Value::from(2));
        assert!(attribute(&dsl, "archived_at").default.unwrap().is_utc_now());
        assert_eq!(
            attribute(&dsl, "updated_at"),
            Attribute { public: true, ..Attribute::update_timestamp("updated_at") }
        );
        assert_eq!(
            attribute(&Comment::dsl(), "inserted_at"),
            Attribute::create_timestamp("inserted_at")
        );
    }

    #[test]
    fn relationships() {
        let dsl = Post::dsl();
        let author = relationship(&dsl, "author");
        assert!(author.type_ == RelationshipType::BelongsTo && !author.allow_nil && author.public);
        assert_eq!(author.attribute_type, TypeRef::from("integer"));
        assert!(matches!(author.destination, Some(ResourceRef::Lazy(_))));
        let comments = relationship(&dsl, "comments");
        assert_eq!(comments.filter, Some(expr!(body == "x" and score > 1 and hidden == false)));
        assert_eq!(comments.sort, Some(SortInput::from(("inserted_at", SortOrder::Desc))));
        let latest = relationship(&dsl, "latest_comment");
        assert_eq!(
            latest.sort,
            Some(SortInput::from([
                ("inserted_at", SortOrder::DescNilsLast),
                ("body", SortOrder::Asc)
            ]))
        );
        assert_eq!(latest.temporal_keys, Some((Some("valid_at".into()), None)));
        assert_eq!(latest.read_action_arguments, map! { a: 1 });
        let through = relationship(&dsl, "authors_of_comments");
        assert!(through.destination.is_none());
        assert_eq!(through.through_path, Some(atoms(&["comments", "author"])));
        let categories = relationship(&dsl, "categories");
        assert_eq!(categories.source_attribute_on_join_resource, Some("post_id".into()));
        assert!(categories.through.is_some());
        assert!(relationship(&dsl, "manual").manual.is_some());
    }

    #[test]
    fn calculations_and_aggregates() {
        let dsl = Post::dsl();
        let [length, inline, shout] = &dsl.calculations[..] else { panic!() };
        assert!(length.public);
        assert_eq!(length.calculation.opts(), kw! { expr: expr!(string_length(title)) });
        assert_eq!(inline.calculation.name(), "Ash.Resource.Calculation.Function");
        assert_eq!(
            shout.arguments,
            vec![Argument {
                default: Some("!".into()),
                allow_expr: true,
                ..Argument::new("suffix", "string")
            }]
        );
        assert_eq!(shout.load, ash::load![title, author: [name], comments: { limit: 1 }]);

        let [count, first, exists, all, sum] = &dsl.aggregates[..] else { panic!() };
        assert_eq!(count.kind, AggregateKind::Count);
        assert_eq!(count.filter, Some(expr!(hidden == false)));
        assert!(count.uniq);
        assert_eq!(first.field, Some("body".into()));
        assert_eq!(first.sort, Some(SortInput::from(("inserted_at", SortOrder::Desc))));
        assert_eq!(first.target, AggregateTarget::Relationship(atoms(&["comments"])));
        assert_eq!(exists.join_filters, vec![(atoms(&["comments"]), expr!(hidden == false))]);
        assert!(!all.related());
        assert_eq!(sum.field, Some("score".into()));
    }

    #[test]
    fn identities() {
        let dsl = Post::dsl();
        let [title, slug] = &dsl.identities[..] else { panic!() };
        assert_eq!(title.keys, atoms(&["title", "author_id"]));
        assert!(title.pre_check_with.is_some());
        assert_eq!(slug.keys, atoms(&["slug"]));
        assert_eq!(slug.where_, Some(expr!(is_nil(archived_at))));
        assert!(!slug.nils_distinct);
    }

    #[test]
    fn actions() {
        let dsl = Post::dsl();
        assert_eq!(
            dsl.default_actions,
            vec![
                DefaultAction { type_: ActionType::Read, accept: None },
                DefaultAction { type_: ActionType::Destroy, accept: None },
                DefaultAction { type_: ActionType::Create, accept: Some(Accept::All) },
                DefaultAction { type_: ActionType::Update, accept: Some(Accept::from(["title"])) },
            ]
        );
        assert_eq!(dsl.default_accept, Some(Accept::from(["title"])));

        let publish = action(&dsl, "publish");
        assert!(publish.primary && publish.upsert && publish.type_ == ActionType::Create);
        assert_eq!(publish.description.as_deref(), Some("Publishes"));
        assert_eq!(publish.accept, Some(Accept::from(["title"])));
        assert_eq!(
            publish.arguments,
            vec![Argument { default: Some(false.into()), ..Argument::new("notify", "boolean") }]
        );
        assert_eq!(
            publish.metadata,
            vec![Metadata { allow_nil: false, ..Metadata::new("token", "string") }]
        );
        assert!(matches!(&publish.steps[..], [ActionStep::Change(_)]));
        assert_eq!(publish.upsert_fields, Some(UpsertFields::ReplaceAllExcept(atoms(&["id"]))));
        assert_eq!(publish.upsert_condition, Some(expr!(score > upsert_conflict(:score))));
        assert_eq!(publish.multitenancy, MultitenancyMode::AllowGlobal);
        assert_eq!(publish.skip_unknown_inputs, Accept::All);
        assert_eq!(publish.transaction, Some(false));
        assert_eq!(publish.touches_resources.len(), 2);

        let search = action(&dsl, "search");
        assert_eq!(search.filter, Some(expr!(score > 1 and contains(title, ^arg(:text)))));
        let pagination = search.pagination.unwrap();
        assert!(pagination.offset && !pagination.keyset);
        assert_eq!(pagination.default_limit, Some(7));
        assert_eq!(pagination.countable, Countable::ByDefault);
        assert_eq!(search.timeout, Some(1000));
        assert_eq!(action(&dsl, "by_slug").get_by, atoms(&["slug"]));
        assert!(action(&dsl, "paged").pagination.unwrap().keyset);

        let archive = action(&dsl, "archive");
        assert_eq!(archive.accept, Some(Accept::Names(vec![])));
        assert!(!archive.require_atomic && archive.error_handler.is_some());
        assert_eq!(archive.minimum_bulk_strategy, Some(BulkStrategy::AtomicBatches));
        assert!(action(&dsl, "soft").soft);
        let ping = action(&dsl, "ping");
        assert_eq!(ping.returns, Some(TypeRef::from("string")));
        assert_eq!(ping.constraints, kw! { max_length: 5 });
        assert!(ping.run.is_some());
        assert_eq!(action(&dsl, "nothing").returns, None);
    }

    #[test]
    fn global_steps_and_sections() {
        let dsl = Post::dsl();
        assert_eq!(dsl.changes[0].on, vec![ActionType::Create, ActionType::Destroy]);
        assert!(dsl.changes[0].only_when_valid);
        assert_eq!(dsl.preparations[0].on, vec![ActionType::Read]);
        assert_eq!(dsl.validations[0].message.as_deref(), Some("no"));
        assert_eq!(dsl.validations[0].on, vec![ActionType::Update]);
        assert!(matches!(&dsl.pipelines[0].steps[..], [ActionStep::Change(_)]));
        let ets = &dsl.sections[&Atom::new("ets")];
        assert_eq!(ets.options, kw! { "private?": true, table: atom!("posts") });
        let search = dsl.section("search").unwrap();
        assert_eq!(search.options, kw! { language: "en" });
        let [index, title, score] = &search.entities[..] else { panic!() };
        assert_eq!(index.args, vec![list![atom!("title"), atom!("score")]]);
        assert_eq!(index.options, kw! { unique: true, where: "x" });
        assert_eq!((title.name, &title.args), (atom!("track"), &vec![Value::atom("title")]));
        assert_eq!((score.name, &score.args), (atom!("track"), &vec![Value::atom("score")]));
        assert_eq!(search.section("nested").unwrap().options, kw! { deep: 1 });
    }

    #[test]
    fn domains() {
        let dsl = Blog::dsl();
        assert_eq!(dsl.name, "MyApp.Blog");
        assert_eq!(dsl.description.as_deref(), Some("The blog."));
        assert_eq!(dsl.timeout, Some(30_000));
        assert_eq!(dsl.trace_name.as_deref(), Some("blog"));
        assert!(dsl.require_actor && dsl.allow_unregistered);
        assert_eq!(dsl.authorize, ash::domain::AuthorizeWhen::Always);
        assert_eq!(dsl.resources.len(), 3);
    }

    #[test]
    fn definitions_are_built_once() {
        assert_eq!(Post::resource(), Post::try_resource().unwrap());
        assert_eq!(Blog::domain(), Blog::try_domain().unwrap());
        assert!(Post::resource().attribute("author_id").is_some());
        assert_eq!(SortField::name("a"), SortInputItem::from("a").field);
    }
}

mod sections {
    use super::*;
    use ash::notifier::pub_sub::{
        BroadcastType, Broker, Payload, PublicationTransform, PublishOn, TopicPart,
    };
    use ash::policy::{
        AccessType, Effect, ErrorMessage, FieldSelection, Policy, PolicyEntry, PrivateFields,
        checks,
    };
    use ash::resource::*;

    struct TestBroker;
    impl Broker for TestBroker {
        fn broadcast(&self, _: &str, _: &str, _: Payload, _: Option<Atom>) {}
    }
    struct IsAdmin;
    impl ash::policy::SimpleCheck for IsAdmin {
        fn describe(&self) -> String {
            "is admin".into()
        }
        fn matches(&self, actor: &Value, _: &ash::policy::PolicyState) -> Result<bool> {
            Ok(!actor.is_nil())
        }
    }

    struct OwnsPost;
    impl ash::policy::FilterCheck for OwnsPost {
        fn filter(&self, _: &Value, _: &ash::policy::PolicyState) -> Result<Expr> {
            Ok(expr!(author_id == ^actor(:id)))
        }
    }

    ash::signals! {
        /// What happens in the blog.
        pub BlogSignals {
            signal :post_created {
                phase :after_transaction
                description "A post was created"
                argument :id, :uuid, allow_nil?: false
                argument :title, :string
            }
            signal :post_removed
        }
    }

    resource! {
        pub Post, authorizers: [PolicyAuthorizer], notifiers: PubSub;

        attributes {
            uuid_primary_key :id
            attribute :title, :string, public?: true
            attribute :score, :integer, public?: true
        }
        relationships { belongs_to :author, Author }
        calculations { calculate :double, :integer, expr(score * ^arg(:factor)) { argument :factor, :integer } }
        identities { identity :unique, [:title, :score] }
        actions {
            defaults [:read, :destroy, create: :*, update: :*]
            action :ping, :string { run |_input, _context| Ok("pong") }
            read :by_title { argument :title, :string  get? true }
        }

        policies {
            default_access_type :strict
            bypass actor_attribute_equals(:admin, true) { authorize_if always() }
            policy action_type(:read) {
                access_type :runtime
                authorize_if expr(author_id == ^actor(:id))
                forbid_if simple_check(IsAdmin), name: "admins"
                forbid_if IsAdmin
                authorize_if OwnsPost
            }
            policy [action_type([:update, :destroy]), changing_attributes([:title, score: [from: 1]])] {
                description "Only authors"
                forbid_unless relates_to_actor_via(:author)
                authorize_unless matches("nobody", |actor, _state| actor.is_nil())
                error_message "nope"
            }
            policy_group action_type(:create) {
                policy { authorize_if never() }
                policy_group actor_present() { policy always() { authorize_if always() } }
            }
            policy { condition private_action?()  authorize_if always()
                     error_message |_subject, _context| AshError::framework("custom") }
        }
        field_policies {
            private_fields :include
            field_policy :score { authorize_if actor_present() }
            field_policy [:title], action(:read) { description "x"  authorize_if always() }
            field_policy_bypass :* { authorize_if always() }
        }
        code_interface {
            define :new_post, action: :create, args: [:title, {:optional, :score}]
            define :list, action: :read
            define :get_post, action: :read, get_by: [:id], not_found_error?: false
            define :by_title, args: [:title]
            define :find, action: :read, get_by_identity: :unique
            define :rename, action: :update, args: [:title] {
                default_options [
                    load: [:author],
                    authorize?: false,
                    strategy: :atomic_batches,
                    bulk_options: [strategy: [:atomic, :stream], return_errors?: true]
                ]
                custom_input :author, :struct, constraints: [instance_of: Author] {
                    transform { to :author_id  using |author| Ok(author.field("id")) }
                }
            }
            define :update_by_id, action: :update, get_by: :id
            define :remove, action: :destroy, functions: [:action]
            define :ping
            define :admin_list, action: :read, namespace: :admin
            define_calculation :double, args: [{:ref, :score}, {:optional, :factor}]
            define_calculation :double_of, calculation: :double, args: [:_record, {:arg, :factor}]
        }
        pub_sub {
            module TestBroker
            prefix "post"
            broadcast_type :phoenix_broadcast
            publish :create, ["published", :id], load: [:author]
            publish "gone", :destroy, "removed", transform: :double
            publish_all :update, [[:id, nil], "updated", :_tenant] {
                except [:other]
                previous_values? true
                transform |_notification| Value::Nil
                filter |_notification| true
            }
        }
        signals_in {
            from BlogSignals {
                on :post_created, :handle, delivery: Inline, args: [:id, name: :title]
                on :post_removed, :gone { action :destroy  get_by [:id] }
            }
        }
        signals_out {
            emit :create, BlogSignals, :post_created, fields: [:id, title: :name], values: [title: ^actor(:name)]
        }
    }
    resource! {
        pub Author;
        attributes { uuid_primary_key :id  attribute :name, :string }
        actions { defaults [:read, update: :*]  update :archive }
        code_interface {
            define? false
            namespace :people
            define :list_people, action: :read
        }
    }
    domain! {
        pub Blog, validate_config_inclusion?: false;
        resources {
            resource Author {
                define :list_authors, action: :read
                define :archive_author, action: :archive, type: :update
                define :author_by_id, action: :read, get_by: [:id]
            }
            resource Post { namespace :posts  define :read_all, action: :read }
        }
        policies { policy always() { authorize_if always() } }
    }

    /// Only has to compile: the signatures.
    #[allow(dead_code)]
    fn interfaces(user: &Record) -> Result<()> {
        let opts = opts! { actor: user, authorize: true };
        let post: Record = Post::new_post("Title", Some(1.into()), map! { a: 1 }, opts.clone())?;
        let _: Record = Post::new_post("Title", None, (), ())?;
        let _: BulkResult = Post::new_post_many("Title", None, [map! { a: 1 }], ())?;
        let _: Changeset = Post::changeset_to_new_post("Title", None, (), ());
        let _: bool = Post::can_new_post(user, "Title", None, (), ())?;
        let posts: ash::page::Results = Post::list((), opts! { load: ["author"] })?;
        let _: Vec<Record> = Post::list_stream((), ())?.collect::<Result<_>>()?;
        let _: Query = Post::query_to_list((), ());
        let _: Option<Record> = Post::get_post(post.value("id"), (), ())?;
        let _: Record = Post::by_title("x", (), ())?;
        let _: Record = Post::find("x", 1, (), ())?;
        let _: Record = Post::rename(&post, "x", (), ())?;
        let _: Record = Post::rename("some id", "x", (), ())?;
        let _: BulkResult = Post::rename_many(posts, "x", (), ())?;
        let _: BulkResult = Post::rename_many(Post, "x", (), ())?;
        let _: Record = Post::update_by_id("id", map! { title: "x" }, ())?;
        let _: Option<Record> = Post::remove(post, (), ())?;
        let _: Value = Post::ping((), ())?;
        let _: ActionInput = Post::input_to_ping((), ());
        let _: ash::page::Results = PostAdmin::admin_list((), ())?;
        let _: Value = Post::double(1, None, ())?;
        let _: Value = Post::double_of(user, 1, ())?;
        let _: ash::page::Results = Blog::list_authors((), ())?;
        let _: Record = Blog::archive_author(user, (), ())?;
        let _: Record = Blog::author_by_id("id", (), ())?;
        let _: ash::page::Results = BlogPosts::read_all((), ())?;
        Ok(())
    }
    use ash::policy::simple_check;

    fn policy(entry: &PolicyEntry) -> &Policy {
        match entry {
            PolicyEntry::Policy(policy) => policy,
            PolicyEntry::Group(_) => panic!("a group"),
        }
    }

    #[test]
    fn policies() {
        let dsl = Post::dsl().policies;
        assert_eq!(dsl.default_access_type, AccessType::Strict);
        let [bypass, read, write, group, last] = &dsl.entries[..] else { panic!() };
        assert_eq!(
            policy(bypass),
            &Policy::bypass(vec![checks::actor_attribute_equals("admin", true)])
                .authorize_if(checks::always())
        );
        let read = policy(read);
        assert_eq!(read.access_type, Some(AccessType::Runtime));
        assert_eq!(read.checks[0].check, checks::expression(expr!(author_id == ^actor(:id))));
        assert_eq!(read.checks[1].name.as_deref(), Some("admins"));
        assert_eq!(read.checks[1].effect, Effect::ForbidIf);
        assert_eq!(read.checks[1].check, read.checks[2].check);
        assert_eq!(read.checks[3].check, ash::policy::filter_check(OwnsPost));
        let write = policy(write);
        assert_eq!(write.condition.len(), 2);
        let changing = kw! { title: Keyword::new(), score: kw! { from: 1 } };
        assert_eq!(write.condition[1], checks::changing_attributes(changing));
        assert_eq!(write.description.as_deref(), Some("Only authors"));
        assert!(matches!(&write.error_message, Some(ErrorMessage::Text(text)) if text == "nope"));
        let PolicyEntry::Group(group) = group else { panic!() };
        assert_eq!(group.entries.len(), 2);
        assert!(policy(&group.entries[0]).condition.is_empty());
        assert_eq!(policy(last).condition, vec![checks::private_action()]);
        assert!(matches!(policy(last).error_message, Some(ErrorMessage::Function(_))));

        assert_eq!(dsl.private_fields, Some(PrivateFields::Include));
        let [score, title, all] = &dsl.field_policies[..] else { panic!() };
        assert_eq!(score.fields, FieldSelection::Fields(vec!["score".into()]));
        assert_eq!(title.condition, vec![checks::action(vec!["read".into()])]);
        assert!(all.bypass && all.fields == FieldSelection::All);
        assert_eq!(Blog::dsl().policies.entries.len(), 1);
    }

    #[test]
    fn pub_sub() {
        let dsl = Post::dsl().pub_sub.unwrap();
        assert_eq!(dsl.prefix.as_deref(), Some("post"));
        assert_eq!(dsl.broadcast_type, BroadcastType::PhoenixBroadcast);
        let [create, destroy, update] = &dsl.publications[..] else { panic!() };
        assert_eq!(create.on, PublishOn::Action("create".into()));
        assert_eq!(
            create.topic,
            vec![TopicPart::Text("published".into()), TopicPart::Field("id".into())]
        );
        assert_eq!(create.load, LoadStatement::from("author"));
        assert_eq!(destroy.event.as_deref(), Some("gone"));
        assert!(
            matches!(&destroy.transform, Some(PublicationTransform::Calculation(name)) if *name == "double")
        );
        assert_eq!(update.on, PublishOn::Type(ActionType::Update));
        assert_eq!(
            update.topic[0],
            TopicPart::AnyOf(vec![TopicPart::Field("id".into()), TopicPart::Nil])
        );
        assert!(update.previous_values && update.filter.is_some());
    }

    #[test]
    fn signals() {
        let definition = BlogSignals::dsl();
        assert_eq!(definition.description.as_deref(), Some("What happens in the blog."));
        let [created, removed] = &definition.signals[..] else { panic!() };
        assert_eq!(created.phase, SignalPhase::AfterTransaction);
        assert_eq!(
            created.arguments,
            vec![
                Argument { allow_nil: false, ..Argument::new("id", "uuid") },
                Argument::new("title", "string")
            ]
        );
        assert_eq!(removed.phase, SignalPhase::AfterAction);

        let dsl = Post::dsl();
        let [handle, gone] = &dsl.signal_listeners[..] else { panic!() };
        assert_eq!((handle.signal, handle.action), ("post_created".into(), "handle".into()));
        assert_eq!(handle.args, vec![("id".into(), "id".into()), ("name".into(), "title".into())]);
        assert_eq!((gone.name, gone.action), ("gone".into(), "destroy".into()));
        let (action, emit) = &dsl.signals_out[0];
        assert_eq!((*action, emit.signal), ("create".into(), "post_created".into()));
        assert_eq!(emit.fields, vec![("id".into(), "id".into()), ("title".into(), "name".into())]);
        assert_eq!(emit.values, vec![("title".into(), Expr::actor("name"))]);
    }

    #[test]
    fn code_interfaces() {
        let dsl = Post::dsl();
        let find = |name: &str| dsl.interfaces.iter().find(|i| i.name == name).unwrap();
        assert_eq!(
            find("new_post").args,
            vec![InterfaceArg::Required("title".into()), InterfaceArg::Optional("score".into())]
        );
        assert!(find("get_post").get && !find("get_post").not_found_error);
        let rename = find("rename");
        assert!(rename.require_reference);
        let options = (rename.default_options.as_ref().unwrap())();
        assert_eq!(options.authorize, Some(false));
        assert_eq!(options.strategy, Some(vec![BulkStrategy::AtomicBatches]));
        let bulk = options.bulk_options.unwrap();
        assert_eq!(bulk.strategy, Some(vec![BulkStrategy::Atomic, BulkStrategy::Stream]));
        assert_eq!(bulk.return_errors, Some(true));
        assert_eq!(rename.custom_inputs[0].transform_to, Some("author_id".into()));
        assert!(!find("update_by_id").require_reference);
        assert_eq!(find("remove").functions, vec![InterfaceFunction::Action]);
        assert_eq!(find("admin_list").namespace, Some("admin".into()));
        assert_eq!(
            dsl.calculation_interfaces[0].args,
            vec![
                CalculationInterfaceArg::Ref("score".into()),
                CalculationInterfaceArg::Optional(Box::new(CalculationInterfaceArg::Name(
                    "factor".into()
                )))
            ]
        );
        assert_eq!(dsl.calculation_interfaces[1].args[0], CalculationInterfaceArg::Record);
        let reference = &Blog::dsl().resources[1];
        assert_eq!(reference.namespace, Some("posts".into()));
        let author = Author::resource();
        assert_eq!(author.code_interface_namespace(), Some("people".into()));
        assert!(!author.define_interface() && author.interface("list_people").is_some());
        assert_eq!(reference.interfaces[0].action, "read");
    }
}

mod types {
    use super::*;
    use ash::types::AsType;

    ash::enum_type! {
        /// The status of a post.
        pub Status { :draft, published: "Visible to everyone", archived: [label: "Old", description: "Gone"] }
    }
    ash::enum_type! { pub Size, name: "MyApp.Size" { "s", "m": "Medium" } }
    ash::new_type! { pub Email, subtype_of: :string, constraints: [match: r"@"] }
    ash::new_type! { pub Statuses, subtype_of: {:array, Status}, lazy_init?: true; }
    ash::typed_struct! {
        pub Money {
            field :amount, :decimal, allow_nil?: false
            field :currency, :string, default: "EUR"
            field :status, Status { constraints [] }
        }
    }
    resource! {
        pub Profile, data_layer: :embedded;
        attributes { attribute :bio, :string  attribute :email, Email  attribute :parent, Profile }
    }

    #[test]
    fn enums() {
        assert_eq!(Status::type_ref().name(), concat!(module_path!(), "::Status"));
        assert_eq!(
            Status::values(),
            vec![Value::atom("draft"), Value::atom("published"), Value::atom("archived")]
        );
        assert_eq!(Status::label(atom!("archived")).as_deref(), Some("Old"));
        assert_eq!(Status::description(atom!("published")).as_deref(), Some("Visible to everyone"));
        assert_eq!(Status::match_value("draft"), Some(Value::atom("draft")));
        assert_eq!(Size::type_ref().name(), "MyApp.Size");
        assert_eq!(Size::values(), vec![Value::from("s"), Value::from("m")]);
    }

    #[test]
    fn new_types_and_structs() {
        let email = Email::type_ref();
        let new_type = email.module().unwrap().new_type().unwrap();
        assert_eq!(new_type.subtype_of(), TypeRef::from("string"));
        assert_eq!(new_type.subtype_constraints(), kw! { match: "@" });
        let statuses = Statuses::type_ref();
        let new_type = statuses.module().unwrap().new_type().unwrap();
        assert!(new_type.lazy_init());
        assert_eq!(new_type.subtype_of(), TypeRef::array(Status::type_ref()));
        let [amount, currency, status] = &Money::definition().fields[..] else { panic!() };
        assert!(!amount.allow_nil);
        assert_eq!(currency.default, Some("EUR".into()));
        assert_eq!(status.type_, Status::type_ref());
        let money = Money::new(map! { amount: 1 }).unwrap();
        assert_eq!(money.get("currency"), Some(&Value::from("EUR")));
    }

    #[test]
    fn embedded_resources_are_types() {
        let type_ = Profile::type_ref();
        assert!(Profile::dsl().embedded);
        assert_eq!(type_.name(), Profile::NAME);
        assert_eq!(Profile::dsl().attributes[2].type_, type_);
    }

    resource! {
        pub Sorted;
        attributes { uuid_primary_key :id }
        relationships {
            has_many :a, Sorted { sort :title }
            has_many :b, Sorted { sort "-author.name" }
            has_many :c, Sorted { sort [title: :asc, "author.name": :desc_nils_last] }
            has_many :d, Sorted { sort [full_name: {%{separator: " "}, :asc}] }
            has_many :e, Sorted { sort [calc(a + b), {calc(a + b, type: :integer), :desc}, {:x, :desc}] }
        }
        calculations {
            calculate :loads, :string, |records, _context| { Ok(vec![Value::Nil; records.len()]) } {
                load [:*, :a, b: :c, d: {%{limit: 1}, [:e]}, f: %{x: 1}]
            }
        }
    }

    #[test]
    fn sorts_and_loads() {
        use ash::sort::{SortField, SortInput, SortInputItem, SortOrder};
        let dsl = Sorted::dsl();
        let sorts: Vec<SortInput> =
            dsl.relationships.iter().map(|r| r.sort.clone().unwrap()).collect();
        assert_eq!(sorts[0], SortInput::from("title"));
        assert_eq!(sorts[1], SortInput::from("-author.name"));
        assert_eq!(
            sorts[2],
            SortInput::from([("title", SortOrder::Asc), ("author.name", SortOrder::DescNilsLast)])
        );
        assert_eq!(
            sorts[3],
            SortInput::from(("full_name", map! { separator: " " }, SortOrder::Asc))
        );
        let [plain, typed, field] = &sorts[4].0[..] else { panic!() };
        assert_eq!(plain, &SortInputItem::from((expr!(a + b), SortOrder::Asc)));
        assert!(
            matches!(&typed.field, SortField::Calculation(c) if c.type_ == Some("integer".into()))
        );
        assert_eq!(field, &SortInputItem::from(("x", SortOrder::Desc)));
        assert_eq!(
            dsl.calculations[0].load,
            ash::load![*, a, b: c, d: {%{limit: 1}, [e]}, f: { x: 1 }]
        );
    }

    #[test]
    fn load_statements() {
        let name = Atom::new("title");
        assert_eq!(ash::load![author, (name)], LoadStatement::from(["author", "title"]));
        assert_eq!(
            ash::load![comments: [author: [name]]],
            LoadStatement::from(("comments", LoadStatement::from(("author", ["name"]))))
        );
        assert_eq!(
            ash::load![shout: { suffix: "?" }, length: {}, active?],
            LoadStatement(vec![
                ("shout", map! { suffix: "?" }).into(),
                ("length", Map::new()).into(),
                "active?".into()
            ])
        );
        assert_eq!(
            ash::load![best: {%{limit: 1}, [author]}],
            LoadStatement::from(("best", (map! { limit: 1 }, LoadStatement::from("author"))))
        );
    }
}

mod builtins {
    use super::*;
    use ash::resource::change::{Change, builtins as change};
    use ash::resource::preparation::Preparation;
    use ash::resource::validation::{Validation, builtins as validation};
    use ash::resource::*;

    #[derive(Debug)]
    struct Shout {
        times: usize,
    }
    impl Change for Shout {
        fn opts(&self) -> Keyword {
            kw! { times: self.times }
        }
    }
    impl Preparation for Shout {}
    impl Validation for Shout {
        fn validate(&self, _: SubjectRef<'_>, _: &Context) -> Result<()> {
            Ok(())
        }
    }
    fn trim(changeset: Changeset, _: &Context) -> Changeset {
        changeset
    }
    fn shout(times: usize) -> Shout {
        Shout { times }
    }

    resource! {
        pub Post;
        attributes { uuid_primary_key :id }
        actions {
            create :changes {
                change after_action(|_changeset, record, _context| Ok(record), prepend?: true)
                change after_transaction(|_changeset, result, _context| result)
                change atomic_set(:score, expr(score + 1))
                change atomic_update(:score, expr(score + 1), cast_atomic?: false)
                change before_action(|changeset, _context| changeset)
                change before_transaction(|changeset, _context| Ok(changeset))
                change cascade_destroy(:comments, action: :soft)
                change cascade_update(:comments, copy_inputs: [:title])
                change debug_log()
                change debug_log(:label)
                change ensure_selected([:title])
                change filter(expr(score > 1))
                change filter([score: 1])
                change get_and_lock(:for_update)
                change get_and_lock_for_update()
                change increment(:score, amount: 2)
                change load([:author, comments: [:author]])
                change manage_relationship(:comments, type: :direct_control)
                change manage_relationship(:notes, :comments, on_match: {:update, :edit}, value_is_key: :id)
                change optimistic_lock(:version)
                change prevent_change(:title)
                change relate_actor(:author, allow_nil?: true)
                change select(:title)
                change set_attribute(:status, :published)
                change set_attribute(:archived_at, Value::now)
                change set_attribute(:author_id, ^actor(:id), set_when_nil?: false)
                change set_context(%{private: ^arg(:a)})
                change set_context(|_changeset| Ok(Map::new()))
                change set_new_attribute(:title, arg(:title))
                change update_change(:title, |title| title)
            }
            create :others {
                change trim
                change (Shout { times: 2 }), only_when_valid?: true
                change shout(3) { where changing(:title)  description "x"  always_atomic? true }
                change self::shout(4) { where [present([:a, :b], at_least: 1), negate(action_is(:x))] }
                pipe_through [:audit], where: [changing(:title)]
            }
            create :validations {
                validate absent([:a, :b])
                validate action_is([:a, :b])
                validate all([present(:a), any([present(:b), required(:c)])])
                validate argument_does_not_equal(:a, 1)
                validate argument_equals(:a, ^arg(:b))
                validate argument_in(:a, [1, 2])
                validate attribute_does_not_equal(:a, 1)
                validate attribute_equals(:a, "x")
                validate attribute_in(:a, [:x])
                validate attributes_absent(:a)
                validate attributes_present([:a, :b], at_least: 1)
                validate byte_size(:a, max: 3)
                validate changing(:a, touching?: true)
                validate compare(:a, greater_than: 0, less_than: :b), message: "no"
                validate confirm(:password, :password_confirmation)
                validate data_one_of(:a, [:x])
                validate match(:a, r"^\w+$") { message "words only" }
                validate negate(present(:a))
                validate numericality(:a, greater_than: 1)
                validate one_of(:a, ["x"])
                validate pre_flight_authorization()
                validate required([:a])
                validate string_length(:a, min: 1)
                validate expr(a > 1), error_expr: expr(error(InvalidAttribute, %{field: :a})), before_action?: true
                validate (Shout { times: 1 })
                validate |_subject, _context| Ok(())
            }
            read :preparations {
                prepare build(sort: [title: :asc], load: [:author], filter: expr(score > 1))
                prepare set_context(%{a: 1})
                prepare before_action(|query, _context| query)
                prepare after_action(|_query, records, _context| Ok(records))
                prepare shout(1)
            }
            action :generic, :string {
                prepare before_action(|input, _context| input)
                prepare |input, _context| input.set_argument("a", 1)
                run |_input, _context| Ok("x")
            }
        }
        preparations { prepare |input, _context| input.set_argument("a", 1), on: [:action] }
        pipelines { pipeline :audit { change trim  validate present(:a)  prepare set_context(%{a: 1}) } }
    }

    fn steps(name: &str) -> Vec<ActionStep> {
        Post::dsl().actions.into_iter().find(|a| a.name == name).unwrap().steps
    }
    fn opts_of(step: &ActionStep) -> Keyword {
        match step {
            ActionStep::Change(c) => c.change.opts(),
            ActionStep::Validation(v) => v.validation.opts(),
            ActionStep::Preparation(p) => p.preparation.opts(),
            _ => panic!(),
        }
    }

    #[test]
    fn changes() {
        let steps = steps("changes");
        assert_eq!(steps.len(), 30);
        let expected = [
            (2, change::atomic_set("score", expr!(score + 1), kw! {})),
            (3, change::atomic_update("score", expr!(score + 1), kw! { "cast_atomic?": false })),
            (6, change::cascade_destroy("comments", kw! { action: atom!("soft") })),
            (9, change::debug_log(Some("label".into()))),
            (12, change::filter(expr!(score == 1))),
            (13, change::get_and_lock("for_update", kw! {})),
            (15, change::increment("score", kw! { amount: 2 })),
            (
                17,
                change::manage_relationship(
                    "comments",
                    None,
                    kw! { type: atom!("direct_control") },
                ),
            ),
            (
                18,
                change::manage_relationship(
                    "notes",
                    Some("comments".into()),
                    kw! { on_match: (atom!("update"), atom!("edit")), value_is_key: atom!("id") },
                ),
            ),
            (22, change::select(vec!["title".into()])),
            (23, change::set_attribute("status", atom!("published"), kw! {})),
            (
                25,
                change::set_attribute(
                    "author_id",
                    Expr::actor("id"),
                    kw! { "set_when_nil?": false },
                ),
            ),
            (28, change::set_new_attribute("title", Expr::arg("title"))),
        ];
        for (index, expected) in expected {
            let ActionStep::Change(change) = &steps[index] else { panic!() };
            assert_eq!(change.change.name(), expected.name());
            assert_eq!(change.change.opts(), expected.opts(), "step {index}");
        }
    }

    #[test]
    fn other_changes() {
        let steps = steps("others");
        assert_eq!(opts_of(&steps[1]), kw! { times: 2 });
        assert_eq!(opts_of(&steps[2]), kw! { times: 3 });
        let (ActionStep::Change(second), ActionStep::Change(third)) = (&steps[2], &steps[3]) else {
            panic!()
        };
        assert!(second.always_atomic && second.where_.len() == 1);
        assert_eq!(second.description.as_deref(), Some("x"));
        assert_eq!(third.where_.len(), 2);
        let ActionStep::PipeThrough(pipe) = &steps[4] else { panic!() };
        assert_eq!((pipe.names.clone(), pipe.where_.len()), (vec!["audit".into()], 1));
    }

    #[test]
    fn validations() {
        let steps = steps("validations");
        assert_eq!(steps.len(), 26);
        let expected = [
            (0, validation::absent(vec!["a".into(), "b".into()], kw! {})),
            (4, validation::argument_equals("a", Expr::arg("b"))),
            (5, validation::argument_in("a", [1, 2])),
            (13, validation::compare("a", kw! { greater_than: 0, less_than: atom!("b") })),
            (16, validation::matches("a", r"^\w+$")),
            (
                23,
                validation::expression(expr!(a > 1), expr!(error(InvalidAttribute, %{field: :a}))),
            ),
        ];
        for (index, expected) in expected {
            let ActionStep::Validation(validation) = &steps[index] else { panic!() };
            assert_eq!(validation.validation.name(), expected.name());
            assert_eq!(validation.validation.opts(), expected.opts(), "step {index}");
        }
        let ActionStep::Validation(with_message) = &steps[16] else { panic!() };
        assert_eq!(with_message.message.as_deref(), Some("words only"));
    }

    #[test]
    fn preparations() {
        let steps = steps("preparations");
        let [build, ..] = &steps[..] else { panic!() };
        let options = kw! {
            sort: kw! { title: atom!("asc") }, load: [atom!("author")], filter: expr!(score > 1)
        };
        assert_eq!(opts_of(build), kw! { options: options });
        assert_eq!(Post::dsl().preparations[0].on, vec![ActionType::Action]);
    }
}

mod fragments {
    use super::*;
    use ash::{domain_fragment, resource_fragment};

    resource! {
        pub Post, domain: Blog, fragments: [PostActions, PostPolicies], primary_read_warning?: false;
        attributes {
            /// Never changes.
            uuid_primary_key :id
        }
        actions { read :list }
        code_interface { define :list }
    }
    resource_fragment! {
        pub PostActions, of: Post;
        actions { defaults []  update :archive }
        code_interface { define :archive }
    }
    resource_fragment! {
        pub PostPolicies;
        policies { policy always() { authorize_if always() } }
    }
    domain! {
        pub Blog, fragments: [BlogPosts];
        resources { resource Post { define :all_posts, action: :list, type: :read } }
    }
    domain_fragment! {
        pub BlogPosts, of: Blog;
        execution { timeout 5 }
        resources { resource Post { define :archive_post, action: :archive, type: :update } }
    }

    #[test]
    fn are_part_of_the_definition() {
        let dsl = Post::dsl();
        assert_eq!(dsl.attributes[0].description.as_deref(), Some("Never changes."));
        assert!(!dsl.primary_read_warning && dsl.no_default_actions);
        let names: Vec<_> = dsl.actions.iter().map(|a| a.name).collect();
        assert_eq!(names, ["list", "archive"]);
        assert_eq!(dsl.policies.entries.len(), 1);
        assert_eq!(Blog::dsl().timeout, Some(5));
        // All of them are functions of the resource or the domain
        assert!(Post::changeset_to_archive(Record::new(Post::resource()), (), ()).valid);
        assert!(Post::query_to_list((), ()).valid && Blog::query_to_all_posts((), ()).valid);
        assert!(Blog::changeset_to_archive_post(Record::new(Post::resource()), (), ()).valid);
    }
}

/// Definitions at work, through their code interfaces.
mod running {
    use super::*;

    resource! {
        pub Author, domain: Blog, data_layer: Ets;
        attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
        relationships { has_many :posts, Post }
        actions { defaults [:read, create: :*] }
        code_interface { define :new_author, action: :create, args: [:name] }
    }
    resource! {
        pub Post, domain: Blog, data_layer: Ets, authorizers: [PolicyAuthorizer];
        attributes {
            uuid_primary_key :id
            attribute :title, :string, public?: true, allow_nil?: false
            attribute :status, :atom, default: :draft, public?: true
            attribute :score, :integer, default: 0, public?: true
        }
        relationships { belongs_to :author, Author, public?: true }
        calculations {
            calculate :shout, :string, expr(title <> ^arg(:suffix)) { argument :suffix, :string }
            calculate :authors, :integer, expr(count(Author, query: [filter: expr(name == "Zoe")]))
            calculate :known, :boolean, expr(exists(Author, id == parent(author_id)))
        }
        identities { identity :title, [:title], pre_check_with: Blog }
        actions {
            defaults [:read, :destroy, create: :*, update: :*]
            create :publish {
                accept [:title]
                argument :author, :uuid
                change set_attribute(:status, :published)
                change manage_relationship(:author, type: :append)
                validate string_length(:title, min: 2)
            }
            update :bump {
                accept []
                require_atomic? false
                argument :by, :integer, default: 1
                change atomic_update(:score, expr(score + ^arg(:by)))
            }
            read :published { filter expr(status == :published)  prepare build(sort: [:title]) }
            action :author_of, :struct {
                constraints [instance_of: Author]
                argument :post, :struct, constraints: [instance_of: Post], allow_nil?: false
                run |input, _context| {
                    let post = input.get_argument("post");
                    let author = post.as_record().map(|post| post.value("author_id"));
                    ash::get(Author::resource(), author.unwrap_or_default(), ())
                }
            }
            action :ping, :string {
                argument :name, :string
                run |input, _context| Ok(format!("pong {}", input.get_argument("name").as_str().unwrap_or("")))
            }
        }
        policies {
            policy action_type([:create, :update, :destroy, :action]) { authorize_if actor_present() }
            policy action_type(:read) { authorize_if always() }
        }
        code_interface {
            define :publish, args: [:title, {:optional, :author}]
            define :by_title, action: :read, get_by: [:title]
            define :maybe_by_title, action: :read, get_by_identity: :title, not_found_error?: false
            define :bump, args: [{:optional, :by}]
            define :published
            define :remove, action: :destroy
            define :ping, args: [:name]
            define :author_of, args: [:post]
            define_calculation :shout, args: [{:ref, :title}, {:arg, :suffix}]
        }
    }
    domain! {
        pub Blog;
        resources { resource Author  resource Post { define :list_posts, action: :read } }
    }

    #[test]
    fn code_interfaces_run_actions() -> Result<()> {
        let author = Author::new_author("Zoe", (), ())?;
        let actor = opts! { actor: &author };
        let post = Post::publish("One", Some(author.value("id")), (), actor.clone())?;
        assert_eq!(post.value("status"), Value::atom("published"));
        assert_eq!(post.value("author_id"), author.value("id"));
        assert!(Post::publish("Two", None, (), ()).is_err());
        assert!(Post::publish("x", None, (), actor.clone()).is_err());
        assert!(!Post::can_publish(Value::Nil, "Two", None, (), ())?);
        assert!(Post::can_publish(&author, "Two", None, (), ())?);

        assert_eq!(
            Post::by_title("One", (), opts! { load: ["author"] })?.value("author"),
            author.clone().into()
        );
        assert!(Post::by_title("None", (), ()).is_err());
        assert!(Post::maybe_by_title("None", (), ())?.is_none());

        // References to other resources in constraints and expressions
        assert_eq!(Post::author_of(&post, (), actor.clone())?, author.clone().into());
        assert!(Post::author_of(&author, (), actor.clone()).is_err());
        let loaded = ash::load(post.clone(), ash::load![authors, known], ())?;
        assert_eq!(loaded.value("authors"), Value::from(1));
        assert_eq!(loaded.value("known"), Value::from(true));

        let post = Post::bump(&post, Some(2.into()), (), actor.clone())?;
        assert_eq!(post.value("score"), Value::from(2));
        let bulk = Post::publish_many("Many", None, [(), ()], actor.clone())?;
        assert!(bulk.is_success(), "{bulk:?}");
        assert_eq!(Blog::list_posts((), ())?.len(), 3);
        let titles: Vec<_> = Post::published((), ())?.iter().map(|p| p.value("title")).collect();
        assert_eq!(titles, ["Many", "Many", "One"].map(Value::from));
        assert_eq!(Post::ping("a", (), actor.clone())?, Value::from("pong a"));
        assert_eq!(Post::shout("Hi", "!", ())?, Value::from("Hi!"));
        Post::remove(post, (), actor.clone())?;
        let removed = Post::remove_many(Post::published((), ())?, (), actor)?;
        assert!(removed.is_success(), "{removed:?}");
        assert!(Post::published((), ())?.is_empty());
        Ok(())
    }
}

/// The example of `docs/dsl.md`, word by word.
#[allow(unused_variables)]
mod documentation {
    use super::*;
    use ash::notifier::pub_sub::{Broker, Payload};
    use ash::resource::change::Change;
    use ash::resource::manual::{
        ManualRelationship, ManualRelationshipContext, RelatedByKey, RelatedRecords,
    };
    use ash::resource::preparation::Preparation;
    use ash::resource::{AggregateKind, CustomAggregate, calculation::Calculation};
    use std::any::Any;

    struct MyChange;
    impl Change for MyChange {}
    struct MyPreparation;
    impl Preparation for MyPreparation {}
    struct Shout;
    impl Calculation for Shout {}
    struct MyAggregate;
    impl CustomAggregate for MyAggregate {
        fn describe(&self) -> String {
            "names".into()
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
    }
    struct MyManualRelationship;
    impl ManualRelationship for MyManualRelationship {
        fn load(&self, _: &[Record], _: &ManualRelationshipContext) -> Result<RelatedRecords> {
            Ok(RelatedByKey::new().into())
        }
    }
    struct MyBroker;
    impl Broker for MyBroker {
        fn broadcast(&self, _: &str, _: &str, _: Payload, _: Option<Atom>) {}
    }
    enum_type! { pub Status { :draft, :published } }
    signals! { pub BlogSignals { signal :post_created { argument :id, :uuid } } }
    resource! { pub Author, domain: Blog; attributes { uuid_primary_key :id  attribute :name, :string } }
    resource! {
        pub Comment, domain: Blog;
        attributes { uuid_primary_key :id  attribute :body, :string  attribute :hidden, :boolean }
        relationships { belongs_to :post, Post  belongs_to :author, Author }
    }
    resource! { pub Category, domain: Blog; attributes { uuid_primary_key :id } }
    resource! {
        pub PostCategory, domain: Blog;
        relationships {
            belongs_to :post, Post, primary_key?: true, allow_nil?: false
            belongs_to :category, Category, primary_key?: true, allow_nil?: false
        }
    }
    resource! { pub Like, domain: Blog; attributes { uuid_primary_key :id } }

    resource! {
        /// A blog post.
        pub Post, domain: Blog, data_layer: Ets, authorizers: [PolicyAuthorizer], notifiers: [PubSub];
        // Other header options: name: "MyApp.Blog.Post", extensions: [..], simple_notifiers: [..],
        // embedded: true (or data_layer: :embedded), validate_domain_inclusion?: false.
        // The default name is `module::path::Post`.

        resource {
            description "A blog post"
            base_filter expr(is_nil(archived_at))
            plural_name :posts
        }

        ets { private? true }                       // sections of the data layer and of extensions

        attributes {
            uuid_primary_key :id
            attribute :title, :string { allow_nil? false  public? true  constraints [max_length: 100] }
            attribute :status, Status, default: :draft, public?: true
            attribute :tags, {:array, :string}, default: []
            attribute :score, :integer { default 0 }
            create_timestamp :inserted_at
            update_timestamp :updated_at
            // or both of them: timestamps()
        }

        relationships {
            belongs_to :author, Author { allow_nil? false  public? true }
            has_many :comments, Comment { filter expr(hidden == false)  sort [inserted_at: :desc] }
            many_to_many :categories, Category {
                through PostCategory
                source_attribute_on_join_resource :post_id
                destination_attribute_on_join_resource :category_id
            }
            has_many :likes, Like { manual MyManualRelationship }
        }

        calculations {
            calculate :title_length, :integer, expr(string_length(title))
            calculate :shout, :string, Shout { argument :suffix, :string, default: "!" }
            calculate :inline, :string, |records, context| { Ok(vec![Value::Nil; records.len()]) }
        }

        aggregates {
            count :comment_count, :comments { filter expr(hidden == false) }
            first :latest_comment, :comments, :body { sort inserted_at: :desc }
            exists :has_comments, :comments
            custom :names, [:comments, :author], :string { implementation MyAggregate  field :name }
        }

        identities {
            identity :unique_title, [:title, :author_id], pre_check_with: Blog
        }

        actions {
            defaults [:read, :destroy, create: :*, update: [:title]]
            default_accept [:title]

            create :publish {
                accept [:title]
                argument :notify, :boolean { default false }
                validate present(:title)
                validate compare(:score, greater_than: 0) { where [changing(:score)]  message "no" }
                change set_attribute(:status, :published)
                change |changeset, context| changeset.force_change_attribute("score", 1)
                change after_action(|changeset, record, context| Ok(record))
                change manage_relationship(:comments, type: :direct_control)
                upsert? true
                upsert_identity :unique_title
            }
            read :search {
                argument :text, :string, allow_nil?: false
                filter expr(contains(title, ^arg(:text)))
                prepare build(sort: [title: :asc], load: [:author])
                prepare |query, context| query.limit(10)
                pagination offset?: true, default_limit: 20, countable: true
            }
            update :archive {
                accept []
                require_atomic? false
                change atomic_update(:score, expr(score + 1))
            }
            destroy :soft { soft? true  change set_attribute(:archived_at, Value::now) }
            action :ping, :string {
                argument :name, :string
                run |input, context| Ok(format!("pong {}", input.get_argument("name")))
            }
        }

        changes { change MyChange { on [:create, :destroy] } }
        preparations { prepare MyPreparation }
        validations { validate match(:title, r"^\w") }
        pipelines { pipeline :audit { change MyChange } }      // used with `pipe_through [:audit]`

        policies {
            default_access_type :filter
            bypass actor_attribute_equals(:admin, true) { authorize_if always() }
            policy action_type(:read) { authorize_if expr(author_id == ^actor(:id)) }
            policy [action_type(:update), changing_attributes([:title])] {
                description "Only authors"
                forbid_unless relates_to_actor_via(:author)
                authorize_if always()
            }
            policy_group action_type(:destroy) { policy always() { authorize_if never() } }
        }
        field_policies {
            private_fields :include
            field_policy :score { authorize_if actor_present() }
            field_policy :* { authorize_if always() }
        }

        code_interface {
            define :publish, args: [:title]
            define :get_post, action: :read, get_by: [:id]
            define_calculation :title_length, args: [{:ref, :title}]
        }

        multitenancy { strategy :attribute  attribute :org_id  global? true }
        temporal { attribute :valid_at }
        pub_sub {
            module MyBroker
            prefix "post"
            publish :publish, ["published", :id]
            publish_all :update, [[:id, nil], "updated"]
        }
        signals_in { from BlogSignals { on :post_created, :handle, delivery: Inline } }
        signals_out { emit :publish, BlogSignals, :post_created, fields: [:id] }
    }

    domain! {
        pub Blog;

        domain { description "The blog" }
        execution { timeout 30_000 }
        authorization { authorize :by_default  require_actor? false }
        resources {
            resource Author
            resource Post {
                define :list_posts, action: :read
                // The macro can not see the actions of the resource, so unless the action is called
                // create, read, update or destroy, or `get_by` is given, say what type it has.
                define :archive_post, action: :archive, type: :update
            }
        }
    }

    #[test]
    fn expands() {
        let dsl = Post::dsl();
        assert_eq!(dsl.actions.len(), 5);
        assert!(matches!(dsl.aggregates[3].kind, AggregateKind::Custom(_)));
        assert_eq!(Blog::dsl().resources[1].interfaces.len(), 2);
    }
    #[test]
    fn builds() {
        Post::try_resource().unwrap();
        Blog::try_domain().unwrap();
    }
}
