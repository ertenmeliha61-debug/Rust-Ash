//! Tests for reading with sorts and distinct: what policies apply to them, and which calculations
//! they can use.

use ash::expr::EvalOpts;
use ash::prelude::*;
use ash::resource::calculation::Calculation;
use ash::sort::runtime::runtime_sort;
use ash::sort::{self, SortInput, SortOrder};
use ash::{BulkStatus, CalculationContext};

domain! {
    pub Sorted;
    resources { allow_unregistered? true }
}

/// Needs to know which field to use from the context of the query.
struct ContextDependent;
impl Calculation for ContextDependent {
    fn has_expression(&self) -> bool {
        true
    }
    fn expression(&self, context: &CalculationContext) -> Expr {
        match context.source_context.get_atom("sort_field").and_then(Value::as_atom) {
            Some(field) => Expr::field(field),
            None => panic!("requires :sort_field in the source context"),
        }
    }
}
/// Needs the actor to build its expression.
struct ActorTitle;
impl Calculation for ActorTitle {
    fn has_expression(&self) -> bool {
        true
    }
    fn expression(&self, context: &CalculationContext) -> Expr {
        let id = context.actor().get_field("id").cloned().expect("needs an actor");
        expr!(title <> ^id)
    }
}

resource! {
    pub Post, domain: Sorted, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    relationships { belongs_to :author, PolicyAuthor, public?: true, attribute_public?: true }
    calculations {
        calculate :context_dependent, :string, ContextDependent, public?: true
        calculate :of_actor, :boolean, expr(title == ^actor(:title)), public?: true
        calculate :of_context, :boolean, expr(title == ^context(:title)), public?: true
        calculate :first_title_word, :string, expr(at(string_split(title, " ", trim?: true), 0)) {
            public? true
        }
        calculate :second_title_word, :string, expr(at(string_split(title, " ", trim?: true), 1)) {
            public? true
        }
    }
}
resource! {
    pub ArgumentPost, domain: Sorted, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:create]
        read :read {
            primary? true
            argument :since, :integer, allow_nil?: false
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
}
resource! {
    pub PolicyAuthor, domain: Sorted, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :nickname, :string, public?: true
        attribute :hidden, :boolean, default: false, sortable?: false
        attribute :nickname_hidden, :boolean, default: false, sortable?: false
    }
    policies { policy always() { authorize_if expr(hidden == false) } }
    field_policies {
        field_policy :nickname { authorize_if expr(nickname_hidden == false) }
        field_policy :* { authorize_if always() }
    }
    actions { defaults [:read, create: [:name, :nickname, :hidden, :nickname_hidden]] }
}
resource! {
    pub NicknameAuthor, domain: Sorted, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :nickname, :string, public?: true
        attribute :nickname_hidden, :boolean, default: false, sortable?: false
    }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy :nickname { authorize_if expr(nickname_hidden == false) }
        field_policy :* { authorize_if always() }
    }
    actions { defaults [:read, create: [:nickname, :nickname_hidden]] }
}
resource! {
    pub PolicyPost, domain: Sorted, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :internal_rank, :string, sortable?: false
    }
    relationships {
        belongs_to :author, PolicyAuthor, public?: true, attribute_public?: true
        belongs_to :nickname_author, NicknameAuthor, public?: true, attribute_public?: true
    }
    calculations {
        calculate :author_name, :string, expr(author.name), public?: true, authorize?: true
        calculate :ranked_title, :string, expr(title <> internal_rank), public?: true
        calculate :actor_title, :string, ActorTitle, public?: true
    }
    actions { default_accept :*  defaults [:read, :destroy, create: :*] }
}

fn create<T: ResourceModule>(_: T, input: Map) -> Record {
    ash::create_input(T::resource(), input, opts! { authorize: false }).unwrap()
}
fn actor() -> Opts {
    opts! { actor: map! { id: "actor" } }
}
fn values(query: Query, field: &str, opts: Opts) -> Vec<String> {
    let records = ash::read(query, opts).unwrap();
    records.iter().map(|record| record[field].to_string()).collect()
}
fn titles(query: Query) -> Vec<String> {
    values(query, "title", ().into())
}
fn posts() -> Query {
    Query::new(Post::resource())
}

mod source_context {
    use super::*;

    #[test]
    fn is_only_needed_when_the_query_runs() {
        for title in ["b", "a"] {
            create(Post, map! { title: title });
        }
        assert!(posts().sort("context_dependent").valid);
        let query = posts().set_context(map! { sort_field: atom!("title") });
        assert_eq!(titles(query.clone().sort("context_dependent")), ["a", "b"]);
        assert_eq!(titles(query.sort("-context_dependent")), ["b", "a"]);
        let query = posts().sort("context_dependent");
        assert_eq!(titles(query.set_context(map! { sort_field: atom!("title") })), ["a", "b"]);
    }
}

mod input {
    use super::*;

    #[test]
    fn other_values_are_invalid() {
        for value in [5.into(), map! { ("title"): "asc" }.into(), map! {}.into()] {
            let error = SortInput::from_value(&value).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidSort);
            assert_eq!(error.get("sort"), Some(&value));
        }
        let item = map! { ("field"): "title" };
        let error = SortInput::from_value(&list![item.clone()]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidSort);
        assert_eq!(error.get("sort"), Some(&item.into()));
    }
    #[test]
    fn related_ids() {
        let mut ids: Vec<String> = (0..3)
            .map(|_| {
                let author = create(PolicyAuthor, map! {})["id"].clone();
                create(Post, map! { author_id: author.clone() });
                author.to_string()
            })
            .collect();
        ids.sort();
        let opts = || opts! { authorize: false };
        for sort in ["author.id", "author_id"] {
            assert_eq!(values(posts().sort_input(sort), "author_id", opts()), ids);
        }
        ids.reverse();
        assert_eq!(values(posts().sort_input("-author.id"), "author_id", opts()), ids);
    }
    #[test]
    fn errors_never_suggest_the_field_they_are_about() {
        let fields = sort::sortable_fields(PolicyPost::resource());
        assert!(fields.contains(&atom!("ranked_title")));
        let query = Query::new(PolicyPost::resource()).sort_input("ranked_title");
        let error = ash::read(query, ()).unwrap_err();
        let error = error.find(ErrorKind::UnsortableField).unwrap();
        let suggested = error.get("sortable_fields").and_then(Value::as_list).unwrap();
        assert!(suggested.contains(&atom!("title").into()), "{suggested:?}");
        assert!(!suggested.contains(&atom!("ranked_title").into()), "{suggested:?}");
    }
}

mod in_memory {
    use super::*;

    fn post(id: impl Into<Value>, title: &str) -> Record {
        Record::build(Post::resource(), map! { id: id.into(), title: title })
    }
    fn sorted(records: &[&Record], sort: &str, domain: Option<Domain>) -> Vec<String> {
        let query = Query::new(records[0].resource).sort(sort);
        assert_eq!(query.errors, []);
        let opts = EvalOpts { domain, ..Default::default() };
        let records = records.iter().copied().cloned().collect();
        let sorted = runtime_sort(records, &query.sort, &opts).unwrap();
        sorted.iter().map(|record| record["title"].to_string()).collect()
    }

    #[test]
    fn records_are_kept_apart() {
        let (a, b, c) = (post("1", "a"), post("2", "b"), post("3", "c"));
        assert_eq!(sorted(&[&a, &b, &c], "-title", None), ["c", "b", "a"]);
        // Even without a key, or with the same one
        let (x, y) = (post(Value::Nil, "x"), post(Value::Nil, "y"));
        assert_eq!(sorted(&[&y, &x], "title", None), ["x", "y"]);
        let (x, y) = (post("1", "x"), post("1", "y"));
        assert_eq!(sorted(&[&x, &y, &c], "-title", None), ["y", "x", "c"]);
    }
    #[test]
    fn values_that_records_hold_are_not_read_again() {
        // The primary read action needs an argument, so reading would fail
        let records = ["b", "a"].map(|title| create(ArgumentPost, map! { title: title }));
        let records: Vec<&Record> = records.iter().collect();
        assert_eq!(sorted(&records, "title", Some(Sorted::domain())), ["a", "b"]);
    }
}

mod policies {
    use super::*;

    /// The author of "by a" is hidden, so it can not be read. The author of "by y" can be read, but
    /// its nickname is hidden by a field policy. Each nickname author can be read, and only the
    /// nickname of the one of "by y" is hidden.
    fn seed() {
        for (title, author) in [
            ("by z", map! { name: "z", nickname: "zz" }),
            ("by y", map! { name: "y", nickname: "aa", nickname_hidden: true }),
            ("by a", map! { name: "a", nickname: "a", hidden: true }),
        ] {
            let mut nickname = author.clone();
            nickname.remove_name("name");
            nickname.remove_name("hidden");
            let nickname_author = create(NicknameAuthor, nickname);
            let author = create(PolicyAuthor, author);
            create(
                PolicyPost,
                map! {
                    title: title,
                    author_id: author["id"].clone(),
                    nickname_author_id: nickname_author["id"].clone(),
                },
            );
        }
    }
    fn posts() -> Query {
        Query::new(PolicyPost::resource())
    }
    fn authors() -> Query {
        Query::new(PolicyAuthor::resource())
    }
    fn titles(query: Query) -> Vec<String> {
        values(query, "title", actor())
    }

    #[test]
    fn only_what_the_actor_can_see_affects_the_order() {
        seed();
        assert_eq!(titles(posts().sort_input("author.name")), ["by y", "by z", "by a"]);
        assert_eq!(titles(posts().sort_input("author_name")), ["by y", "by z", "by a"]);
        let nicknames = posts().sort_input("nickname_author.nickname");
        assert_eq!(titles(nicknames), ["by a", "by z", "by y"]);
        let all = opts! { authorize: false };
        let everything = values(posts().sort_input("author.name"), "title", all);
        assert_eq!(everything, ["by a", "by y", "by z"]);
    }
    #[test]
    fn of_the_field_itself() {
        seed();
        let query = authors().sort_input("nickname");
        assert_eq!(values(query.clone(), "name", actor()), ["z", "y"]);
        let prepended = [(expr!(1), SortOrder::Asc), (expr!(2), SortOrder::Asc)];
        assert_eq!(values(query.sort_first(prepended), "name", actor()), ["z", "y"]);
    }
    #[test]
    fn together_with_calculations_that_need_the_actor() {
        seed();
        let query = posts().sort_input("author.name").sort("actor_title");
        assert_eq!(ash::count(query.clone(), actor()).unwrap(), 3);
        assert_eq!(titles(query), ["by y", "by z", "by a"]);
    }
    #[test]
    fn of_distinct_queries() {
        seed();
        let query = posts().sort_input("author.name").distinct("title");
        assert_eq!(titles(query), ["by y", "by z", "by a"]);
    }
    #[test]
    fn of_bulk_destroys() {
        seed();
        let query = posts().sort_input("author.name").limit(1);
        let opts = actor().strategy(&[ash::resource::BulkStrategy::Atomic]).return_records(true);
        let result = ash::bulk_destroy(query, "destroy", (), opts);
        assert_eq!(result.status, BulkStatus::Success, "{:?}", result.errors);
        let titles: Vec<_> =
            result.records.unwrap().iter().map(|r| r["title"].to_string()).collect();
        assert_eq!(titles, ["by y"]);
    }
    #[test]
    fn unsortable_fields_are_still_refused() {
        seed();
        let query = posts().sort_input("author.name").sort_input("ranked_title");
        let error = ash::read(query, ()).unwrap_err();
        let error = error.find(ErrorKind::UnsortableField).unwrap();
        assert_eq!(error.get_field(), Some(atom!("ranked_title")));
        assert_eq!(error.get("resource"), Some(&PolicyPost::resource().into()));
        // Hooks of the application are trusted, too
        let query = posts().before_transaction(|query| Ok(query.sort("ranked_title")));
        assert_eq!(ash::read(query, ()).unwrap().len(), 3);
    }
}

mod distinct {
    use super::*;

    #[test]
    fn by_attributes_and_calculations() {
        for title in ["fred armisen", "fred armisen", "fred weasley"] {
            create(Post, map! { title: title });
        }
        assert_eq!(
            titles(posts().distinct("title").sort("title")),
            ["fred armisen", "fred weasley"]
        );
        let first_word = posts().distinct("first_title_word");
        assert_eq!(titles(first_word.clone()).len(), 1);
        let sorted = |sort: &str| titles(first_word.clone().distinct_sort(sort));
        assert_eq!(sorted("second_title_word"), ["fred armisen"]);
        assert_eq!(sorted("-second_title_word"), ["fred weasley"]);
    }

    #[test]
    fn by_calculations_that_need_the_actor_or_the_context() {
        for title in ["a", "b", "c"] {
            create(Post, map! { title: title });
        }
        let by_actor = |query: Query| {
            let opts = Opts::new().actor(map! { title: "b" });
            values(query, "title", opts)
        };
        assert_eq!(by_actor(posts().distinct("of_actor").sort("title")), ["a", "b"]);
        let last = posts().distinct("of_actor").distinct_sort("-title").sort("title");
        assert_eq!(by_actor(last), ["b", "c"]);

        let in_context = posts().set_context(map! { title: "b" });
        assert_eq!(titles(in_context.distinct("of_context").sort("title")), ["a", "b"]);
    }
}
