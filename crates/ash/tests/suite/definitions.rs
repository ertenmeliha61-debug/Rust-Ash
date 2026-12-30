//! What becomes of definitions, and what can be asked about them.

use ash::page::PageType;
use ash::prelude::*;
use ash::resource::*;
use ash::sort::{SortInput, SortOrder};

domain! { pub TestDomain, name: "DefinitionsTest.Domain"; resources { allow_unregistered? true } }

fn atoms(names: &[&str]) -> Vec<Atom> {
    names.iter().map(|name| Atom::new(name)).collect()
}

mod entities {
    use super::*;

    /// How many there are, as a text.
    struct Tally;
    impl CustomAggregate for Tally {
        fn describe(&self) -> String {
            "tally".into()
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }

    resource! {
        pub Post, name: "DefinitionsTest.Post", domain: TestDomain, data_layer: Ets;
        resource { atomic_validation_default_target_attribute :title }
        ets { private? true }
        actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
        attributes {
            uuid_primary_key :id
            uuid_v7_primary_key :other_id
            attribute :another_id, :uuid_v7
            attribute :title, :string, public?: true
            attribute :authors, {:array, :string}, public?: true
            attribute :points, :integer
        }
        relationships {
            has_many :comments, Comment, public?: true, default_sort: [text: :desc]
            has_many :recent, Comment { sort text: :desc  offset 1  limit 10 }
            has_one :previous, Comment { sort text: :desc  offset 1  public? true }
            has_one :cover, Cover
            many_to_many :tags, Tag {
                through PostTag
                public? true
                default_sort [label: :desc]
            }
            many_to_many :hidden_tags, Tag { through PostTag }
        }
        aggregates {
            count :comment_count, :comments, public?: true, description: "how many"
            count :hidden_count, :comments
            sum :like_count, :comments, :like_count
        }
        calculations {
            calculate :title_and_id, :string, concat([:title, :id]) {
                public? true
                description "both"
            }
            calculate :hidden_calculation, :string, concat([:title, :id], " ")
        }
        identities {
            identity :unique_title, [:title, :points], description: "one of each",
                field_names: [:points], pre_check_with: TestDomain
        }
        validations {
            validate present([:title, :points], at_least: 1), description: "one of them"
        }
    }
    resource! {
        pub Comment, name: "DefinitionsTest.Comment", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read] }
        attributes { uuid_primary_key :id  attribute :text, :string, public?: true }
        relationships {
            belongs_to :post, Post, public?: true, default_sort: [title: :desc]
            has_many :likes, Like
        }
        aggregates {
            first :post_title, :post, :title, public?: true
            first :post_authors, :post, :authors, public?: true
            count :like_count, :likes
            custom :like_tally, :likes, :string { implementation Tally }
        }
        calculations {
            calculate :formatted, :string, expr("Post title: " <> post_title), public?: true
        }
    }
    resource! {
        pub Like, name: "DefinitionsTest.Like", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read] }
        attributes { uuid_primary_key :id }
        relationships { belongs_to :comment, Comment }
    }
    resource! {
        pub Cover, name: "DefinitionsTest.Cover", domain: TestDomain, data_layer: Ets;
        attributes { uuid_primary_key :id }
        relationships { belongs_to :post, Post }
    }
    resource! {
        pub Tag, name: "DefinitionsTest.Tag", domain: TestDomain, data_layer: Ets;
        attributes { uuid_primary_key :id  attribute :label, :string, public?: true }
    }
    resource! {
        pub PostTag, name: "DefinitionsTest.PostTag", domain: TestDomain, data_layer: Ets;
        relationships {
            belongs_to :post, Post, primary_key?: true, allow_nil?: false
            belongs_to :tag, Tag, primary_key?: true, allow_nil?: false
        }
    }

    #[test]
    fn attributes_of_time_ordered_ids() {
        let post = Post::resource();
        let other_id = post.attribute("other_id").unwrap();
        assert_eq!(other_id.type_, TypeRef::from("uuid_v7"));
        assert!(other_id.primary_key && other_id.public && other_id.sortable);
        assert!(!other_id.writable);
        let another_id = post.attribute("another_id").unwrap();
        assert_eq!(another_id.type_, TypeRef::from("uuid_v7"));
        assert!(!another_id.primary_key && !another_id.public && another_id.sortable);
        assert!(another_id.writable);
        let public: Vec<Atom> = post.public_attributes().map(|a| a.name).collect();
        assert_eq!(public, atoms(&["id", "other_id", "title", "authors"]));
    }

    #[test]
    fn relationships() {
        let post = Post::resource();
        let public: Vec<Atom> = post.public_relationships().map(|r| r.name).collect();
        assert_eq!(public, atoms(&["comments", "previous", "tags"]));
        assert!(post.relationship("nope").is_none());
        assert!(post.public_relationship("recent").is_none());

        let comments = post.public_relationship("comments").unwrap();
        let sort = |field: &str| Some(SortInput::from((field, SortOrder::Desc)));
        assert_eq!(comments.default_sort, sort("text"));
        assert!(comments.sort.is_none());
        let recent = post.relationship("recent").unwrap();
        assert_eq!((recent.offset, recent.limit), (Some(1), Some(10)));
        assert_eq!(recent.sort, sort("text"));
        // Only the first one of many related records
        let previous = post.relationship("previous").unwrap();
        assert!(previous.offset == Some(1) && previous.from_many);
        assert!(!post.relationship("cover").unwrap().from_many);

        let tags = post.public_relationship("tags").unwrap();
        assert_eq!(tags.default_sort, sort("label"));
        assert_eq!(
            (tags.type_, tags.cardinality()),
            (RelationshipType::ManyToMany, Cardinality::Many)
        );
        assert_eq!(tags.through, Some(ash::ResourceRef::of::<PostTag>()));
        assert!(post.public_relationship("hidden_tags").is_none());

        let of_comment = Comment::resource().public_relationship("post").unwrap();
        assert_eq!(of_comment.default_sort, sort("title"));
        assert_eq!(of_comment.cardinality(), Cardinality::One);
        let through_both = post.public_relationship_at(&atoms(&["comments", "post"])).unwrap();
        assert_eq!(through_both.type_, RelationshipType::BelongsTo);
    }

    #[test]
    fn identities_and_validations() {
        let [identity] = Post::resource().identities() else { panic!() };
        assert_eq!(
            (identity.name, &identity.keys),
            (atom!("unique_title"), &atoms(&["title", "points"]))
        );
        assert_eq!(identity.description.as_deref(), Some("one of each"));
        assert_eq!(identity.field_names, Some(atoms(&["points"])));

        let validations: Vec<_> = Post::resource().validations(ActionType::Create).collect();
        let [validation] = &validations[..] else { panic!() };
        assert_eq!(validation.validation.name(), "Ash.Resource.Validation.Present");
        let opts = validation.validation.opts();
        assert_eq!(opts.get("attributes"), Some(&list![atom!("title"), atom!("points")]));
        assert_eq!(opts.get("at_least"), Some(&1.into()));
        assert_eq!(validation.description.as_deref(), Some("one of them"));
    }

    #[test]
    fn aggregates() {
        let post = Post::resource();
        let names: Vec<Atom> = post.aggregates().iter().map(|a| a.name).collect();
        assert_eq!(names, atoms(&["comment_count", "hidden_count", "like_count"]));
        let public: Vec<Atom> = post.public_aggregates().map(|a| a.name).collect();
        assert_eq!(public, atoms(&["comment_count"]));
        let count = post.public_aggregate("comment_count").unwrap();
        assert_eq!(count.kind, AggregateKind::Count);
        assert_eq!(count.target, AggregateTarget::Relationship(atoms(&["comments"])));
        assert_eq!(count.description.as_deref(), Some("how many"));
        assert!(post.aggregate("hidden_count").is_some_and(|aggregate| !aggregate.public));
        assert!(post.public_aggregate("hidden_count").is_none());
        assert!(post.aggregate("nope").is_none());
    }

    #[test]
    fn aggregates_of_aggregates_have_a_type() {
        let (post, comment) = (Post::resource(), Comment::resource());
        post.verify().unwrap();
        let sum = post.aggregate("like_count").unwrap();
        assert_eq!(post.aggregate_type(sum).unwrap().0, "integer".into());
        let query = Query::new(post).load("like_count");
        assert_eq!(query.aggregates[&Value::atom("like_count")].type_, Some("integer".into()));

        // Custom ones always say what their type is
        let first_of = |field: &str| AggregateDef {
            field: Some(Atom::new(field)),
            ..AggregateDef::new(
                "first",
                AggregateKind::First,
                AggregateTarget::Resource(comment.into()),
            )
        };
        assert_eq!(post.aggregate_type(&first_of("like_tally")).unwrap().0, "string".into());
        let error = post.aggregate_type(&first_of("nope")).unwrap_err().to_string();
        assert!(error.contains("Must provide field type for first"), "{error}");
    }

    #[test]
    fn calculations() {
        let post = Post::resource();
        let names: Vec<Atom> = post.calculations().iter().map(|c| c.name).collect();
        assert_eq!(names, atoms(&["title_and_id", "hidden_calculation"]));
        let public: Vec<Atom> = post.public_calculations().map(|c| c.name).collect();
        assert_eq!(public, atoms(&["title_and_id"]));
        let both = post.public_calculation("title_and_id").unwrap();
        assert_eq!(both.calculation.name(), "Ash.Resource.Calculation.Concat");
        let keys = kw! { keys: list![atom!("title"), atom!("id")], separator: "" };
        assert_eq!(both.calculation.opts(), keys);
        assert_eq!(both.description.as_deref(), Some("both"));
        assert!(post.calculation("hidden_calculation").is_some());
        assert!(post.public_calculation("hidden_calculation").is_none());
        assert!(post.calculation("nope").is_none());
    }

    #[test]
    fn all_fields() {
        let sorted = |fields: Vec<Field>| {
            let mut names: Vec<Atom> = fields.iter().map(Field::name).collect();
            names.sort();
            names
        };
        let comment = Comment::resource();
        assert_eq!(
            sorted(comment.public_fields()),
            atoms(&["formatted", "id", "post", "post_authors", "post_id", "post_title", "text"])
        );
        let private = ["like_count", "like_tally", "likes"];
        let mut all = sorted(comment.public_fields());
        all.extend(atoms(&private));
        all.sort();
        assert_eq!(sorted(comment.fields()), all);
        for name in private {
            assert!(comment.public_field(name).is_none() && comment.field(name).is_some());
        }
        // The relationship to the join resource is one of the fields, too
        assert!(Post::resource().field("tags_join_assoc").is_some());
        assert!(Post::resource().public_field("tags_join_assoc").is_none());
    }

    #[test]
    fn sortable_fields() {
        for (resource, field, expected) in [
            (Post::resource(), "title", true),
            (Post::resource(), "points", true),
            (Post::resource(), "authors", false),
            (Post::resource(), "tags", false),
            (Post::resource(), "comments", false),
            (Post::resource(), "previous", false),
            (Post::resource(), "comment_count", true),
            (Comment::resource(), "post", false),
            (Comment::resource(), "post_title", true),
            (Comment::resource(), "post_authors", false),
            (Comment::resource(), "formatted", true),
        ] {
            assert_eq!(resource.sortable(field, false), expected, "{field}");
        }
        assert!(!Post::resource().sortable("points", true));
        // Keysets only have values of fields that a filter can compare on its own
        let in_keysets = |field| Comment::resource().sortable_with(field, false, PageType::Keyset);
        assert!(in_keysets("text") && !in_keysets("post_title") && !in_keysets("formatted"));
    }

    #[test]
    fn settings() {
        let post = Post::resource();
        assert_eq!(post.data_layer().name(), "Ash.DataLayer.Ets");
        let target = |resource: Resource| resource.dsl.atomic_validation_default_target_attribute;
        assert_eq!((target(post), target(Tag::resource())), (Some(atom!("title")), None));
    }

    #[test]
    fn plain_actions() {
        for action in [
            Action::create("create"),
            Action::read("read"),
            Action::update("update"),
            Action::destroy("destroy"),
        ] {
            let (name, type_) = (action.name, action.type_);
            assert_eq!(name, type_.as_str());
            let resource = ResourceDsl::new(format!("DefinitionsTest.Plain.{name}").as_str())
                .tap(|dsl| dsl.data_layer = Some(&Ets))
                .add(Attribute::uuid_primary_key("id"))
                .add(action)
                .build()
                .unwrap();
            let [action] = resource.actions() else { panic!("{name}") };
            assert_eq!((action.name, action.type_, action.primary), (name, type_, false));
        }
        for type_ in [ActionType::Create, ActionType::Read, ActionType::Update, ActionType::Destroy]
        {
            assert!(Post::resource().primary_action(type_).is_some_and(|action| action.primary));
        }
    }
}

mod accepted_attributes {
    use super::*;

    fn accepted(default: Accept, actions: &[(&str, Option<Accept>)]) -> Vec<Vec<Atom>> {
        let name = format!("DefinitionsTest.Accept.{default:?}");
        let mut dsl = ResourceDsl::new(name.as_str())
            .tap(|dsl| {
                dsl.data_layer = Some(&Ets);
                dsl.default_accept = Some(default);
            })
            .add(Attribute::uuid_primary_key("id"))
            .add(Attribute { public: true, ..Attribute::new("first_name", "string") })
            .add(Attribute { public: true, ..Attribute::new("last_name", "string") })
            .add(Attribute::new("secret", "string"));
        for (name, accept) in actions {
            dsl = dsl.add(Action::create(*name).tap(|action| action.accept = accept.clone()));
        }
        let resource = dsl.build().unwrap();
        let accepted = |(name, _): &(&str, _)| resource.action(*name).unwrap().accepted().to_vec();
        actions.iter().map(accepted).collect()
    }

    #[test]
    fn have_a_default() {
        let actions = [
            ("default", None),
            ("none", Some(Accept::Names(vec![]))),
            ("one", Some(["first_name"].into())),
            ("private", Some(["secret"].into())),
            ("all", Some(Accept::All)),
            ("more", Some(["*", "secret"].into())),
        ];
        let expected = |default: &[&str]| {
            [
                atoms(default),
                vec![],
                atoms(&["first_name"]),
                atoms(&["secret"]),
                atoms(&["first_name", "last_name"]),
                atoms(&["first_name", "last_name", "secret"]),
            ]
        };
        assert_eq!(accepted(["last_name"].into(), &actions), expected(&["last_name"]));
        assert_eq!(accepted(Accept::Names(vec![]), &actions), expected(&[]));
        assert_eq!(accepted(Accept::All, &actions), expected(&["first_name", "last_name"]));
    }
}

mod pipelines {
    use super::*;

    resource! {
        pub Piped, name: "DefinitionsTest.Piped", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :score, :integer, public?: true, default: 0
            attribute :state, :atom, public?: true
        }
        pipelines {
            pipeline :full {
                change set_attribute(:score, 1)
                validate present(:name)
                prepare build(sort: [:name])
            }
            pipeline :score { change set_attribute(:score, 1) }
            pipeline :activate { change set_attribute(:state, :active) }
            pipeline :guarded { change set_attribute(:score, 99), where: present(:state) }
            pipeline :hook {
                change after_action(|_changeset, record, _context| Ok(record.with("score", 1)))
            }
        }
        actions {
            default_accept [:name]
            create :with_full { pipe_through [:full]  change set_attribute(:state, :created) }
            read :read_with_full { pipe_through [:full] }
            create :several {
                pipe_through [:score, :activate]
                change set_attribute(:name, "from_action")
            }
            create :between {
                change set_attribute(:state, :before)
                pipe_through [:score]
                change set_attribute(:name, "after")
            }
            create :twice {
                pipe_through [:score]
                pipe_through [:activate], where: present(:name)
            }
            create :conditional { pipe_through [:full], where: present(:state) }
            create :two_conditions { pipe_through [:guarded], where: present(:name) }
            create :hooked { pipe_through [:hook] }
        }
    }

    /// What a step does, and how many conditions it has.
    fn steps(action: &str) -> Vec<(String, usize)> {
        let step = |step: &ActionStep| match step {
            ActionStep::Change(change) => {
                let opts = change.change.opts();
                let (attribute, value) = (opts.get("attribute"), opts.get("value"));
                let text = match (attribute, value) {
                    (Some(attribute), Some(value)) => format!("{attribute} = {value}"),
                    _ => change.change.name().to_string(),
                };
                (text, change.where_.len())
            }
            ActionStep::Validation(validation) => {
                let attributes = validation.validation.opts().get("attributes").cloned();
                let name = validation.validation.name();
                (format!("{name}: {:?}", attributes.unwrap()), validation.where_.len())
            }
            ActionStep::Preparation(preparation) => {
                let options = preparation.preparation.opts().get("options").cloned();
                let name = preparation.preparation.name();
                (format!("{name}: {:?}", options.unwrap()), preparation.where_.len())
            }
            _ => panic!("only pipelines have other steps"),
        };
        Piped::resource().action(action).unwrap().steps.iter().map(step).collect()
    }
    #[track_caller]
    fn assert_steps(action: &str, expected: &[(&str, usize)]) {
        let expected: Vec<_> = expected.iter().map(|(step, n)| (step.to_string(), *n)).collect();
        assert_eq!(steps(action), expected);
    }
    const NAME_IS_PRESENT: &str = "Ash.Resource.Validation.Present: [:name]";

    #[test]
    fn actions_take_the_steps_that_fit() {
        let writing = [("score = 1", 0), (NAME_IS_PRESENT, 0), ("state = created", 0)];
        assert_steps("with_full", &writing);
        let sorting = "Ash.Resource.Preparation.Build: [sort: [:name]]";
        assert_steps("read_with_full", &[(sorting, 0), (NAME_IS_PRESENT, 0)]);
    }

    #[test]
    fn steps_are_in_the_order_of_the_action() {
        assert_steps(
            "several",
            &[("score = 1", 0), ("state = active", 0), ("name = from_action", 0)],
        );
        assert_steps("between", &[("state = before", 0), ("score = 1", 0), ("name = after", 0)]);
    }

    #[test]
    fn conditions_are_added_to_every_step() {
        assert_steps("twice", &[("score = 1", 0), ("state = active", 1)]);
        assert_steps("conditional", &[("score = 1", 1), (NAME_IS_PRESENT, 1)]);
        assert_steps("two_conditions", &[("score = 99", 2)]);
        let action = Piped::resource().action("two_conditions").unwrap();
        let [ActionStep::Change(change)] = &action.steps[..] else { panic!() };
        let about = |at: usize| change.where_[at].opts().get("attributes").cloned().unwrap();
        assert_eq!((about(0), about(1)), (list![atom!("name")], list![atom!("state")]));
    }

    #[test]
    fn hooks_of_a_pipeline_run() {
        assert_steps("hooked", &[("Ash.Resource.Change.AfterAction", 0)]);
        let input = map! { name: "a" };
        let record = ash::create_input(Piped, input, opts! { action: "hooked" }).unwrap();
        assert_eq!(record["score"], 1.into());
    }

    #[test]
    fn can_be_found() {
        let resource = Piped::resource();
        let names: Vec<Atom> = resource.pipelines().iter().map(|pipeline| pipeline.name).collect();
        assert_eq!(names, atoms(&["full", "score", "activate", "guarded", "hook"]));
        let score = resource.pipeline("score").unwrap();
        assert_eq!((score.name, score.steps.len()), (atom!("score"), 1));
        assert!(resource.pipeline("nope").is_none());
    }

    #[test]
    fn validations_have_to_support_the_action() {
        use ash::resource::validation::builtins::data_one_of;
        let dsl = ResourceDsl::new("DefinitionsTest.UnsupportedValidation")
            .add(Attribute::uuid_primary_key("id"))
            .add(Attribute { public: true, ..Attribute::new("name", "string") })
            .add(Pipeline {
                name: atom!("changeset_only"),
                description: None,
                steps: vec![ActionStep::Validation(ValidationDef::new(data_one_of(
                    "name",
                    vec!["a", "b"],
                )))],
            })
            .add(Action::read("bad_read").tap(|action| {
                let pipe = PipeThrough { names: atoms(&["changeset_only"]), where_: vec![] };
                action.steps.push(ActionStep::PipeThrough(pipe));
            }));
        let error = dsl.build().unwrap_err().to_string();
        assert!(error.contains("does not support"), "{error}");
    }
}

/// Changes of attributes that are not input themselves.
mod changes_with_arguments {
    use super::*;

    resource! {
        pub Job, name: "DefinitionsTest.Job", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id  attribute :job_id, :integer }
        actions {
            defaults [:read, create: []]
            update :update_job {
                argument :id_of_job, :integer, allow_nil?: false
                change atomic_update(:job_id, expr(^arg(:id_of_job)))
            }
            update :set_job {
                argument :id_of_job, :integer, allow_nil?: false
                change set_attribute(:job_id, arg(:id_of_job))
            }
        }
        code_interface {
            define :create
            define :update_job, args: [:id_of_job]
            define :set_job, args: [:id_of_job]
        }
    }

    #[test]
    fn do_not_need_to_be_accepted() {
        let job = Job::create((), ()).unwrap();
        assert_eq!(Job::update_job(&job, 123, (), ()).unwrap()["job_id"], 123.into());
        assert_eq!(Job::set_job(&job, 124, (), ()).unwrap()["job_id"], 124.into());
        assert_eq!(ash::reload(&job, ()).unwrap()["job_id"], 124.into());
    }
}
